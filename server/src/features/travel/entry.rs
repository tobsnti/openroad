//! Who may go into a copy of a world: what the data says of that ([`GameWorld::entry`]), and
//! how long who was in one is kept out of the others.
//!
//! Idea: the wait is that of a group of worlds, such as all parts of the Forgotten World, and
//! runs from the arrival in the first copy. Into that one the character may go back as long as
//! it is open. The wait outlives a logout and a restart of the server, the copy does not.
//!
//! [`GameWorld::entry`]: crate::gameworld::GameWorld::entry

use packets::agent::wait::WaitUpdate;
use packets::Packet;

use super::copies::room;
use super::teleport::HAS_TRANSPORT;
use crate::clock::unix_now;
use crate::gameworld::{Entry, Lock};
use crate::layer::Layer;
use crate::outfit::{in_suit, wears_cape};
use crate::persist::Kept;
use crate::registrar::{Group, Registrar};
use crate::store::Character;
use crate::world::World;

const GONE: u16 = 3;
const FULL: u16 = 0x1C25;
/// It wears the suit of a job or a cape.
const DRESSED: u16 = 0x1C2B;
const NO_PARTY: u16 = 0x1C2A;
const LEVEL: u16 = 0x1C2C;
const RIDES: u16 = 0x1C30;
const HAS_TO_WAIT: u16 = 0x1C32;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_world_visits.sql")];
    r.persist::<Visits>("world_visits", steps);
    r.on_enter(arrives);
    r.on_close(closes);
    r.on_erase(erased);
}

/// By the characters' ids in the store and the groups of the worlds.
pub(super) struct Visits(pub(super) Kept<Visit, (u32, u16)>);

#[derive(Clone)]
pub(super) struct Visit {
    /// When the wait is over, in Unix time.
    pub(super) ends: u64,
    /// The copy, while it is open. The store does not have it.
    pub(super) copy: Option<Layer>,
}

/// Whether the character `uid` may go into the copy `layer`, or the code for what is in its
/// way, which is looked for in the original's order [F OpenVSRO, e404152d5]. The shared world
/// takes everybody.
pub(crate) fn may_enter(world: &World, uid: u32, layer: Layer) -> Result<(), u16> {
    let Some(of) = world.refdata().world_of(layer) else {
        return Ok(());
    };
    if room(world, layer).ok_or(GONE)? == 0 {
        return Err(FULL);
    }
    lets_in(world, uid, &of.entry)?;
    if is_kept_out(world, uid, layer) {
        return Err(HAS_TO_WAIT);
    }
    Ok(())
}

/// Whether `entry` lets the character `uid` in, whatever copy it is for.
pub(super) fn lets_in(world: &World, uid: u32, entry: &Entry) -> Result<(), u16> {
    let player = world.player(uid);
    let c = &player.expect("who wants to go is in the game").character;
    let levels = entry.least_level..=entry.most_level.unwrap_or(u8::MAX);
    let obstacles = [
        (entry.in_party && !is_with_others(world, uid, c), NO_PARTY),
        (entry.no_suit && in_suit(c), DRESSED),
        (!levels.contains(&c.level), LEVEL),
        (entry.no_mount && world.rides(uid), RIDES),
        (
            entry.no_transport && world.cargo(uid).is_some(),
            HAS_TRANSPORT,
        ),
        (entry.no_cape && wears_cape(world, uid), DRESSED),
    ];
    let first = obstacles.iter().find(|(there, _)| *there);
    first.map_or(Ok(()), |(_, code)| Err(*code))
}

/// Whether the character `c`, which is `uid`, is in a party of two at least. Who leads one that
/// others still have to join is alone.
fn is_with_others(world: &World, uid: u32, c: &Character) -> bool {
    match world.member_class(Group::Party, c.id) {
        0 => false,
        1 => true,
        _ => world.comrades(uid).len() > 1,
    }
}

/// Whether the character `uid` was in another copy of the group that `layer` is of, and still
/// has to wait.
pub(super) fn is_kept_out(world: &World, uid: u32, layer: Layer) -> bool {
    last(world, uid, layer).is_some_and(|last| last.copy != Some(layer))
}

/// How many seconds the wait of the character `uid` for the group that `layer` is of still
/// lasts.
pub(super) fn wait(world: &World, uid: u32, layer: Layer) -> u64 {
    last(world, uid, layer).map_or(0, |last| last.ends.saturating_sub(unix_now()))
}

/// The visit from which the character `uid` waits for the group that `layer` is of.
fn last(world: &World, uid: u32, layer: Layer) -> Option<&Visit> {
    let lock = world.refdata().world_of(layer)?.lock?;
    let id = world.player(uid)?.character.id;
    let last = world.state::<Visits>().0.get((id, lock.group))?;
    (last.ends > unix_now()).then_some(last)
}

/// The character `uid` arrived. In a copy of a world with a lock its wait begins, unless it
/// has one. Wherever it is, its client is told how long it still waits.
fn arrives(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("it is in the game now");
    let (session, id) = (player.session, player.character.id);
    let layer = player.character.position.layer;
    let lock = world.refdata().world_of(layer).and_then(|of| of.lock);
    let now = unix_now();
    let visits = &mut world.state_mut::<Visits>().0;
    if let Some(Lock { group, seconds }) = lock {
        let last = visits.get((id, group));
        if last.is_none_or(|last| last.ends <= now) {
            let visit = Visit {
                ends: now + seconds,
                copy: Some(layer),
            };
            visits.insert((id, group), visit);
        }
    }
    let its = visits.iter().filter(|((of, _), _)| *of == id);
    let left = its.map(|((_, group), visit)| (group, visit.ends.saturating_sub(now)));
    let left: Vec<(u16, u64)> = left.filter(|(_, seconds)| *seconds > 0).collect();
    for (group, seconds) in left {
        let wait = WaitUpdate::Worlds {
            group: group.into(),
            seconds: seconds as i32,
        };
        world.send(session, Packet::WaitUpdate(wait));
    }
}

/// The copy `layer` closes. The next one gets its number, but is another.
fn closes(world: &mut World, layer: Layer) {
    let visits = &mut world.state_mut::<Visits>().0;
    let its = visits.iter().filter(|(_, visit)| visit.copy == Some(layer));
    let its: Vec<(u32, u16)> = its.map(|(id, _)| id).collect();
    for id in its {
        visits.get_mut(id).expect("it was just found").copy = None;
    }
}

fn erased(world: &mut World, character: &Character) {
    let visits = &mut world.state_mut::<Visits>().0;
    let its = visits.iter().map(|(id, _)| id);
    let its: Vec<(u32, u16)> = its.filter(|(of, _)| *of == character.id).collect();
    for id in its {
        visits.remove(id);
    }
}
