//! The suit of a job, which it takes a while to put on or off. To those who come to
//! see its wearer, that is a trader, a thief or a hunter with an alias for a name.
//! In a fight, with a transport out and when it was only just put on it stays on. Other
//! modules may mind the change too ([`Registrar::bars_suit`]).

use std::collections::BTreeMap;

use packets::agent::entity_spawn::SpawnedEntity;
use packets::agent::inventory::InventoryMoveRequest;
use packets::agent::job::Job;
use sro_textdata::itemdata::ItemDataRow;

use super::{career, character, safe_trade};
use crate::features::combat::api::fights;
use crate::features::inventory::api::{exchange, finish_move, in_slot};
use crate::outfit::{self, in_suit, wears_cape, SUIT_SLOT};
use crate::registrar::Registrar;
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

const NOTHING_THERE: u16 = 0x1809;
const NOT_A_SUIT: u16 = 0x180E;
const WEARS_ONE: u16 = 0x1846;
const JUST_PUT_ON: u16 = 0x1847;
const FIGHTS: u16 = 0x1848;
const HAS_TRANSPORT: u16 = 0x185A;
const OTHER_JOB: u16 = 0x189E;
const NO_ALIAS: u16 = 0x189F;
const ON_BATTLEFIELD: u16 = 0x18A2;
/// It wears a cape, or its job is of too low a level for the suit.
const CANNOT_WEAR: u16 = 0x18A3;
const RIDES: u16 = 0x18CA;

pub(super) fn register(r: &mut Registrar) {
    r.state::<StayOn>();
    r.worn_slot(SUIT_SLOT, change);
    r.look(look);
}

/// For how long a suit stays on once it is, in seconds [F OpenVSRO, e404152d5].
const STAYS_ON: u64 = 10;

/// The step from which on a suit that was just put on comes off again, by the ids of
/// the characters in the store: a teleport does not change it.
#[derive(Default)]
struct StayOn(BTreeMap<u32, u64>);

/// The character `uid` has just put its suit on.
fn stay_on(world: &mut World, uid: u32) {
    let id = character(world, uid).id;
    let now = world.steps();
    let suits = &mut world.state_mut::<StayOn>().0;
    suits.retain(|_, until| *until > now);
    suits.insert(id, now + STAYS_ON * STEPS_PER_SECOND);
}

/// The character `uid` begins to put its suit on or to take it off, unless
/// something is in its way. When its time is up, that is looked at again.
fn change(world: &mut World, uid: u32, request: InventoryMoveRequest) -> Result<(), u16> {
    may_change(world, uid, &request)?;
    let goes_on = request.target == SUIT_SLOT;
    outfit::begin(world, uid, outfit::SUIT, move |world, uid| {
        let may = may_change(world, uid, &request);
        let changes = may.is_ok();
        if changes && !goes_on {
            safe_trade::end(world, uid);
        }
        finish_move(world, uid, may.map(|()| request));
        if !changes {
            return;
        }
        if goes_on {
            stay_on(world, uid);
        }
        world.changed_suit(uid);
    });
    Ok(())
}

fn may_change(world: &World, uid: u32, request: &InventoryMoveRequest) -> Result<(), u16> {
    let c = character(world, uid);
    let rides = world.rides(uid).then_some(RIDES);
    let others_mind = world.suit_barred(uid);
    let on_battlefield = world.refdata().is_battlefield(c.position.region);
    let on_battlefield = on_battlefield.then_some(ON_BATTLEFIELD);
    let too_low = if request.target == SUIT_SLOT {
        let item = in_slot(&c.bag, request.source).ok_or(NOTHING_THERE)?;
        let row = world.refdata().items().get(&(item.ref_id as i32));
        let suit = row.and_then(ItemDataRow::suit).ok_or(NOT_A_SUIT)?;
        let least = row.and_then(ItemDataRow::job_level);
        let career = career(world, c.id);
        unless(&[
            in_suit(c).then_some(WEARS_ONE),
            rides,
            wears_cape(world, uid).then_some(CANNOT_WEAR),
            (career.job != Job::from_wire(suit)).then_some(OTHER_JOB),
            career.alias.is_empty().then_some(NO_ALIAS),
            on_battlefield,
            others_mind,
        ])?;
        let (_, progress) = career.shown();
        least.is_some_and(|(_, least)| u32::from(progress.level) < least)
    } else {
        let fights = fights(world, uid).then_some(FIGHTS);
        let has_transport = world.cargo(uid).is_some().then_some(HAS_TRANSPORT);
        let until = world.state::<StayOn>().0.get(&c.id);
        let stays_on = until.is_some_and(|until| *until > world.steps());
        unless(&[
            rides,
            fights,
            has_transport,
            stays_on.then_some(JUST_PUT_ON),
            others_mind,
            on_battlefield,
        ])?;
        false
    };
    exchange(world, uid, request)?;
    unless(&[too_low.then_some(CANNOT_WEAR)])
}

/// The code of the first of `obstacles` that is there.
fn unless(obstacles: &[Option<u16>]) -> Result<(), u16> {
    let first = obstacles.iter().flatten().next();
    first.map_or(Ok(()), |code| Err(*code))
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let c = character(world, uid);
    if in_suit(c) {
        shown.name = Some(career(world, c.id).alias);
    }
}
