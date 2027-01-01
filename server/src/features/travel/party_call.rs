//! The leader of a party calls its members into the copy of a world it is in. An NPC there shows
//! it who can come (0x7519). Then it calls one at a time (0x751A), who says within 20 seconds
//! whether it comes (0x751C).
//!
//! Idea: where a call leads is fixed when it is made, so the leader may leave meanwhile. What
//! keeps a member from coming is looked for in the original's order, with its codes. No capture
//! shows a call; all of it is [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::party_call::{
    Callable, CallableMember, PartyCallAnswer, PartyCallAnswerAck, PartyCallFailure,
    PartyCallListRequest, PartyCallListResponse, PartyCallQuestion, PartyCallRequest,
};
use packets::Packet;

use super::copies::way_in;
use super::entry::{is_kept_out, may_enter, wait};
use super::scroll::{self, Destination};
use crate::features::movement::api::halt;
use crate::layer::Layer;
use crate::outfit::wears_cape;
use crate::placed::PARTY_CALL;
use crate::registrar::{Group, Phases, Registrar};
use crate::store::Position;
use crate::talk::counter;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Calls>();
    r.handle(list, Phases::GAME);
    r.handle(call, Phases::GAME);
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// The time to answer.
const ANSWER_STEPS: u64 = 20 * STEPS_PER_SECOND;

/// From the yes to the teleport.
const DELAY_SECONDS: u32 = 5;

const NOT_POSSIBLE: u16 = 2;
/// No such NPC or no such member.
const NOT_THERE: u16 = 3;
const TRADES: u16 = 0x1C0B;
const HAS_TO_WAIT: u16 = 0x1C32;
const NO_PARTY: u16 = 0x1C33;
const NOT_LEADER: u16 = 0x1C34;
const IS_HERE: u16 = 0x1C35;
const DEAD: u16 = 0x1C36;
/// It is in no town.
const OUTSIDE: u16 = 0x1C37;
const IN_CAPE: u16 = 0x1C38;
const IN_GUILD_WAR: u16 = 0x1C39;
const CALLS_ALREADY: u16 = 0x1C3A;

/// The open calls by their numbers.
#[derive(Default)]
struct Calls {
    last: u32,
    open: BTreeMap<u32, Call>,
}

/// Who calls and who is called stand here by their `id`: a teleport changes the unique id.
struct Call {
    by: u32,
    called: u32,
    to: Position,
    /// The step its time is up.
    due: u64,
}

/// 0x7519: who of the party can come.
fn list(
    world: &mut World,
    session: SessionId,
    request: PartyCallListRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = match members(world, uid, request.npc_unique_id) {
        Ok(members) => PartyCallListResponse::Members { members },
        Err(code) => PartyCallListResponse::Refused { code },
    };
    world.send(session, Packet::PartyCallListResponse(answer));
    Ok(())
}

fn members(world: &World, uid: u32, npc: u32) -> Result<Vec<CallableMember>, u16> {
    counter(world, uid, npc, PARTY_CALL).map_err(|_| NOT_THERE)?;
    let others = others(world, uid)?;
    let copy = layer_of(world, uid).ok_or(NOT_THERE)?;
    let member = |uid: u32| {
        let state = if layer_of(world, uid)? == copy {
            Callable::IsHere
        } else if may_come(world, uid, copy).is_ok() {
            Callable::Yes
        } else {
            Callable::No
        };
        Some(CallableMember {
            member_id: world.jid(uid)?,
            state,
            level: world.player(uid)?.character.level,
            minutes: (wait(world, uid, copy) / 60) as u16,
        })
    };
    let mut members: Vec<_> = others.into_iter().filter_map(member).collect();
    members.sort_unstable_by_key(|member| member.member_id);
    Ok(members)
}

/// The members of the party that the character `uid` leads, without itself.
fn others(world: &World, uid: u32) -> Result<Vec<u32>, u16> {
    let character = world.player(uid).ok_or(NOT_THERE)?.character.id;
    match world.member_class(Group::Party, character) {
        0 => return Err(NO_PARTY),
        1 => return Err(NOT_LEADER),
        _ => {}
    }
    let mut others = world.comrades(uid);
    others.retain(|other| *other != uid);
    if others.is_empty() {
        return Err(NOT_POSSIBLE);
    }
    Ok(others)
}

fn layer_of(world: &World, uid: u32) -> Option<Layer> {
    Some(world.player(uid)?.character.position.layer)
}

