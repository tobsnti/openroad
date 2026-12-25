//! The question the server asks a character through the 0x3080 popup, and how
//! it ends: with the answer, or after 30 s without one.
//!
//! Idea: one popup serves every invitation, to a party, a trade or a guild,
//! and its answer names neither the asker nor the kind. So the question is
//! kept here, under the character asked, together with the function that is
//! given its end. A feature asks with [`ask`] and acts in that function; this
//! module knows no feature, and no feature sees another's answer.
//!
//! A character has at most one open question, whatever the kinds
//! [F OpenVSRO, 3fd41c714]. The question is kept by the unique id it was
//! asked under. So one asked before a teleport cannot be answered after it,
//! and like one whose character logged out it ends when its time is up [S],
//! unless its feature takes it back before ([`withdraw`]).

use std::collections::BTreeMap;

use packets::agent::ingame::{
    InvitePetition, InviteResponse, PETITION_EXCHANGE, PETITION_PARTY_CREATION,
};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::distance;
use crate::world::{Player, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Questions>();
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, tend);
}

/// The original waits 30 s for the answer [F OpenVSRO, 3fd41c714]; the vSRO
/// server's three timeouts came 29.70 to 30.39 s after its question
/// [V capture, peer vSRO].
const ANSWER_STEPS: u64 = 30 * STEPS_PER_SECOND;

/// The code the original answers an asker with whose target has an open
/// question already, for a party and a trade alike [F OpenVSRO, 3fd41c714].
const ALREADY_ASKED: u16 = 2;

/// How far from the asker a character may stand that is asked into a party or
/// a guild, and the codes for one that cannot be asked
/// [F OpenVSRO, 3fd41c714].
const REACH: f32 = 600.0;
const UNKNOWN_TARGET: u16 = 0;
const INVALID_TARGET: u16 = 3;
const TOO_FAR: u16 = 4;

/// What was asked, and whom.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Question {
    /// The unique id of the character asked.
    pub target: u32,
    /// What its client was sent: the kind, the asker's unique id, and what the
    /// kind adds to them.
    pub petition: InvitePetition,
}

impl Question {
    /// The unique id of the character that asks.
    pub fn asker(&self) -> u32 {
        self.petition.unique_id
    }
}

/// How a question ended. What an answer byte and a code mean is the feature's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// `01` and this byte; the client sends 1 for its yes, and 0 for its no
    /// where the question is not a party's.
    Answer(u8),
    /// `02` and this code: the client's no to a party.
    Refusal(u16),
    /// No answer in time.
    Expired,
}

/// Acts on the end of a question. The asker and the target may both have left
/// the game since it was asked ([`World::session_of`]).
pub(crate) type Ended = fn(&mut World, Question, End);

/// The open questions, by the character asked.
#[derive(Default)]
struct Questions(BTreeMap<u32, Open>);

struct Open {
    question: Question,
    ended: Ended,
    /// The step its time is up.
    due: u64,
}

/// The character `target`, if the character `uid` may ask it into its party or
/// its guild as far as both have the same rule; otherwise the code for why not:
/// the client was not shown it, it is no player in the game, or it stands too
/// far.
pub(crate) fn within_reach(world: &World, uid: u32, target: u32) -> Result<&Player, u16> {
    let me = world.player(uid).ok_or(INVALID_TARGET)?;
    if !world.knows(me.session, target) {
        return Err(UNKNOWN_TARGET);
    }
    let other = world.player(target).ok_or(INVALID_TARGET)?;
    if world.session_of(target).is_none() {
        return Err(INVALID_TARGET);
    }
    if distance(me.character.position, other.character.position) > REACH {
        return Err(TOO_FAR);
    }
    Ok(other)
}

/// Asks the character `target` what `petition` says, for the character it
/// names. `ended` is called once, with the answer or when the time is up; the
/// asker is told nothing before. The error is the code for the asker of a
/// target that is asked something already.
pub(crate) fn ask(
    world: &mut World,
    target: u32,
    petition: InvitePetition,
    ended: Ended,
) -> Result<(), u16> {
    let due = world.steps() + ANSWER_STEPS;
    let questions = &mut world.state_mut::<Questions>().0;
    if questions.contains_key(&target) {
        return Err(ALREADY_ASKED);
    }
    let question = Question {
        target,
        petition: petition.clone(),
    };
    let open = Open {
        question,
        ended,
        due,
    };
    questions.insert(target, open);
    if let Some(session) = world.session_of(target) {
        world.send(session, Packet::InvitePetition(petition));
    }
    Ok(())
}

/// The kinds whose asker waits: the original sets the party byte or the trade
/// byte of both sides [F OpenVSRO, 3fd41c714]. Who asks into the party or the
/// guild it is in stays free, and may ask several.
const ASKER_WAITS: [u8; 2] = [PETITION_EXCHANGE, PETITION_PARTY_CREATION];

