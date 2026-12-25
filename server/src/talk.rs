//! What a character is at with an NPC: it has selected it, talks to it, or has
//! a menu of it open such as a store.
//!
//! Idea: its client asks for that, and `features/npc` answers. But others deal
//! with a character at an NPC too, as who founds a guild there, so what it is at
//! is kept here.

use std::collections::BTreeMap;

use packets::agent::prelude::{CloseTalkResponse, TALK_OPTION_WITH_EXTRA};
use packets::Packet;

use crate::placed::{options, Npc};
use crate::registrar::Registrar;
use crate::walk::distance;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Visits>();
    r.on_leave(|world, uid| {
        world.state_mut::<Visits>().0.remove(&uid);
    });
    r.on_interrupt(interrupted);
    r.dimension("occupation", occupation);
}

/// The value the original gives a character's occupation when an NPC agrees to
/// talk about an option: 5 for a talk, 6 for a menu such as a store, and none
/// for the trade rates (0x0C), which this server does not have [F OpenVSRO,
/// e404152d5]. With the store of a warehouse keeper open the vSRO server left
/// both walks (0x7021) unanswered, as the rule of 6 says, and answered the six
/// just before and after (`c2s/0x7021.log`, 2026-08-17 12:02) [V capture, peer
/// vSRO].
pub(crate) fn occupation(world: &World, uid: u32) -> u8 {
    let visit = world.state::<Visits>().0.get(&uid);
    match visit.and_then(|visit| visit.talk) {
        None | Some((_, TALK_OPTION_WITH_EXTRA)) => 0,
        Some((_, 0x02 | 0x0A)) => 5,
        Some(_) => MENU,
    }
}

/// The occupation while an NPC's menu is open.
pub(crate) const MENU: u8 = 6;

/// What each character began with an NPC, by its uid.
#[derive(Default)]
struct Visits(BTreeMap<u32, Visit>);

#[derive(Default)]
struct Visit {
    /// The NPC it talks to and the option its client chose: from an answered
    /// talk (0x7046) until its close (0x704B).
    talk: Option<(u32, u8)>,
    /// It selected an NPC, and no close has ended that yet.
    greeted: bool,
}

/// The character `uid` talks to the NPC `npc` from now on, about `option`.
pub(crate) fn begin(world: &mut World, uid: u32, npc: u32, option: u8) {
    visit(world, uid).talk = Some((npc, option));
}

/// The character `uid` selected an NPC.
pub(crate) fn greet(world: &mut World, uid: u32) {
    visit(world, uid).greeted = true;
}

/// Ends what the character `uid` began with an NPC: its talk or menu, and with a
/// talk also the selection before it. After a menu that is left for the next
/// close [F OpenVSRO, e404152d5]. Whether there was anything.
pub(crate) fn end(world: &mut World, uid: u32) -> bool {
    let occupation = occupation(world, uid);
    let visit = visit(world, uid);
    let ended = occupation != 0 || visit.greeted;
    visit.talk = None;
    visit.greeted &= occupation == MENU;
    ended
}

fn visit(world: &mut World, uid: u32) -> &mut Visit {
    world.state_mut::<Visits>().0.entry(uid).or_default()
}

/// The talk of the character `uid`, if it is in one, ends when it dies, and its
/// client is told as if that had closed it. A wish to log out leaves an open
/// menu as it is [U].
fn interrupted(world: &mut World, uid: u32) {
    let died = world.player(uid).is_some_and(|player| player.dead);
    if !died || occupation(world, uid) == 0 {
        return;
    }
    end(world, uid);
    if let Some(session) = world.session_of(uid) {
        let closed = Packet::CloseTalkResponse(CloseTalkResponse::Success);
        world.send(session, closed);
    }
}

/// How far a character may stand from the NPC it deals with
/// [F OpenVSRO, e404152d5].
const REACH: f32 = 300.0;

// The original's codes for an NPC a character cannot deal with
// [F OpenVSRO, e404152d5].
pub(crate) const UNKNOWN: u16 = 0;
/// The one with a text, "Cannot find target".
pub(crate) const NO_NPC: u16 = 3;
const TOO_FAR: u16 = 4;

/// The NPC `npc`, if the character `uid` was shown it and stands near it.
pub(crate) fn near(world: &World, uid: u32, npc: u32) -> Result<&Npc, u16> {
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    if !world.knows(player.session, npc) {
        return Err(UNKNOWN);
    }
    let npc = world.npc(npc).ok_or(NO_NPC)?;
    if distance(player.character.position, npc.position) > REACH {
        return Err(TOO_FAR);
    }
    Ok(npc)
}

/// Whether the character `uid` talks to the NPC `npc`, about whatever, and the
/// NPC offers `option`.
pub(crate) fn talks_to(world: &World, uid: u32, npc: u32, option: u8) -> bool {
    let visit = world.state::<Visits>().0.get(&uid);
    let talk = visit.and_then(|visit| visit.talk);
    let offers = |n: &Npc| options(world.refdata(), n.ref_id).contains(&option);
    talk.is_some_and(|(with, _)| with == npc) && world.npc(npc).is_some_and(offers)
}
