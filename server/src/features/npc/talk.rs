//! A click on what stands in the world: selecting an NPC, a monster or a gate
//! building (0x7045), talking to an NPC (0x7046) and closing the talk (0x704B).

use std::collections::BTreeMap;

use bytes::{BufMut, BytesMut};
use packets::agent::prelude::{
    CloseTalkRequest, CloseTalkResponse, SelectEntityRequest, SelectEntityResponse, TalkRequest,
    TalkResponse, TALK_OPTION_WITH_EXTRA,
};
use packets::Packet;

use super::gate;
use crate::monster;
use crate::placed::{options, Npc};
use crate::registrar::{Phases, Registrar};
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Visits>();
    r.handle(select, Phases::GAME);
    // Outside the game the client was shown no NPC, which `talk` refuses.
    r.handle_locked(talk, talk_refusal, Phases::ANY);
    r.handle(close, Phases::GAME);
    r.on_leave(|world, uid| {
        world.state_mut::<Visits>().0.remove(&uid);
    });
    r.dimension("occupation", occupation);
}

/// The value the original gives a character's occupation when an NPC agrees to
/// talk about an option: 5 for a talk, 6 for a menu such as a store, and none
/// for the trade rates (0x0C), which this server does not have [F OpenVSRO,
/// e404152d5]. With the store of a warehouse keeper open the vSRO server left
/// both walks (0x7021) unanswered, as the rule of 6 says, and answered the six
/// just before and after (`c2s/0x7021.log`, 2026-08-17 12:02) [V capture, peer
/// vSRO].
pub(super) fn occupation(world: &World, uid: u32) -> u8 {
    let visit = world.state::<Visits>().0.get(&uid);
    match visit.and_then(|visit| visit.talk) {
        None | Some((_, TALK_OPTION_WITH_EXTRA)) => 0,
        Some((_, 0x02 | 0x0A)) => 5,
        Some(_) => MENU,
    }
}

/// The occupation while an NPC's menu is open.
pub(super) const MENU: u8 = 6;

/// What each character began with an NPC, by its uid.
#[derive(Default)]
struct Visits(BTreeMap<u32, Visit>);

#[derive(Default)]
struct Visit {
    /// The NPC it talks to and the option its client chose: from an answered
    /// talk (0x7046) until its close (0x704B).
    talk: Option<(u32, u8)>,
    /// It selected an NPC, and no close has ended that yet ([`close`]).
    greeted: bool,
}

/// 0x7045. Selecting an NPC the client was shown is answered with what the
/// original client reads for one [V original handler]: no vital mask, the
/// NPC's options, the NPC byte 0, and for an NPC of a listed fortress two
/// more bytes, 0, as the vSRO server sent for the Jangan smith
/// [V capture, peer vSRO]. A monster the client was shown answers with its HP
/// ([`monster::selection`]), a gate building with its options
/// ([`gate::selection`]). Selecting anything else is not handled yet.
fn select(
    world: &mut World,
    session: SessionId,
    request: SelectEntityRequest,
) -> Result<(), Reason> {
    let character = world.uid(session)?;
    let uid = request.unique_id;
    let monster = world.monster(uid).filter(|_| sees(world, session, uid));
    let gate = world.gate(uid).filter(|_| sees(world, session, uid));
    let answer = match (monster, gate) {
        (Some(m), _) => Some(monster::selection(uid, m)),
        (None, Some(gate)) => Some(gate::selection(world, uid, gate).ok_or(Reason::NotHandled)?),
        (None, None) => None,
    };
    if let Some(answer) = answer {
        world.select(session, uid);
        world.send(session, Packet::SelectEntityResponse(answer));
        return Ok(());
    }
    let ref_id = shown(world, session, uid).ok_or(Reason::NotHandled)?;
    world.select(session, uid);
    visit(world, character).greeted = true;
    let options = options(world.refdata(), ref_id);
    let mut tail = BytesMut::new();
    tail.put_u8(0);
    tail.put_u8(u8::try_from(options.len()).expect("a handful of options"));
    tail.put_slice(&options);
    tail.put_u8(0);
    if world.refdata().in_listed_fortress(ref_id) {
        tail.put_u16_le(0);
    }
    let answer = SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    };
    world.send(session, Packet::SelectEntityResponse(answer));
    Ok(())
}

