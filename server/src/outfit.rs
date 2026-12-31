//! A change of clothes that takes its time: that of the capes of the free battle and
//! that of the suits of the jobs.
//!
//! Idea: a character is at one change at a time and keeps still for it; if it stirs,
//! the change is off ([`Registrar::on_stir`]). Who sees it gets a bar for the time
//! and is not told what comes of it. So the change is kept here together with the
//! function that is called when its time is up; this module knows no feature, and no
//! feature sees another's change.
//!
//! A change is kept by the id of its character in the store, for it outlasts a death
//! and a teleport, which gives the character a new unique id. It is not stored: who
//! logs out has not changed.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use packets::agent::cape::{
    OutfitChangeBegin, OutfitChangeCancel, OUTFIT_CAPE, OUTFIT_KIND_CAPE, OUTFIT_KIND_SUIT,
    OUTFIT_SUIT,
};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::job::Job;
use packets::Packet;

use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Character;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::distance;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Changes>();
    r.on_stir(break_off);
    r.timer(Stage::Timers, finish);
    r.on_leave(leaves);
    r.look(look);
}

/// How long a change takes, in seconds.
const CHANGE: u8 = 10;

/// What a character changes, as the two packets of a change name it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Outfit {
    /// [`OutfitChangeBegin::outfit`].
    begins: u8,
    /// [`OutfitChangeCancel::kind`].
    cancels: u8,
}

pub(crate) const CAPE: Outfit = Outfit {
    begins: OUTFIT_CAPE,
    cancels: OUTFIT_KIND_CAPE,
};

pub(crate) const SUIT: Outfit = Outfit {
    begins: OUTFIT_SUIT,
    cancels: OUTFIT_KIND_SUIT,
};

/// The worn slot of the suit of a job.
pub(crate) const SUIT_SLOT: u8 = 8;

/// Whether the character wears the suit of a job.
pub(crate) fn in_suit(character: &Character) -> bool {
    let mut worn = character.equipment.iter();
    worn.any(|item| item.slot == SUIT_SLOT)
}

/// Whether the character `uid` is shown to the others in a cape.
pub(crate) fn wears_cape(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    match sight::character(world, uid, player).kind {
        SpawnKind::Player { bytes, .. } => bytes.pvp_cape != 0,
        _ => false,
    }
}

/// The job whose suit the character wears.
pub(crate) fn worn_suit(refdata: &RefData, character: &Character) -> Option<Job> {
    let mut worn = character.equipment.iter();
    let suit = worn.find(|item| item.slot == SUIT_SLOT)?;
    let row = refdata.items().get(&(suit.ref_id as i32))?;
    Job::from_wire(row.suit()?)
}

/// The job whose suit the character `uid` wears.
pub(crate) fn job_of(world: &World, uid: u32) -> Option<Job> {
    let player = world.player(uid)?;
    worn_suit(world.refdata(), &player.character)
}

/// The job somebody is shown to have, by the suit it wears: 4 is none
/// [F OpenVSRO, 3fd41c714] [V capture, peer vSRO].
pub(crate) fn job_state(worn: Option<Job>) -> u8 {
    worn.map_or(4, |job| job as u8)
}

/// How far from a character its party still shares what it does for its job
/// [F OpenVSRO, e404152d5].
const REACH: f32 = 1000.0;

/// Who in the party of the character `uid` lives, is near it and wears the suit of `job`,
/// itself among them if it does.
pub(crate) fn partners(world: &World, uid: u32, job: Job) -> Vec<u32> {
    let here = world.player(uid).expect("who has a party is in the game");
    let here = here.character.position;
    let mut partners = world.comrades(uid);
    partners.retain(|&uid| {
        world.player(uid).is_some_and(|player| {
            !player.dead
                && distance(player.character.position, here) <= REACH
                && worn_suit(world.refdata(), &player.character) == Some(job)
        })
    });
    partners
}

/// Whether `a` and `b` are on the two sides of the jobs: a thief is a foe of the traders
/// and of the hunters, and nobody else of anybody [F OpenVSRO, e404152d5].
pub(crate) fn opposed(a: Job, b: Job) -> bool {
    (a == Job::Thief) != (b == Job::Thief)
}

