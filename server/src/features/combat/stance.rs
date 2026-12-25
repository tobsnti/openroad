//! Whether a character is in a fight. It is from the first hit it gives or
//! takes, with damage or without [F OpenVSRO, e404152d5], until the twentieth
//! beat of its one-second timer after the last one, so for 19 to 20 s (50 of
//! 63). Who shares the EXP of a party is in the fight of the one that kills (5
//! of 5). Whoever sees the character is told both changes (0x30BF kind 8)
//! [V capture, peer vSRO].

use std::collections::BTreeMap;

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::STATE_KIND_COMBAT;

use super::death::state;
use crate::registrar::Registrar;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Fighting>();
    r.timer(Stage::Timers, tend);
    r.look(|world, uid, shown| {
        if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
            bytes.fighting = fights(world, uid).into();
        }
    });
    r.on_leave(|world, uid| {
        world.state_mut::<Fighting>().0.remove(&uid);
    });
}

const BEATS: u64 = 20;

/// The step the fight of each character ends, by its uid.
#[derive(Default)]
struct Fighting(BTreeMap<u32, u64>);

/// Whether character `uid` is in a fight.
pub(crate) fn fights(world: &World, uid: u32) -> bool {
    world.state::<Fighting>().0.contains_key(&uid)
}

/// Character `uid` has given or taken a hit, or shares in a kill.
pub(crate) fn engage(world: &mut World, uid: u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let now = world.steps();
    let since_beat = (now - player.beat) % STEPS_PER_SECOND;
    let ends = now - since_beat + BEATS * STEPS_PER_SECOND;
    if world.state_mut::<Fighting>().0.insert(uid, ends).is_none() {
        tell(world, uid, 1);
    }
}

/// The fight of character `uid` is over, if it was in one.
pub(super) fn end(world: &mut World, uid: u32) {
    if world.state_mut::<Fighting>().0.remove(&uid).is_some() {
        tell(world, uid, 0);
    }
}

fn tell(world: &mut World, uid: u32, fighting: u8) {
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, STATE_KIND_COMBAT, fighting));
}

/// Ends each fight whose time is up.
fn tend(world: &mut World) {
    let now = world.steps();
    let fights = world.state::<Fighting>().0.iter();
    let over = fights.filter(|(_, ends)| **ends <= now);
    for uid in over.map(|(uid, _)| *uid).collect::<Vec<_>>() {
        end(world, uid);
    }
}
