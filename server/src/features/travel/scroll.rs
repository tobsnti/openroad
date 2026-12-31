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
//! request passes. The scroll to the thieves' den (2128) alone sets 2, which
//! bars nothing: a thief works off its five minutes on the way
//! [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::ingame::{
    EntityStateUpdate, TransitionCastingCancelRequest, TransitionCastingCancelResponse,
};
use packets::Packet;

use super::entry::may_enter;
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
    r.dimension("teleport", held);
}

/// The scrolls that work, by the unique id of who has read them.
#[derive(Default)]
struct Scrolls(BTreeMap<u32, Scroll>);

struct Scroll {
    /// The step it takes the character away.
    due: u64,
    to: Destination,
}

/// Where a character goes that has read a scroll or is called ([`super::recall`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Destination {
    ReturnPoint,
    /// The teleport point with this number, to which only a thief's scroll leads.
    Point(u32),
    Place(Position),
    /// A place that the character kept, where the reverse return scroll takes it back to:
    /// it keeps no place for the way [F OpenVSRO, e404152d5].
    Kept(Position),
}

/// The state kind a working return scroll sets (`packet_dump/0x30bf.log:292`);
/// AegisCore and skrillax both name it the scroll's
/// [F skrillax, 881ab28fd].
const STATE_KIND_SCROLL: u8 = 11;

/// The scroll state of the character `uid`.
fn held(world: &World, uid: u32) -> u8 {
    match world.state::<Scrolls>().0.get(&uid) {
        None => 0,
        Some(scroll) => match scroll.to {
            Destination::ReturnPoint | Destination::Place(_) | Destination::Kept(_) => 1,
            Destination::Point(_) => 2,
        },
    }
}

/// Whether a return scroll works on the character `uid`.
pub(crate) fn scroll_works(world: &World, uid: u32) -> bool {
    held(world, uid) != 0
}

/// Whether the return scroll that works on the character `uid` lets it do hardly
/// anything else: that to the thieves' den does not hold it.
pub(crate) fn scroll_holds(world: &World, uid: u32) -> bool {
    held(world, uid) == 1
}

fn state(uid: u32, value: u8) -> Packet {
    Packet::EntityStateUpdate(EntityStateUpdate {
        unique_id: uid,
        kind: STATE_KIND_SCROLL,
        value,
        unk_u8_00: None,
    })
}

/// Player `uid` used a return scroll that works `ms` and leads `to` somewhere, or
/// goes to who calls it ([`super::recall`]): the character keeps where it stands as
/// the point it returned from (kind 5 of 0x705A), as the original does after the
/// checks of the scroll, unless it goes to a [`Destination::Kept`] place
/// [F OpenVSRO, e404152d5]. Whoever sees the character is told its scroll state.
pub(crate) fn start(world: &mut World, uid: u32, ms: u64, to: Destination) {
    let due = world.steps() + (ms * STEPS_PER_SECOND).div_ceil(1000);
    let scrolls = &mut world.state_mut::<Scrolls>().0;
    scrolls.insert(uid, Scroll { due, to });
    if !matches!(to, Destination::Kept(_)) {
        let player = world.player_mut(uid).expect("a user is a player");
        let at = player.character.lasting_place();
        player.character.returned_from = Some(at.facing(0));
    }
    let observers = world.observers(uid);
    let held = held(world, uid);
    world.broadcast(&observers, state(uid, held));
}

/// Sends each character whose scroll has worked to where it leads, unless it left
/// the game before. A copy of a world may be closed or full by now: then the character stays,
/// and whoever sees it is told its scroll state is 0.
fn tend(world: &mut World) {
    let now = world.steps();
    let scrolls = &mut world.state_mut::<Scrolls>().0;
    let due = scrolls.extract_if(.., |_, scroll| scroll.due <= now);
    let due: Vec<_> = due.collect();
    for (uid, Scroll { to, .. }) in due {
        let Some(player) = world.player(uid) else {
            continue;
        };
        let table = world.refdata().teleports();
        let place = match to {
            Destination::ReturnPoint => teleport::return_point(table, &player.character),
            Destination::Point(point) => teleport::arrival(table, point),
            Destination::Place(place) | Destination::Kept(place) => Some(place),
        };
        match place.filter(|place| may_enter(world, uid, place.layer).is_ok()) {
            Some(place) => {
                teleport::start(world, uid, place);
            }
            None => {
                let observers = world.observers(uid);
                world.broadcast(&observers, state(uid, 0));
            }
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
