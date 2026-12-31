//! A click on what stands in the world: selecting an NPC, a monster or a gate
//! building (0x7045), talking to an NPC (0x7046) and closing the talk (0x704B).

use bytes::{BufMut, BytesMut};
use packets::agent::entity_spawn::{SpawnKind, STRUCTURE_DESTROYED};
use packets::agent::flagwar::FlagWarOffer;
use packets::agent::prelude::{
    CloseTalkRequest, CloseTalkResponse, SelectEntityRequest, SelectEntityResponse, TalkRequest,
    TalkResponse, SELECT_NO_TARGET, SELECT_VACANT, TALK_OPTION_WITH_EXTRA,
};
use packets::Packet;

use super::{gate, special, trade};
use crate::monster::{self, Monster};
use crate::outfit::{job_of, job_state};
use crate::placed;
use crate::registrar::{Phases, Registrar};
use crate::sight;
use crate::talk::{self, near, options_for, NOT_TALKING, UNKNOWN};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(select, Phases::GAME);
    // Outside the game the client was shown no NPC, which `talk` refuses.
    r.handle_locked(talk, talk_refusal, Phases::ANY);
    r.handle(close, Phases::GAME);
}

/// 0x7045. Selecting an NPC the client was shown is answered with what the
/// original client reads for one [V original handler]: no vital mask, the
/// NPC's options, for a winch the state of its gate, the NPC byte 0, for an NPC of a listed fortress two more
/// bytes, 0, as the vSRO server sent for the Jangan smith [V capture, peer
/// vSRO], and last what the modules add ([`World::greeting`]). A monster the
/// client was shown answers with its HP ([`monster::selection`]), a structure
/// of a fortress too unless it is [vacant](Monster::is_vacant), a gate building
/// with its options ([`gate::selection`]), a player with its job ([`selected_player`]),
/// and oneself with nothing but the header [F OpenVSRO, e404152d5]. Anything else is refused.
fn select(
    world: &mut World,
    session: SessionId,
    request: SelectEntityRequest,
) -> Result<(), Reason> {
    let character = world.uid(session)?;
    let uid = request.unique_id;
    let monster = world.monster(uid).filter(|_| sees(world, session, uid));
    let refuse = |world: &mut World, reason| {
        let refused = SelectEntityResponse::refused(reason);
        world.send(session, Packet::SelectEntityResponse(refused));
        Ok(())
    };
    if monster.is_some_and(Monster::is_vacant) {
        return refuse(world, SELECT_VACANT);
    }
    let gate = world.gate(uid).filter(|_| sees(world, session, uid));
    let player = world.player(uid).is_some() && sees(world, session, uid);
    let answer = match (monster, gate) {
        (Some(m), _) => Some(monster::selection(uid, m)),
        (None, Some(gate)) => Some(gate::selection(world, character, uid, gate)),
        (None, None) if uid == character => Some(SelectEntityResponse::oneself(uid)),
        (None, None) if player => Some(selected_player(world, uid)),
        (None, None) => None,
    };
    if let Some(answer) = answer {
        world.select(session, uid);
        world.send(session, Packet::SelectEntityResponse(answer));
        return Ok(());
    }
    let Some(ref_id) = shown(world, session, uid) else {
        return refuse(world, SELECT_NO_TARGET);
    };
    world.select(session, uid);
    talk::greet(world, character);
    let options = offered(world, character, uid, ref_id);
    let mut tail = BytesMut::new();
    tail.put_u8(0);
    tail.put_u8(u8::try_from(options.len()).expect("a handful of options"));
    tail.put_slice(&options);
    if options.contains(&placed::WINCH) {
        let gate = monster::gate_of(world, ref_id);
        tail.put_u16_le(gate.map_or(STRUCTURE_DESTROYED, |(_, gate)| gate.state));
    }
    tail.put_u8(FlagWarOffer::byte(world.flag_war(character, uid)));
    if world.refdata().fortress_of(ref_id).is_some() {
        tail.put_i16_le(world.tax_percent(ref_id, None));
    }
    tail.put_slice(&world.greeting(character, uid));
    let answer = SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    };
    world.send(session, Packet::SelectEntityResponse(answer));
    world.npc_selected(character, uid);
    Ok(())
}

