//! The suit of a job, which it takes a while to put on or off. To those who come to
//! see its wearer, that is a trader, a thief or a hunter with an alias for a name.
//! In a fight neither the suit comes off nor its wearer out of the game. With a transport
//! out it stays on. Other modules may mind the change too ([`Registrar::bars_suit`]).

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::LOGOUT_ERROR_IN_BATTLE;
use packets::agent::inventory::InventoryMoveRequest;
use packets::agent::job::Job;
use sro_textdata::itemdata::ItemDataRow;

use super::{career, character, safe_trade};
use crate::features::combat::api::fights;
use crate::features::inventory::api::{exchange, finish_move, in_slot};
use crate::outfit::{self, in_suit, SUIT_SLOT};
use crate::registrar::Registrar;
use crate::sight;
use crate::world::World;

const NOTHING_THERE: u16 = 0x1809;
const NOT_A_SUIT: u16 = 0x180E;
const WEARS_ONE: u16 = 0x1846;
const FIGHTS: u16 = 0x1848;
const HAS_TRANSPORT: u16 = 0x185A;
const OTHER_JOB: u16 = 0x189E;
const NO_ALIAS: u16 = 0x189F;
const ON_BATTLEFIELD: u16 = 0x18A2;
/// It wears a cape, or its job is of too low a level for the suit.
const CANNOT_WEAR: u16 = 0x18A3;
const RIDES: u16 = 0x18CA;

pub(super) fn register(r: &mut Registrar) {
    r.worn_slot(SUIT_SLOT, change);
    r.look(look);
    r.bars_logout(|world, uid| {
        let in_suit = in_suit(character(world, uid));
        (in_suit && fights(world, uid)).then_some(LOGOUT_ERROR_IN_BATTLE)
    });
}

/// The character `uid` begins to put its suit on or to take it off, unless
/// something is in its way. When its time is up, that is looked at again.
fn change(world: &mut World, uid: u32, request: InventoryMoveRequest) -> Result<(), u16> {
    may_change(world, uid, &request)?;
    outfit::begin(world, uid, outfit::SUIT, |world, uid| {
        let may = may_change(world, uid, &request);
        if may.is_ok() && request.target != SUIT_SLOT {
            safe_trade::end(world, uid);
        }
        let changes = may.is_ok();
        finish_move(world, uid, may.map(|()| request));
        if changes {
            world.tell_owner_job(uid);
        }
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
        unless(&[rides, fights, has_transport, others_mind, on_battlefield])?;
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

/// As the others are shown it.
fn wears_cape(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    match sight::character(world, uid, player).kind {
        SpawnKind::Player { bytes, .. } => bytes.pvp_cape != 0,
        _ => false,
    }
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let c = character(world, uid);
    if in_suit(c) {
        shown.name = Some(career(world, c.id).alias);
    }
}
