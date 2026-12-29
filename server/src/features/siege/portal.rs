//! The way back to a fortress (0x705D): from wherever it is, a member of the guild that holds it
//! goes to the gate by which that guild also comes back in a war ([`rise`]), once in ten minutes
//! [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::siege_request::{SiegeReturnRequest, SiegeReturnResponse};
use packets::agent::wait::WaitUpdate;
use packets::Packet;

use super::{rise, war};
use crate::features::travel::api::start_teleport;
use crate::outfit::in_suit;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Reason, SessionId, World};

/// There is no such fortress [V capture, peer vSRO]. The other codes are
/// [F OpenVSRO, e404152d5].
const UNKNOWN: u16 = 1;
const NO_GATE: u16 = 2;
const IN_SUIT: u16 = 0x7C06;
const NOT_THEIRS: u16 = 0x7C07;
const TOO_SOON: u16 = 0x7C08;

const WAIT_STEPS: u64 = 600 * STEPS_PER_SECOND;

/// The step from which on a character may go again, by its id in the store. A server that starts
/// anew has forgotten them; the original keeps them in its database.
#[derive(Default)]
struct Waits(BTreeMap<u32, u64>);

pub(super) fn register(r: &mut Registrar) {
    r.state::<Waits>();
    r.handle(request, Phases::GAME);
    r.on_enter(tell);
}

/// A yes has no answer but the way. The dead come back by their own window.
fn request(
    world: &mut World,
    session: SessionId,
    request: SiegeReturnRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let player = world.player(uid).filter(|player| !player.dead);
    let id = player.ok_or(Reason::NotHandled)?.character.id;
    match goes(world, uid, request.fortress_id) {
        Ok(to) => {
            let now = world.steps();
            let waits = &mut world.state_mut::<Waits>().0;
            waits.retain(|_, until| *until > now);
            waits.insert(id, now + WAIT_STEPS);
            tell(world, uid);
            start_teleport(world, uid, to);
        }
        Err(code) => {
            let refused = SiegeReturnResponse::of(Err(code));
            world.send(session, Packet::SiegeReturnResponse(refused));
        }
    }
    Ok(())
}

/// Where the character `uid` comes to, or the code for why it stays.
fn goes(world: &mut World, uid: u32, fortress: u32) -> Result<Position, u16> {
    let mut fortresses = world.refdata().fortresses().iter();
    if !fortresses.any(|row| row.id == fortress) {
        return Err(UNKNOWN);
    }
    if !war::is_holders(world, uid, fortress) {
        return Err(NOT_THEIRS);
    }
    if world
        .player(uid)
        .is_some_and(|player| in_suit(&player.character))
    {
        return Err(IN_SUIT);
    }
    if wait(world, uid) > 0 {
        return Err(TOO_SOON);
    }
    rise::holders_gate(world, fortress).ok_or(NO_GATE)
}

/// How many steps the character `uid` still has to wait.
fn wait(world: &World, uid: u32) -> u64 {
    let id = world.player(uid).map(|player| player.character.id);
    let until = id.and_then(|id| world.state::<Waits>().0.get(&id));
    until.map_or(0, |until| until.saturating_sub(world.steps()))
}

/// The client is told how long its character still has to wait, if it has to.
fn tell(world: &mut World, uid: u32) {
    let wait = wait(world, uid).div_ceil(STEPS_PER_SECOND);
    let Some(session) = world.session_of(uid).filter(|_| wait > 0) else {
        return;
    };
    let update = WaitUpdate::Penalty {
        penalty: WaitUpdate::FORTRESS,
        seconds: i32::try_from(wait).expect("ten minutes at most"),
    };
    world.send(session, Packet::WaitUpdate(update));
}
