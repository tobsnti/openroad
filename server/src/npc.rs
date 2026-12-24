//! NPCs stand where the user's data puts them: the server places one per NPC
//! row of `npcpos.txt` when it starts. The vSRO server does the same; every NPC
//! measured in its captures stands at its `npcpos.txt` row (0x3019, refs
//! 2003-2014 in region 25000) [V capture, peer vSRO].
//!
//! The file places more than NPCs: of its 12,367 rows in the user's data,
//! 12,110 are monsters and 12 name models that are not in the client's data
//! (the user's characterdata). The original client reads a monster's record
//! with more bytes [V original handler], and what is not in the client's data
//! is not sent to it. So only NPC models (`RefData::is_npc`) are placed here;
//! monsters stand with their own record ([`crate::monster`]), and the rest is
//! counted and skipped.

use bytes::{BufMut, BytesMut};
use packets::agent::character_data::EntityState;
use packets::agent::entity_spawn::{Interaction, SpawnKind, SpawnedEntity};
use packets::agent::prelude::{
    CloseTalkRequest, CloseTalkResponse, SelectEntityRequest, SelectEntityResponse, TalkRequest,
    TalkResponse, TALK_OPTION_WITH_EXTRA,
};
use packets::Packet;

use crate::refdata::RefData;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::world::{Reason, SessionId, World};
use crate::{gate, monster, sight, teleport};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(select, Phases::GAME);
    // Outside the game the client was shown no NPC, which `talk` refuses.
    r.handle_locked(talk, talk_refusal, Phases::ANY);
    r.handle(close, Phases::GAME);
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
    let talk = world
        .session_of(uid)
        .and_then(|session| world.talk(session));
    match talk {
        None | Some((_, TALK_OPTION_WITH_EXTRA)) => 0,
        Some((_, 0x02 | 0x0A)) => 5,
        Some(_) => 6,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub ref_id: u32,
    pub position: Position,
}

/// What a click on these NPCs offers besides their teleport services, as the
/// vSRO server sends it in the NPC's spawn and in its selection (0xB045)
/// [V capture, peer vSRO]. Where the original takes it from is open [U]: the
/// shop groups of `refshopgroup.txt` fit option 02 for five of these but also
/// name the warehouse, which has none.
const OPTIONS: [(u32, &[u8]); 10] = [
    (2003, &[0x01, 0x02, 0x04, 0x20]), // NPC_CH_SMITH
    (2004, &[0x01, 0x02, 0x04]),       // NPC_CH_ARMOR
    (2005, &[0x01, 0x02]),             // NPC_CH_POTION
    (2008, &[0x01, 0x02]),             // NPC_CH_ACCESSORY
    (2009, &[0x01, 0x02, 0x0B]),       // NPC_CH_HORSE
    (2013, &[0x01, 0x03]),             // NPC_CH_WAREHOUSE_M
    (2014, &[0x01, 0x03]),             // NPC_CH_WAREHOUSE_W
    (2021, &[0x01, 0x02, 0x0F]),       // NPC_CH_GENARAL_SP, selection only
    (2037, &[0x08]),                   // NPC_CH_SOLDIER_SO1, selection only
    (3861, &[0x02]),                   // NPC_CH_EVENT_KISAENG1, selection only
];

/// The NPCs the original server gives service 0x1E, the guides, by a part of
/// their code name [V original server]: 2031 and 19497 in the user's data.
const GUIDES: [&str; 2] = ["NPC_CH_SOLDIER_EM1", "NPC_EU_ADVICE3"];
const GUIDE_SERVICE: u8 = 0x1E;

/// What NPC model `ref_id` offers, ascending, as the original writes an NPC's
/// services [V original server]: the options of [`OPTIONS`], the services of
/// the teleport point the model owns ([`teleport::services`]) and 0x1E for a
/// guide. An NPC with none of these offers nothing.
pub(crate) fn options(refdata: &RefData, ref_id: u32) -> Vec<u8> {
    let captured = OPTIONS.iter().find(|(id, _)| *id == ref_id);
    let mut options = captured.map_or(Vec::new(), |(_, options)| options.to_vec());
    options.extend(teleport::services(refdata.teleports(), ref_id));
    let name = refdata.code_name(ref_id).unwrap_or_default();
    if GUIDES.iter().any(|guide| name.contains(guide)) {
        options.push(GUIDE_SERVICE);
    }
    options.sort_unstable();
    options.dedup();
    options
}

/// The NPC as its record in a group spawn shows it, for the spawn writer. A
/// standing NPC as the vSRO server sends it [V capture, peer vSRO]: alive,
/// speeds 0, 0 and 100, no buffs, and when it offers something, interaction
/// flag 2 with its options. `npcpos.txt` has no heading; it is 0 [U].
pub(crate) fn entity(uid: u32, npc: &Npc, refdata: &RefData) -> SpawnedEntity {
    let options = options(refdata, npc.ref_id);
    let flags = if options.is_empty() { 0 } else { 2 };
    SpawnedEntity {
        ref_id: npc.ref_id,
        unique_id: uid,
        position: npc.position.into(),
        name: None,
        guild: None,
        movement: Some(sight::standing(npc.position.heading)),
        state: Some(EntityState {
            life_state: 1,
            unk: 0,
            motion_state: 0,
            body_state: 0,
            walk_speed: 0.0,
            run_speed: 0.0,
            hwan_speed: 100.0,
            buffs: Vec::new(),
        }),
        spawn_rarity: None,
        talk_options: options,
        interaction: Some(Interaction {
            flags,
            ..Interaction::default()
        }),
        kind: SpawnKind::Npc,
    }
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
    if shown_gate(world, session, request.unique_id) {
        return gate::talk_refusal();
    }
    let option = request.talk_flag;
    let offered = shown(world, session, request.unique_id)
        .is_some_and(|ref_id| options(world.refdata(), ref_id).contains(&option));
    if !offered {
        return talk_refusal();
    }
    world.set_talk(session, Some((request.unique_id, option)));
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
    if shown_gate(world, session, request.unique_id) {
        world.send(session, gate::close_answer());
        return Ok(());
    }
    shown(world, session, request.unique_id).ok_or(Reason::NotHandled)?;
    end_talk(world, session);
    Ok(())
}

/// The talk with an NPC is over, if there was one, and the client is told `01`.
pub(crate) fn end_talk(world: &mut World, session: SessionId) {
    world.set_talk(session, None);
    let closed = Packet::CloseTalkResponse(CloseTalkResponse::Success);
    world.send(session, closed);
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