/// 0x7046. Talking to an NPC about an option it offers is answered `01` and the
/// option; option 0x0C carries one byte more (A3). The refusals 0, 3, 4 and 5
/// are the vSRO server's too, 3 for a gate building [V capture, peer vSRO].
fn talk(world: &mut World, session: SessionId, request: TalkRequest) -> TalkResponse {
    let Ok(uid) = world.uid(session) else {
        return talk_refusal();
    };
    let option = request.talk_flag;
    let ref_id = match near(world, uid, request.unique_id) {
        Ok(npc) => npc.ref_id,
        Err(code) => return TalkResponse::Failure(code),
    };
    if !options(world.refdata(), ref_id).contains(&option) {
        return TalkResponse::Failure(NOT_OFFERED);
    }
    visit(world, uid).talk = Some((request.unique_id, option));
    TalkResponse::Success {
        talk_id: option,
        extra: (option == TALK_OPTION_WITH_EXTRA).then_some(0),
    }
}

fn talk_refusal() -> TalkResponse {
    TalkResponse::Failure(UNKNOWN)
}

/// 0x704B: `01` if there was something to end ([`end`]), otherwise 0x1C0D. 73
/// of the vSRO server's 74 answers follow this, 11 of them refusals; the client
/// of the last still had its menu open [V capture, peer vSRO].
fn close(world: &mut World, session: SessionId, _: CloseTalkRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match end(world, uid) {
        true => CloseTalkResponse::Success,
        false => CloseTalkResponse::Failure(NOT_TALKING),
    };
    world.send(session, Packet::CloseTalkResponse(answer));
    Ok(())
}

/// Ends what the character `uid` began with an NPC: its talk or menu, and with a
/// talk also the selection before it. After a menu that is left for the next
/// close [F OpenVSRO, e404152d5]. Whether there was anything.
fn end(world: &mut World, uid: u32) -> bool {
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

/// Ends the talk of the character `uid`, if it is in one, and tells its client
/// as if that had closed it.
pub(crate) fn end_talk(world: &mut World, uid: u32) {
    if occupation(world, uid) == 0 {
        return;
    }
    end(world, uid);
    if let Some(session) = world.session_of(uid) {
        let closed = Packet::CloseTalkResponse(CloseTalkResponse::Success);
        world.send(session, closed);
    }
}

/// Whether the character `uid` talks to the NPC `npc` about `option`.
pub(crate) fn talks_about(world: &World, uid: u32, npc: u32, option: u8) -> bool {
    let visit = world.state::<Visits>().0.get(&uid);
    visit.is_some_and(|visit| visit.talk == Some((npc, option)))
}

/// How far a character may stand from the NPC it deals with
/// [F OpenVSRO, e404152d5].
const REACH: f32 = 300.0;

// The original's codes for an NPC a character cannot deal with
// [F OpenVSRO, e404152d5].
const UNKNOWN: u16 = 0;
/// The one with a text, "Cannot find target".
const NO_NPC: u16 = 3;
const TOO_FAR: u16 = 4;
pub(super) const NOT_OFFERED: u16 = 5;
const NOT_TALKING: u16 = 0x1C0D;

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

/// Whether the character `uid` may sell, store or buy back at the NPC `npc`,
/// or the code of the refusal: it stands near it and has it selected, and the
/// NPC offers `option` [F OpenVSRO, e404152d5].
pub(super) fn counter(world: &World, uid: u32, npc: u32, option: u8) -> Result<(), u16> {
    let ref_id = near(world, uid, npc)?.ref_id;
    let session = world.session_of(uid);
    if session.and_then(|session| world.selected(session)) != Some(npc) {
        return Err(NOT_TALKING);
    }
    let offers = options(world.refdata(), ref_id).contains(&option);
    offers.then_some(()).ok_or(NO_NPC)
}

/// Whether the character `uid` talks to the NPC `npc`, about whatever, and the
/// NPC offers `option`.
pub(crate) fn talks_to(world: &World, uid: u32, npc: u32, option: u8) -> bool {
    let visit = world.state::<Visits>().0.get(&uid);
    let talk = visit.and_then(|visit| visit.talk);
    let offers = |n: &Npc| options(world.refdata(), n.ref_id).contains(&option);
    talk.is_some_and(|(with, _)| with == npc) && world.npc(npc).is_some_and(offers)
}

/// The model of NPC `uid`, if the client of `session` is in the game and
/// was shown it.
pub(crate) fn shown(world: &World, session: SessionId, uid: u32) -> Option<u32> {
    let npc = world.npc(uid)?;
    sees(world, session, uid).then_some(npc.ref_id)
}

/// Whether the client of `session` is in the game and was shown `uid`.
fn sees(world: &World, session: SessionId, uid: u32) -> bool {
    world.uid(session).is_ok() && world.knows(session, uid)
}