/// The open questions that keep the character `uid` busy: the one it is asked,
/// and those it waits for as the asker. This is the original's party byte 1 and
/// trade byte 1 [F OpenVSRO, 3fd41c714].
pub(crate) fn busy_with(world: &World, uid: u32) -> impl Iterator<Item = &Question> {
    let open = world.state::<Questions>().0.values();
    let waits = move |q: &Question| q.asker() == uid && ASKER_WAITS.contains(&q.petition.petition);
    open.map(|open| &open.question)
        .filter(move |q| q.target == uid || waits(q))
}

/// Takes back the question the character `target` is asked, if one is open.
/// Its end is not told.
pub(crate) fn withdraw(world: &mut World, target: u32) {
    world.state_mut::<Questions>().0.remove(&target);
}

/// 0x3080 from the client: the end of the question its character was asked.
/// Without one the answer is dropped, as the original drops it
/// [F OpenVSRO, 3fd41c714].
fn answer(world: &mut World, session: SessionId, response: InviteResponse) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let questions = &mut world.state_mut::<Questions>().0;
    let open = questions.remove(&uid).ok_or(Reason::NotHandled)?;
    let end = match response {
        InviteResponse::Answer(answer) => End::Answer(answer),
        InviteResponse::Refusal { code, .. } => End::Refusal(code),
    };
    (open.ended)(world, open.question, end);
    Ok(())
}

