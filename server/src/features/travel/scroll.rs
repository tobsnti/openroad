//! The return scroll (studio decision 0028 E7): used from the bag, it works
//! for its `Param1` in milliseconds and then takes its user to the return
//! point.
//!
//! The vSRO server's one captured use, a high-speed scroll on 2026-08-17
//! 14:57:51 [V capture, peer vSRO], set the user's state kind 11 to 1 before
//! it answered the use (0x30BF, then 0xB04C and 0x305C). The teleport began
//! 1.27 s later, for a `Param1` of 1000. Two points are
//! [F aegiscore, 076c63663]: the cast gauge's 0x705B ends a working scroll
//! with 0xB05B `01` and the state back at 0, and the scroll stays used [U].
//!
//! This state is the original's teleport state, and while it is 1 hardly any
//! request passes [F OpenVSRO, e404152d5]. The scroll to the thieves' den
//! (2128) alone sets 2, which bars less; it is not told apart here.

use std::collections::BTreeMap;

use packets::agent::ingame::{
    EntityStateUpdate, TransitionCastingCancelRequest, TransitionCastingCancelResponse,
};
use packets::Packet;

use super::teleport;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Scrolls>();
    r.handle(cancel, Phases::GAME);
    r.timer(Stage::Timers, tend);
    r.on_interrupt(stop);
    r.dimension("teleport", |world, uid| u8::from(scroll_works(world, uid)));
}

/// The step on which the scroll takes a character away, by the unique id of who
/// has read one that works.
#[derive(Default)]
struct Scrolls(BTreeMap<u32, u64>);

/// The state kind a working return scroll sets (`packet_dump/0x30bf.log:292`);
/// AegisCore and skrillax both name it the scroll's
/// [F skrillax, 881ab28fd].
const STATE_KIND_SCROLL: u8 = 11;

/// Whether a return scroll works on the character `uid`.
pub(crate) fn scroll_works(world: &World, uid: u32) -> bool {
    world.state::<Scrolls>().0.contains_key(&uid)
}

fn state(uid: u32, value: u8) -> Packet {
    Packet::EntityStateUpdate(EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_SCROLL,
        value,
        unk_u8_00: None,
    })
}

/// Player `uid` used a return scroll that works `ms`: the character keeps
/// where it stands as the point it returned from (kind 5 of 0x705A). The
/// original writes that point [V original server]; that the scroll does it,
/// after its checks and before it works, is [U]. Whoever sees the character
/// is told its scroll state is 1.
pub(crate) fn start(world: &mut World, uid: u32, ms: u64) {
    let due = world.steps() + (ms * STEPS_PER_SECOND).div_ceil(1000);
    world.state_mut::<Scrolls>().0.insert(uid, due);
    let player = world.player_mut(uid).expect("a user is a player");
    let at = player.character.position;
    player.character.returned_from = Some(Position { heading: 0, ..at });
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, 1));
}

/// Sends each character whose scroll has worked to its return point, unless it
/// left the game before.
fn tend(world: &mut World) {
    let now = world.steps();
    let scrolls = &mut world.state_mut::<Scrolls>().0;
    let due = scrolls.extract_if(.., |_, due| *due <= now);
    let due: Vec<u32> = due.map(|(uid, _)| uid).collect();
    for uid in due {
        let Some(player) = world.player(uid) else {
            continue;
        };
        let table = world.refdata().teleports();
        if let Some(to) = teleport::return_point(table, &player.character) {
            teleport::start(world, uid, to);
        }
    }
}

/// 0x705B, the cast gauge's cancel, stops a working scroll. Its user is
/// answered `01`, or 6 without one [F OpenVSRO, e404152d5].
fn cancel(
    world: &mut World,
    session: SessionId,
    _: TransitionCastingCancelRequest,
) -> Result<(), Reason> {
    const NOT_WORKING: u16 = 6;
    let uid = world.uid(session)?;
    let error = (!scroll_works(world, uid)).then_some(NOT_WORKING);
    let answer = TransitionCastingCancelResponse {
        result: if error.is_none() { 1 } else { 2 },
        error,
    };
    world.send(session, Packet::TransitionCastingCancelResponse(answer));
    stop(world, uid);
    Ok(())
}

/// The return scroll that works on the character `uid`, if one does, stops, and
/// whoever sees it is told its scroll state is 0.
fn stop(world: &mut World, uid: u32) {
    if world.state_mut::<Scrolls>().0.remove(&uid).is_some() {
        let observers = world.observers(uid);
        world.broadcast(&observers, state(uid, 0));
    }
}