/// Whether the character `uid` can be called into the copy `copy`, or the code for what is in
/// its way. How long it is kept out of the copy is not looked at.
fn may_come(world: &World, uid: u32, copy: Layer) -> Result<(), u16> {
    let player = world.player(uid).ok_or(NOT_THERE)?;
    let at = player.character.position;
    let refuse = |there: bool, code: u16| if there { Err(code) } else { Ok(()) };
    refuse(world.refdata().is_battlefield(at.region), OUTSIDE)?;
    match may_enter(world, uid, copy) {
        Err(code) if code != HAS_TO_WAIT => return Err(code),
        _ => {}
    }
    refuse(wears_cape(world, uid), IN_CAPE)?;
    let guild = world
        .guild_of(uid)
        .and_then(|guild| world.known_guild(guild));
    refuse(guild.is_some_and(|guild| guild.at_war), IN_GUILD_WAR)?;
    refuse(at.layer != Layer::SHARED, OUTSIDE)?;
    refuse(player.dead, DEAD)?;
    refuse(world.occupation(uid) != 0, TRADES)
}

/// 0x751A: the leader calls a member. Only a refusal is answered.
fn call(world: &mut World, session: SessionId, request: PartyCallRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if let Err(code) = ask(world, uid, request.member_id) {
        let failure = PartyCallFailure {
            result: 2,
            error_code: Some(code),
        };
        world.send(session, Packet::PartyCallFailure(failure));
    }
    Ok(())
}

fn ask(world: &mut World, uid: u32, member: u32) -> Result<(), u16> {
    let others = others(world, uid)?;
    let mut others = others.into_iter();
    let member = others.find(|other| world.jid(*other) == Some(member));
    let member = member.ok_or(NOT_THERE)?;
    let caller = &world.player(uid).ok_or(NOT_THERE)?.character;
    let (by, caller_name) = (caller.id, caller.name.clone());
    let copy = caller.position.layer;
    if layer_of(world, member) == Some(copy) {
        return Err(IS_HERE);
    }
    let to = way_in(world, copy).ok_or(NOT_POSSIBLE)?;
    let mut open = world.state::<Calls>().open.values();
    if open.any(|call| call.by == by) {
        return Err(CALLS_ALREADY);
    }
    if is_kept_out(world, member, copy) {
        return Err(HAS_TO_WAIT);
    }
    may_come(world, member, copy)?;
    let caller_id = world.jid(uid).ok_or(NOT_THERE)?;
    let called = world.player(member).ok_or(NOT_THERE)?;
    let (session, called) = (called.session, called.character.id);
    let due = world.steps() + ANSWER_STEPS;
    let calls = world.state_mut::<Calls>();
    calls.last += 1;
    let question = PartyCallQuestion {
        call_id: calls.last,
        caller_id,
        seconds: DELAY_SECONDS,
        caller_name,
    };
    let call = Call {
        by,
        called,
        to,
        due,
    };
    calls.open.insert(question.call_id, call);
    world.send(session, Packet::PartyCallQuestion(question));
    Ok(())
}

/// 0x751C: only a yes is answered. The copy may be full or closed by now. Whether the two are
/// still in one party is not looked at, like in the original.
fn answer(world: &mut World, session: SessionId, answer: PartyCallAnswer) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let to = answered(world, uid, answer.call_id);
    let Some(to) = to.filter(|_| answer.accept == 1) else {
        return Ok(());
    };
    let outcome = match world.occupation(uid) {
        0 => may_enter(world, uid, to.layer),
        _ => Err(TRADES),
    };
    let ack = match outcome {
        Ok(()) => {
            halt(world, uid);
            let ms = u64::from(DELAY_SECONDS) * 1000;
            scroll::start(world, uid, ms, Destination::Place(to));
            PartyCallAnswerAck::Goes
        }
        Err(code) => PartyCallAnswerAck::Refused { code },
    };
    world.send(session, Packet::PartyCallAnswerAck(ack));
    Ok(())
}

/// The character `uid` answers the call `number`: where the call leads, if it was called.
fn answered(world: &mut World, uid: u32, number: u32) -> Option<Position> {
    let character = world.player(uid)?.character.id;
    let open = &mut world.state_mut::<Calls>().open;
    open.get(&number).filter(|call| call.called == character)?;
    open.remove(&number).map(|call| call.to)
}

/// Ends the calls whose time is up. Nobody is told: the client closes its question by itself.
fn tend(world: &mut World) {
    let now = world.steps();
    let open = &mut world.state_mut::<Calls>().open;
    open.retain(|_, call| call.due > now);
}