/// What the vSRO server says of a selected player without a suit (10 of 10) [V capture, peer
/// vSRO], and the original of one in it: the job it wears the suit of and how far it came in
/// that, as the others are shown it [F OpenVSRO, e404152d5].
fn selected_player(world: &World, uid: u32) -> SelectEntityResponse {
    let player = world.player(uid).expect("a player was found");
    let worn = job_of(world, uid);
    let level = match sight::character(world, uid, player).kind {
        SpawnKind::Player { bytes, .. } => worn.map(|_| bytes.job_level),
        _ => None,
    };
    SelectEntityResponse::player(uid, job_state(worn), level)
}

/// What the NPC `npc`, of the model `ref_id`, offers the character `uid`: a talk
/// only if there is something to talk about [F OpenVSRO, e404152d5].
fn offered(world: &World, uid: u32, npc: u32, ref_id: u32) -> Vec<u8> {
    let mut options = options_for(world, uid, ref_id);
    if world.topics(uid, npc).is_empty() {
        options.retain(|option| *option != placed::TALK);
    }
    options
}

/// 0x7046. Talking to an NPC about an option it offers is answered `01` and the
/// option; option 0x0C carries one byte more, 1 while there is a sale of special goods
/// [F OpenVSRO, e404152d5]. The refusals 0, 3, 4 and 5 are the vSRO server's too, 3 for a gate
/// building [V capture, peer vSRO].
fn talk(world: &mut World, session: SessionId, request: TalkRequest) -> TalkResponse {
    let Ok(uid) = world.uid(session) else {
        return talk_refusal();
    };
    world.talk(uid);
    let option = request.talk_flag;
    let ref_id = match near(world, uid, request.unique_id) {
        Ok(npc) => npc.ref_id,
        Err(code) => return TalkResponse::Failure(code),
    };
    if !offered(world, uid, request.unique_id, ref_id).contains(&option) {
        return TalkResponse::Failure(NOT_OFFERED);
    }
    talk::begin(world, uid, request.unique_id, option);
    if option == placed::TRADE {
        trade::open(world, uid, request.unique_id);
    }
    TalkResponse::Success {
        talk_id: option,
        extra: (option == TALK_OPTION_WITH_EXTRA).then_some(u8::from(special::selling(world))),
    }
}

fn talk_refusal() -> TalkResponse {
    TalkResponse::Failure(UNKNOWN)
}

/// 0x704B: `01` if there was something to end ([`talk::end`]), otherwise 0x1C0D. 73
/// of the vSRO server's 74 answers follow this, 11 of them refusals; the client
/// of the last still had its menu open [V capture, peer vSRO].
fn close(world: &mut World, session: SessionId, _: CloseTalkRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match talk::end(world, uid) {
        true => CloseTalkResponse::Success,
        false => CloseTalkResponse::Failure(NOT_TALKING),
    };
    world.send(session, Packet::CloseTalkResponse(answer));
    Ok(())
}

/// The code for what the NPC does not offer [F OpenVSRO, e404152d5].
pub(super) const NOT_OFFERED: u16 = 5;

/// The model of NPC `uid`, if the client of `session` is in the game and
/// was shown it.
fn shown(world: &World, session: SessionId, uid: u32) -> Option<u32> {
    let npc = world.npc(uid)?;
    sees(world, session, uid).then_some(npc.ref_id)
}

/// Whether the client of `session` is in the game and was shown `uid`.
fn sees(world: &World, session: SessionId, uid: u32) -> bool {
    world.uid(session).is_ok() && world.knows(session, uid)
}
