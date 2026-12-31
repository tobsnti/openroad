//! Berserk (0x70A7): kills give points, and five of them buy a minute in which
//! the character runs and strikes twice as hard [F OpenVSRO, e404152d5]. No
//! capture of a vSRO server has a start; the points and their frames are in the
//! captures ([`points`]).
//!
//! Idea: berserk is a state of the body, and this module only says who is in it
//! ([`World::body_state`]). What follows from it is with whom it concerns: the
//! damage in the combat, the speeds in the movement, the record others are
//! shown in the sight. The minute ends early with a death and when the
//! character leaves, a teleport too: whoever comes into the world is
//! untouchable at first, which is another state of the body [F OpenVSRO,
//! e404152d5].
//!
//! Quests make it better: with a level ([`level`]) the character takes less damage in it, and
//! can unite its berserk with that of another one of its party ([`united`]).

pub(crate) mod api;
mod level;
mod points;
mod tables;
#[cfg(test)]
mod tests;
mod united;

use std::collections::BTreeMap;

use packets::agent::ingame::{
    EntityStateUpdate, HwanActionRequest, HwanActionResponse, BERSERK_SECONDS, BODY_STATE_BERSERK,
    BODY_STATE_GM_INVINCIBLE, BODY_STATE_GM_INVISIBLE, BODY_STATE_INVISIBLE, BODY_STATE_NONE,
    BODY_STATE_STEALTH, BODY_STATE_UNTOUCHABLE, HWAN_ACTION_BERSERK, STATE_KIND_BODY,
};
use packets::Packet;

use crate::features::movement::api::update_speeds;
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    points::register(r);
    level::register(r);
    r.state::<Raging>();
    r.handle(request, Phases::GAME);
    r.timer(Stage::World, tend);
    united::register(r);
    r.on_leave(end);
    r.dimension("body", |world, uid| {
        if world.state::<Raging>().0.contains_key(&uid) {
            BODY_STATE_BERSERK
        } else {
            BODY_STATE_NONE
        }
    });
}

/// The berserk of each character that is in one, by its uid.
#[derive(Default)]
struct Raging(BTreeMap<u32, Rage>);

struct Rage {
    /// The step on which it ends.
    until: u64,
    /// Whether it is united with another one ([`united`]).
    united: bool,
}

const LASTS: u64 = BERSERK_SECONDS as u64 * STEPS_PER_SECOND;

/// Why the request is refused (0xB0A7 `02 <code>`), of which the last is for who goes about as
/// somebody else too [F OpenVSRO, e404152d5].
const TOO_FEW_POINTS: u16 = 1;
const NOT_NOW: u16 = 3;
const UNTOUCHABLE: u16 = 4;
const HIDES: u16 = 5;

/// 0x70A7. Only a refusal is answered; a start shows in what it changes. The
/// checks come in the original's order [F OpenVSRO, e404152d5].
fn request(
    world: &mut World,
    session: SessionId,
    request: HwanActionRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let character = world.player(uid).ok_or(Reason::NotHandled)?.character.id;
    let refused = match (world.body_state(uid), request.action) {
        (BODY_STATE_UNTOUCHABLE, _) => UNTOUCHABLE,
        (_, 0) | (BODY_STATE_BERSERK, _) => NOT_NOW,
        _ if world.disguise(uid).is_some() => HIDES,
        (BODY_STATE_STEALTH | BODY_STATE_INVISIBLE, _) => HIDES,
        (BODY_STATE_GM_INVINCIBLE | BODY_STATE_GM_INVISIBLE, _) => NOT_NOW,
        _ if api::points(world, character) < points::FULL => TOO_FEW_POINTS,
        (_, HWAN_ACTION_BERSERK) => {
            start(world, uid);
            return Ok(());
        }
        _ => return Err(Reason::NotHandled),
    };
    let refused = HwanActionResponse {
        result: 2,
        error_code: Some(refused),
    };
    world.send(session, Packet::HwanActionResponse(refused));
    Ok(())
}

/// The points go (0x304E), and whoever sees the character is told its new
/// speeds (0x30D0) and its state (0x30BF).
fn start(world: &mut World, uid: u32) {
    points::spend(world, uid);
    let rage = Rage {
        until: world.steps() + LASTS,
        united: false,
    };
    world.state_mut::<Raging>().0.insert(uid, rage);
    update_speeds(world, uid);
    tell(world, uid, BODY_STATE_BERSERK, Some(0));
}

/// Each step: a berserk ends that is up, or whose character has died, after its
/// client was told of the death [F OpenVSRO, e404152d5].
fn tend(world: &mut World) {
    let now = world.steps();
    let raging = world.state::<Raging>().0.iter();
    let over = raging.filter(|(uid, rage)| {
        let dead = world.player(**uid).is_some_and(|player| player.dead);
        dead || rage.until <= now
    });
    let over: Vec<u32> = over.map(|(uid, _)| *uid).collect();
    for uid in over {
        end(world, uid);
    }
}

/// Ends the berserk of the character `uid`, if it is in one.
fn end(world: &mut World, uid: u32) {
    if world.state_mut::<Raging>().0.remove(&uid).is_some() {
        update_speeds(world, uid);
        tell(world, uid, BODY_STATE_NONE, None);
    }
}

/// Whoever sees the character `uid` is told that its body is in the state `value` from now on,
/// and of a berserk whether it is `united` with another one, 1 for that.
fn tell(world: &mut World, uid: u32, value: u8, united: Option<u8>) {
    let state = EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_BODY,
        value,
        unk_u8_00: united,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityStateUpdate(state));
}
