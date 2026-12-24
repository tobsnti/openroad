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
use crate::combat::distance;
use crate::monster;
use crate::placed::options;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Talks>();
    r.handle(select, Phases::GAME);
    // Outside the game the client was shown no NPC, which `talk` refuses.
    r.handle_locked(talk, talk_refusal, Phases::ANY);
    r.handle(close, Phases::GAME);
    r.on_leave(|world, uid| {
        world.state_mut::<Talks>().0.remove(&uid);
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
fn occupation(world: &World, uid: u32) -> u8 {
    match world.state::<Talks>().0.get(&uid) {
        None | Some((_, TALK_OPTION_WITH_EXTRA)) => 0,
        Some((_, 0x02 | 0x0A)) => 5,
        Some(_) => 6,
    }
}

/// The NPC each character talks to and the option its client chose, by the
/// character's uid: from an answered talk (0x7046) until its close (0x704B).
#[derive(Default)]
struct Talks(BTreeMap<u32, (u32, u8)>);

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

/// 0x7046. Talking to an NPC the client was shown, about an option it offers,
/// is answered `01` and the option, as the vSRO server answered
/// [V capture, peer vSRO]; option 0x0C carries one byte more (A3). Anything
/// else is refused, at a gate building with its own code
/// ([`gate::talk_refusal`]).
fn talk(world: &mut World, session: SessionId, request: TalkRequest) -> TalkResponse {
    let Ok(uid) = world.uid(session) else {
        return talk_refusal();
    };
    if shown_gate(world, session, request.unique_id) {
        return gate::talk_refusal();
    }
    let option = request.talk_flag;
    let offered = shown(world, session, request.unique_id)
        .is_some_and(|ref_id| options(world.refdata(), ref_id).contains(&option));
    if !offered {
        return talk_refusal();
    }
    let talks = world.state_mut::<Talks>();
    talks.0.insert(uid, (request.unique_id, option));
    TalkResponse::Success {
        talk_id: option,
        extra: (option == TALK_OPTION_WITH_EXTRA).then_some(0),
    }
}

/// Code 0, which the client words as "invalid target" [V original handler].
fn talk_refusal() -> TalkResponse {
    TalkResponse::Failure(0)
}

/// 0x704B. Closing the talk with an NPC the client was shown is answered
/// `01`, as the vSRO server answered [V capture, peer vSRO]; at a gate
/// building, where no talk is open, as [`gate::close_answer`]. Anything else
/// is not handled yet.
fn close(world: &mut World, session: SessionId, request: CloseTalkRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if shown_gate(world, session, request.unique_id) {
        world.send(session, gate::close_answer());
        return Ok(());
    }
    shown(world, session, request.unique_id).ok_or(Reason::NotHandled)?;
    world.state_mut::<Talks>().0.remove(&uid);
    world.send(session, closed());
    Ok(())
}

/// Ends the talk of the character `uid`, if it is in one, and tells its client
/// as if that had closed it.
pub(crate) fn end_talk(world: &mut World, uid: u32) {
    let ended = world.state_mut::<Talks>().0.remove(&uid);
    if let Some(session) = ended.and_then(|_| world.session_of(uid)) {
        world.send(session, closed());
    }
}

fn closed() -> Packet {
    Packet::CloseTalkResponse(CloseTalkResponse::Success)
}

/// Whether the character `uid` talks to the NPC `npc` about `option`.
pub(crate) fn talks_about(world: &World, uid: u32, npc: u32, option: u8) -> bool {
    world.state::<Talks>().0.get(&uid) == Some(&(npc, option))
}

/// How far a character may stand from the NPC it deals with
/// [F OpenVSRO, e404152d5].
const REACH: f32 = 300.0;

/// The original's codes for an NPC a character cannot deal with
/// [F OpenVSRO, e404152d5]. The first has a text, "Cannot find target".
const NO_SUCH_NPC: u16 = 3;
const UNKNOWN: u16 = 0;
const TOO_FAR: u16 = 4;
const NOT_SELECTED: u16 = 0x1C0D;

/// Whether the character `uid` may sell, store or buy back at the NPC `npc`,
/// or the code of the refusal: it was shown the NPC, stands near it, has it
/// selected, and the NPC offers `option` [F OpenVSRO, e404152d5].
pub(super) fn counter(world: &World, uid: u32, npc: u32, option: u8) -> Result<(), u16> {
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    if !world.knows(player.session, npc) {
        return Err(UNKNOWN);
    }
    let there = world.npc(npc).ok_or(NO_SUCH_NPC)?;
    if distance(player.character.position, there.position) > REACH {
        return Err(TOO_FAR);
    }
    if world.selected(player.session) != Some(npc) {
        return Err(NOT_SELECTED);
    }
    let offers = options(world.refdata(), there.ref_id).contains(&option);
    offers.then_some(()).ok_or(NO_SUCH_NPC)
}

/// The model of NPC `uid`, if the client of `session` is in the game and
/// was shown it.
pub(crate) fn shown(world: &World, session: SessionId, uid: u32) -> Option<u32> {
    let npc = world.npc(uid)?;
    sees(world, session, uid).then_some(npc.ref_id)
}

/// Whether `uid` is a gate building the client of `session` was shown.
fn shown_gate(world: &World, session: SessionId, uid: u32) -> bool {
    world.gate(uid).is_some() && sees(world, session, uid)
}

/// Whether the client of `session` is in the game and was shown `uid`.
fn sees(world: &World, session: SessionId, uid: u32) -> bool {
    world.uid(session).is_ok() && world.knows(session, uid)
}