/// Ends the questions whose time is up.
fn tend(world: &mut World) {
    let now = world.steps();
    let questions = &mut world.state_mut::<Questions>().0;
    let due: Vec<Open> = questions
        .extract_if(.., |_, open| open.due <= now)
        .map(|(_, open)| open)
        .collect();
    for open in due {
        (open.ended)(world, open.question, End::Expired);
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use packets::agent::ingame::PETITION_GUILD;

    use super::*;
    use crate::features::testing::{character, enter, frames, shard, steps, teleport};
    use crate::refdata::RefData;
    use crate::world::Event;

    /// What the trade and the guild of these tests heard: which of the two,
    /// who asked, who was asked, and the end.
    #[derive(Default)]
    struct Heard(Vec<(&'static str, u32, u32, End)>);

    fn trade_ended(world: &mut World, question: Question, end: End) {
        let heard = ("trade", question.asker(), question.target, end);
        world.state_mut::<Heard>().0.push(heard);
    }

    fn guild_ended(world: &mut World, question: Question, end: End) {
        let heard = ("guild", question.asker(), question.target, end);
        world.state_mut::<Heard>().0.push(heard);
    }

    fn petition(kind: u8, asker: u32) -> InvitePetition {
        InvitePetition {
            petition: kind,
            unique_id: asker,
            setup: None,
            academy_text: None,
        }
    }

    fn trade(world: &mut World, asker: u32, target: u32) -> Result<(), u16> {
        let petition = petition(PETITION_EXCHANGE, asker);
        ask(world, target, petition, trade_ended)
    }

    fn guild(world: &mut World, asker: u32, target: u32) -> Result<(), u16> {
        ask(world, target, petition(PETITION_GUILD, asker), guild_ended)
    }

    fn heard(world: &mut World) -> Vec<(&'static str, u32, u32, End)> {
        std::mem::take(&mut world.state_mut::<Heard>().0)
    }

    fn answer(world: &mut World, session: SessionId, body: &[u8]) {
        world.receive(session, 0x3080, Bytes::copy_from_slice(body));
    }

    fn dropped(session: SessionId) -> Event {
        Event::Rejected {
            session,
            opcode: 0x3080,
            len: 2,
            reason: Reason::NotHandled,
        }
    }

    /// Four characters in the game.
    fn four() -> (World, [(SessionId, u32); 4]) {
        let cast = ["Ada", "Bela", "Cleo", "Dora"];
        let cast = cast.map(|name| character(name, 969.0, 1419.0)).to_vec();
        let (world, entered) = shard(RefData::default(), |r| r.state::<Heard>(), cast);
        (world, entered.try_into().expect("four came in"))
    }

    /// The questions of two features share the opcode: each target sees its
    /// own popup, and each end reaches the feature that asked, once.
    #[test]
    fn each_feature_hears_the_end_of_its_own_question() {
        let (mut world, [(_, ada), (bela, bela_uid), (_, cleo), (dora, dora_uid)]) = four();
        assert_eq!(trade(&mut world, ada, bela_uid), Ok(()));
        assert_eq!(guild(&mut world, cleo, dora_uid), Ok(()));
        let popup = |kind: u8, asker: u32| {
            let body = [&[kind][..], &asker.to_le_bytes()].concat();
            vec![(0x3080, body)]
        };
        assert_eq!(frames(&mut world, bela), popup(1, ada));
        assert_eq!(frames(&mut world, dora), popup(5, cleo));
        answer(&mut world, dora, &[2, 0x17, 0x2C]);
        let refused = ("guild", cleo, dora_uid, End::Refusal(0x2C17));
        assert_eq!(heard(&mut world), [refused]);
        answer(&mut world, bela, &[1, 1]);
        let agreed = ("trade", ada, bela_uid, End::Answer(1));
        assert_eq!(heard(&mut world), [agreed]);
        answer(&mut world, bela, &[1, 1]);
        assert_eq!(heard(&mut world), []);
        assert_eq!(world.take_events(), [dropped(bela)]);
    }

    /// A character is asked one thing at a time, whatever the kinds; the first
    /// question stays open, and with its answer the way is free.
    #[test]
    fn a_target_is_asked_one_thing_at_a_time() {
        let (mut world, [(_, ada), (bela, bela_uid), (_, cleo), _]) = four();
        assert_eq!(trade(&mut world, ada, bela_uid), Ok(()));
        frames(&mut world, bela);
        assert_eq!(trade(&mut world, cleo, bela_uid), Err(2));
        assert_eq!(guild(&mut world, cleo, bela_uid), Err(2));
        assert_eq!(frames(&mut world, bela), []);
        answer(&mut world, bela, &[1, 0]);
        let refused = ("trade", ada, bela_uid, End::Answer(0));
        assert_eq!(heard(&mut world), [refused]);
        assert_eq!(guild(&mut world, cleo, bela_uid), Ok(()));
    }

    /// A trade keeps both busy. Who asks into its guild stays free: Cleo asks
    /// two.
    #[test]
    fn a_question_keeps_its_target_busy_and_a_trade_its_asker() {
        let (mut world, [(_, ada), (_, bela), (_, cleo), (_, dora)]) = four();
        trade(&mut world, ada, bela).unwrap();
        guild(&mut world, cleo, dora).unwrap();
        guild(&mut world, cleo, ada).unwrap();
        let kinds = |uid| -> Vec<u8> {
            busy_with(&world, uid)
                .map(|q| q.petition.petition)
                .collect()
        };
        assert_eq!((kinds(ada), kinds(bela)), (vec![5, 1], vec![1]));
        assert_eq!((kinds(cleo), kinds(dora)), (vec![], vec![5]));
    }

    /// The question stays open for 899 steps and is over in the 900th, 30 s;
    /// an answer after that is dropped.
    #[test]
    fn a_question_is_over_after_30_s() {
        let (mut world, [(_, ada), (bela, bela_uid), ..]) = four();
        trade(&mut world, ada, bela_uid).unwrap();
        steps(&mut world, 899);
        assert_eq!(heard(&mut world), []);
        world.step();
        let expired = ("trade", ada, bela_uid, End::Expired);
        assert_eq!(heard(&mut world), [expired]);
        answer(&mut world, bela, &[1, 1]);
        assert_eq!(heard(&mut world), []);
        assert_eq!(world.take_events(), [dropped(bela)]);
    }

    /// A target that teleports cannot answer any more, since it comes back
    /// under another unique id; it may be asked anew at once. The feature
    /// hears that the time is up.
    #[test]
    fn a_teleport_leaves_the_question_without_an_answer() {
        let (mut world, [(_, ada), (bela, before), (_, cleo), _]) = four();
        guild(&mut world, ada, before).unwrap();
        let after = teleport(&mut world, bela, 100.0, 100.0);
        answer(&mut world, bela, &[1, 1]);
        assert_eq!(heard(&mut world), []);
        assert_eq!(world.take_events()[1..], [dropped(bela)]);
        assert_eq!(guild(&mut world, cleo, after), Ok(()));
        answer(&mut world, bela, &[1, 1]);
        let agreed = ("guild", cleo, after, End::Answer(1));
        assert_eq!(heard(&mut world), [agreed]);
        steps(&mut world, 900);
        let expired = ("guild", ada, before, End::Expired);
        assert_eq!(heard(&mut world), [expired]);
    }

    /// The same for a target whose session ends, and that comes back.
    #[test]
    fn a_target_that_left_the_game_does_not_answer() {
        let (mut world, [(_, ada), (bela, before), ..]) = four();
        guild(&mut world, ada, before).unwrap();
        world.disconnect(bela);
        let (bela, _) = enter(&mut world, "Bela");
        answer(&mut world, bela, &[1, 1]);
        assert_eq!(heard(&mut world), []);
        steps(&mut world, 900);
        let expired = ("guild", ada, before, End::Expired);
        assert_eq!(heard(&mut world), [expired]);
    }
}
