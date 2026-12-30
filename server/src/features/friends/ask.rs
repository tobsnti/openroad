//! The question whether to become friends, and how it ends: with the answer, or
//! after 30 s without one.
//!
//! It is not one of [`crate::question`]: it has a window of its own, a character
//! may be asked by several at once, and it stays open through a teleport.

use std::collections::btree_map::{BTreeMap, Entry};

use packets::agent::friend::{
    FriendAddRequest, FriendAddResponse, FriendAnswerRequest, FriendQuestion, FRIEND_ACCEPTED,
    FRIEND_DECLINED, FRIEND_EXPIRED, FRIEND_REFUSED,
};
use packets::Packet;

use super::list::{self, Friends};
use super::{NOBODY, WRONG_ONE};
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Questions>();
    r.handle(ask, Phases::GAME);
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

const ANSWER_STEPS: u64 = 30 * STEPS_PER_SECOND;

/// The longest name the original looks for, in bytes.
const LONGEST_NAME: usize = 32;

/// Why a character cannot be asked. The client has a text for each.
const FULL: u16 = 0x6408;
const FRIENDS_ALREADY: u16 = 0x6409;
const NOT_THERE: u16 = 0x640D;
/// The original answers with [`NOBODY`], for which its client has no text. This
/// is the code to the text it has, "You have already proposed to add friend.".
const ASKED_ALREADY: u16 = 0x640E;
const OTHER_FULL: u16 = 0x640F;

/// The open questions, by their numbers.
#[derive(Default)]
struct Questions {
    last: u32,
    open: BTreeMap<u32, Question>,
}

/// Who asks whom, by the characters' ids in the store.
struct Question {
    asker: u32,
    asked: u32,
    /// The step its time is up.
    due: u64,
}

/// 0x7302. The one of that name is asked. Who asks hears nothing yet, unless it
/// cannot be.
fn ask(world: &mut World, session: SessionId, request: FriendAddRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let jid = world.jid(uid).ok_or(Reason::NotHandled)?;
    let me = &world.player(uid).ok_or(Reason::NotHandled)?.character;
    let (asker, name) = (me.id, me.name.clone());
    let (asked, its_session) = match find(world, asker, &name, &request.name) {
        Ok(found) => found,
        Err(code) => {
            let refused = FriendAddResponse {
                result: 2,
                code,
                answer: None,
                asked: None,
            };
            world.send(session, Packet::FriendAddResponse(refused));
            return Ok(());
        }
    };
    let due = world.steps() + ANSWER_STEPS;
    let questions = world.state_mut::<Questions>();
    questions.last = questions.last.wrapping_add(1);
    let number = questions.last;
    let question = Question { asker, asked, due };
    questions.open.insert(number, question);
    let question = FriendQuestion {
        question: number,
        asker: jid,
        name,
    };
    world.send(its_session, Packet::FriendQuestion(question));
    Ok(())
}

/// The character `name`, if the character `me`, `my_name`, may ask it, and the
/// session that plays it; otherwise the code for why not. The checks come in the
/// original's order. Who loads the world cannot be asked and is not there [U].
fn find(world: &World, me: u32, my_name: &str, name: &str) -> Result<(u32, SessionId), u16> {
    let friends = world.state::<Friends>();
    if name.is_empty() || name.len() > LONGEST_NAME {
        return Err(NOBODY);
    }
    if name == my_name {
        return Err(WRONG_ONE);
    }
    if friends.of(me).any(|(_, friend)| friend.name == name) {
        return Err(FRIENDS_ALREADY);
    }
    if friends.is_full(me) {
        return Err(FULL);
    }
    let player = world.uid_named(name).and_then(|uid| world.player(uid));
    let player = player.filter(|player| player.character.name == name);
    let player = player.ok_or(NOT_THERE)?;
    let other = player.character.id;
    if friends.is_full(other) {
        return Err(OTHER_FULL);
    }
    let mut open = world.state::<Questions>().open.values();
    if open.any(|question| (question.asker, question.asked) == (me, other)) {
        return Err(ASKED_ALREADY);
    }
    Ok((other, player.session))
}

/// 0x3303. Only who was asked can answer.
fn answer(
    world: &mut World,
    session: SessionId,
    answer: FriendAnswerRequest,
) -> Result<(), Reason> {
    let player = world.player(world.uid(session)?);
    let me = player.ok_or(Reason::NotHandled)?.character.id;
    let open = &mut world.state_mut::<Questions>().open;
    let question = match open.entry(answer.question) {
        Entry::Occupied(question) if question.get().asked == me => question.remove(),
        _ => return Err(Reason::NotHandled),
    };
    let answer = match answer.answer {
        FRIEND_ACCEPTED => FRIEND_ACCEPTED,
        _ => FRIEND_REFUSED,
    };
    end(world, question, answer);
    Ok(())
}

/// Ends the questions whose time is up.
fn tend(world: &mut World) {
    let now = world.steps();
    let open = &mut world.state_mut::<Questions>().open;
    let due = open.extract_if(.., |_, question| question.due <= now);
    let due: Vec<Question> = due.map(|(_, question)| question).collect();
    for question in due {
        end(world, question, FRIEND_EXPIRED);
    }
}

/// A yes makes the two friends, and anything else both hear, unless one of them
/// has left the game.
fn end(world: &mut World, question: Question, answer: u8) {
    let Question { asker, asked, .. } = question;
    let present = &world.state::<Friends>().present;
    let (Some(who_asked), Some(who)) = (present.get(&asker), present.get(&asked)) else {
        return;
    };
    let (who_asked, who) = (who_asked.clone(), who.clone());
    if answer == FRIEND_ACCEPTED {
        list::befriend(world, (asker, who_asked), (asked, who));
        return;
    }
    let declined = FriendAddResponse {
        result: 2,
        code: FRIEND_DECLINED,
        answer: Some(answer),
        asked: Some(who.name),
    };
    for character in [asker, asked] {
        list::tell(
            world,
            character,
            Packet::FriendAddResponse(declined.clone()),
        );
    }
}
