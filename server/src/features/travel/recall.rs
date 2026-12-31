//! A character calls others to where it stands (0x7030), and each of them says once
//! whether it comes (0x7031). Whose scroll calls whom is the matter of the feature that
//! asks for it ([`call`]), as a guild's leader calls its guild.
//!
//! What leads there is the place where the call was made: the caller may walk on or leave
//! the game meanwhile. No capture shows a call; all of it is [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::recall::{RecallAnswer, RecallAnswerAck, RecallQuestion};
use packets::Packet;

use super::scroll::{self, Destination};
use crate::features::movement::api::halt;
use crate::layer::Layer;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Calls>();
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// The time to answer.
const ANSWER_STEPS: u64 = 180 * STEPS_PER_SECOND;

/// From the yes to the teleport.
const DELAY_MS: u64 = 100;

// Why nobody can be called to a place, or cannot come (0xB04C, 0xB031).
/// It is in a copy of a world. The same for who is called and cannot go now.
const NOT_NOW: u16 = 0x18C1;
const IN_FREE_BATTLE: u16 = 0x18C2;
const IN_THIEVES_DEN: u16 = 0x18C7;

/// The region of the thieves' den.
const THIEVES_DEN: u16 = 0x60B6;

/// The highest `occupation` with which a character still comes: somebody asks it for a
/// trade.
const ASKED_FOR_A_TRADE: u8 = 1;

/// The open calls by their numbers.
#[derive(Default)]
struct Calls {
    last: u32,
    open: BTreeMap<u32, Call>,
}

struct Call {
    place: Position,
    /// The characters that have not answered, by their `id`: a teleport changes the
    /// unique id.
    called: Vec<u32>,
    /// The step its time is up.
    due: u64,
}

/// Whether the character `uid` may call somebody to where it stands, or the code for why
/// not.
pub(crate) fn may_call(world: &World, uid: u32) -> Result<(), u16> {
    let at = world
        .player(uid)
        .expect("who calls is a player")
        .character
        .position;
    if at.layer != Layer::SHARED {
        Err(NOT_NOW)
    } else if world.refdata().is_battlefield(at.region) {
        Err(IN_FREE_BATTLE)
    } else if at.region == THIEVES_DEN {
        Err(IN_THIEVES_DEN)
    } else {
        Ok(())
    }
}

/// The character `uid` calls the characters `called` to where it stands. Nobody is asked
/// who is on the way elsewhere. After a yes the client shows a gauge for `seconds`, which
/// has nothing to do with when the character leaves.
pub(crate) fn call(world: &mut World, uid: u32, called: &[u32], seconds: u32) {
    let caller_id = world.jid(uid).expect("who calls is in the game");
    let place = world
        .player(uid)
        .expect("who calls is a player")
        .character
        .position;
    let asked = called
        .iter()
        .filter(|uid| !scroll::scroll_works(world, **uid))
        .filter_map(|uid| Some((world.session_of(*uid)?, world.player(*uid)?.character.id)));
    let asked: Vec<_> = asked.collect();
    if asked.is_empty() {
        return;
    }
    let due = world.steps() + ANSWER_STEPS;
    let calls = world.state_mut::<Calls>();
    calls.last += 1;
    let question = RecallQuestion {
        call_id: calls.last,
        caller_id,
        seconds,
    };
    let call = Call {
        place,
        called: asked.iter().map(|(_, character)| *character).collect(),
        due,
    };
    calls.open.insert(question.call_id, call);
    for (session, _) in asked {
        world.send(session, Packet::RecallQuestion(question.clone()));
    }
}

/// 0x7031: a yes and a no are both answered `01`, or 0x18C1 for who trades, has a stall, is
/// at an NPC, has a transport out, is a murderer or must walk. Then the question stays open. An
/// answer to no question is a no.
fn answer(world: &mut World, session: SessionId, answer: RecallAnswer) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let stays = world.occupation(uid) > ASKED_FOR_A_TRADE
        || world.cargo(uid).is_some()
        || world.is_murderer(uid)
        || world.must_walk(uid);
    let error_code = stays.then_some(NOT_NOW);
    let ack = RecallAnswerAck {
        result: if stays { 2 } else { 1 },
        error_code,
    };
    world.send(session, Packet::RecallAnswerAck(ack));
    if stays {
        return Ok(());
    }
    let place = answered(world, uid, answer.call_id);
    if let Some(place) = place.filter(|_| answer.accept == 1) {
        halt(world, uid);
        scroll::start(world, uid, DELAY_MS, Destination::Place(place));
    }
    Ok(())
}

/// The character `uid` answers the call `number`, which it can do once: where the call
/// leads, if it was called.
fn answered(world: &mut World, uid: u32, number: u32) -> Option<Position> {
    let character = world.player(uid)?.character.id;
    let open = &mut world.state_mut::<Calls>().open;
    let call = open.get_mut(&number)?;
    let at = call.called.iter().position(|called| *called == character)?;
    call.called.remove(at);
    let place = call.place;
    if call.called.is_empty() {
        open.remove(&number);
    }
    Some(place)
}

/// Ends the calls whose time is up. Nobody is told: the client closes its question by
/// itself.
fn tend(world: &mut World) {
    let now = world.steps();
    let open = &mut world.state_mut::<Calls>().open;
    open.retain(|_, call| call.due > now);
}