/// Whether those who wear the suits of `a` and `b` may be in one party: each side of the jobs
/// keeps to itself, and so does who wears none [F OpenVSRO, e404152d5].
pub(crate) fn may_party(a: Option<Job>, b: Option<Job>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => !opposed(a, b),
        _ => a == b,
    }
}

/// Whether the characters `a` and `b` wear the suits of jobs that are [`opposed`].
pub(crate) fn rivals(refdata: &RefData, a: &Character, b: &Character) -> bool {
    worn_suit(refdata, a).is_some_and(|side| is_robbed_by(refdata, b, side))
}

/// Whether the character wears the suit of a job that is [`opposed`] to `side`, that of a
/// robber. A robber goes for nobody else of itself, and nobody else may strike it
/// [F OpenVSRO, e404152d5].
pub(crate) fn is_robbed_by(refdata: &RefData, character: &Character, side: Job) -> bool {
    worn_suit(refdata, character).is_some_and(|job| opposed(job, side))
}

/// The changes under way, by the ids of their characters in the store.
#[derive(Default)]
struct Changes(BTreeMap<u32, Change>);

struct Change {
    outfit: Outfit,
    /// The step it is over.
    ends: u64,
    /// Called then, with the unique id the character has by that time.
    done: Box<dyn FnOnce(&mut World, u32) + Send>,
}

/// The id in the store of the character `uid`.
fn id(world: &World, uid: u32) -> u32 {
    let player = world.player(uid);
    player.expect("who changes is a player").character.id
}

/// What the character `uid` is changing, if it is at a change.
pub(crate) fn changing(world: &World, uid: u32) -> Option<Outfit> {
    let id = id(world, uid);
    let change = world.state::<Changes>().0.get(&id);
    change.map(|change| change.outfit)
}

/// Whether the character `uid` is at a change.
pub(crate) fn changes(world: &World, uid: u32) -> bool {
    changing(world, uid).is_some()
}

/// The character `uid`, which is at no change, begins one that ends with `done`,
/// unless it is broken off. Whoever sees it is told how long that takes.
pub(crate) fn begin(
    world: &mut World,
    uid: u32,
    outfit: Outfit,
    done: impl FnOnce(&mut World, u32) + Send + 'static,
) {
    let change = Change {
        outfit,
        ends: world.steps() + u64::from(CHANGE) * STEPS_PER_SECOND,
        done: Box::new(done),
    };
    let id = id(world, uid);
    world.state_mut::<Changes>().0.insert(id, change);
    let begins = OutfitChangeBegin {
        unique_id: uid,
        kind: OUTFIT_KIND_CAPE,
        outfit: outfit.begins,
        seconds: CHANGE,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::OutfitChangeBegin(begins));
}

/// The change of the character `uid` is off, if it is at one.
pub(crate) fn break_off(world: &mut World, uid: u32) {
    let id = id(world, uid);
    let Some(change) = world.state_mut::<Changes>().0.remove(&id) else {
        return;
    };
    let cancel = OutfitChangeCancel {
        unique_id: uid,
        kind: change.outfit.cancels,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::OutfitChangeCancel(cancel));
}

/// The changes whose time is up end. Who is on the way to another place by then
/// has changed when it is there.
fn finish(world: &mut World) {
    let now = world.steps();
    let over = |change: &Change| change.ends <= now;
    if !world.state::<Changes>().0.values().any(over) {
        return;
    }
    let players = world.players().map(|(uid, p)| (uid, p.character.id));
    for (uid, id) in players.collect::<Vec<_>>() {
        match world.state_mut::<Changes>().0.entry(id) {
            Entry::Occupied(change) if over(change.get()) => (change.remove().done)(world, uid),
            _ => {}
        }
    }
}

/// Who only goes to another place stays at its change.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_none() {
        let id = id(world, uid);
        world.state_mut::<Changes>().0.remove(&id);
    }
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let SpawnKind::Player { bytes, .. } = &mut shown.kind else {
        return;
    };
    let change = world.state::<Changes>().0.get(&id(world, uid));
    let left = change.map_or(0, |change| change.ends.saturating_sub(world.steps()));
    bytes.outfit_seconds = (left / STEPS_PER_SECOND) as u8;
}
