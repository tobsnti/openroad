//! What the body of a game master is: invisible (0x0E), invincible (0x0F) or
//! like anybody's [F OpenVSRO, e404152d5].
//!
//! Idea: the level says how a game master comes into the world, and what it made
//! of itself since is kept here. It is a state of the body
//! ([`World::body_state`]), so what follows from it is with whom it concerns: no
//! monster attacks it (`combat`), and it gets into no berserk (`berserk`). That
//! nobody sees the invisible is the clients' doing: they are shown the character
//! as ever, with its state.

use std::collections::BTreeMap;

use packets::agent::ingame::{
    gm_error, EntityStateUpdate, BODY_STATE_GM_INVINCIBLE, BODY_STATE_GM_INVISIBLE,
    BODY_STATE_NONE, STATE_KIND_BODY,
};
use packets::Packet;

use super::{Done, Outcome};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Chosen>();
    r.dimension("body", of);
    r.on_enter(entered);
    r.on_leave(|world, uid| {
        world.state_mut::<Chosen>().0.remove(&uid);
    });
}

/// The state each game master chose since it came into the world, by its
/// character's uid.
#[derive(Default)]
struct Chosen(BTreeMap<u32, u8>);

/// The state the character `uid` is in as a game master.
pub(super) fn of(world: &World, uid: u32) -> u8 {
    match world.state::<Chosen>().0.get(&uid) {
        Some(state) => *state,
        None if world.is_gm(uid) => BODY_STATE_GM_INVISIBLE,
        None => BODY_STATE_NONE,
    }
}

/// A game master comes into every world invisible, after a teleport too: the
/// vSRO server told its client so 63 of 63 times [V capture, peer vSRO].
fn entered(world: &mut World, uid: u32) {
    let state = of(world, uid);
    if state != BODY_STATE_NONE {
        tell(world, uid, state);
    }
}

/// The character `uid` gets into `state`, or out of it if it is in it. It does
/// not while its body is in a state that is no game master's, such as berserk.
pub(super) fn toggle(world: &mut World, uid: u32, state: u8) -> Outcome {
    let next = match world.body_state(uid) {
        now if now == state => BODY_STATE_NONE,
        BODY_STATE_NONE | BODY_STATE_GM_INVINCIBLE | BODY_STATE_GM_INVISIBLE => state,
        _ => return Err(gm_error::BODY_STATE),
    };
    put(world, uid, next);
    Ok(Done::default())
}

/// The character `uid` is in `state` until it leaves the world or says
/// otherwise. Whoever sees it is told if that is another.
pub(super) fn put(world: &mut World, uid: u32, state: u8) {
    if of(world, uid) != state {
        tell(world, uid, state);
    }
    world.state_mut::<Chosen>().0.insert(uid, state);
}

/// What the character rides is in the same state.
fn tell(world: &mut World, uid: u32, value: u8) {
    let observers = world.observers(uid);
    let mount = world.mount(uid).map(|mount| mount.uid);
    for unique_id in [Some(uid), mount].into_iter().flatten() {
        let state = EntityStateUpdate {
            unique_id,
            kind: STATE_KIND_BODY,
            value,
            unk_u8_00: None,
        };
        world.broadcast(&observers, Packet::EntityStateUpdate(state));
    }
}
