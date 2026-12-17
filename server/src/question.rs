//! The question the server asks a player through the 0x3080 popup, and how it
//! ends: with the answer, or after 30 s without one.
//!
//! The question knows no party or trade. It holds who asked whom what and
//! hands its end to the owner of its topic. A target has at most one open
//! question, as the original files it under the target's id
//! [F OpenVSRO, 3fd41c714]; the owners check [`pending`] before they ask.

use packets::agent::ingame::{GameInvite, InvitePetition, InviteResponse, PETITION_PARTY_CREATION};
use packets::Packet;

use crate::party;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Phase, Reason, SessionId, World};

/// The original waits 30 s for the answer [F OpenVSRO, 3fd41c714]; the vSRO
/// server's three timeouts came 29.70 to 30.39 s after its question
/// [V capture, peer vSRO].
const ANSWER_STEPS: u64 = 30 * STEPS_PER_SECOND;

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Topic {
    /// 0x7060's: found a party with these setup flags.
    NewParty { setup: u8 },
}

/// An open question, filed under its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    asker: u32,
    topic: Topic,
    /// The step its time is up.
    due: u64,
}

/// How a question ended.
pub(crate) enum End {
    Answered(InviteResponse),
    Expired,
}

/// Asks `target` `topic` for `asker`.
pub(crate) fn ask(world: &mut World, asker: u32, target: u32, topic: Topic) {
    let session = world
        .player(target)
        .expect("the asker found the target")
        .session;
    let petition = match topic {
        Topic::NewParty { setup } => InvitePetition {
            petition: PETITION_PARTY_CREATION,
            unique_id: asker,
            setup: Some(setup),
            academy_text: None,
        },
    };
    world.send(session, Packet::GameInvite(GameInvite::Petition(petition)));
    let due = world.steps() + ANSWER_STEPS;
    world
        .questions
        .insert(target, Question { asker, topic, due });
}

/// Whether `uid` asks or is asked a question: the original's party byte 1
/// [F OpenVSRO, 3fd41c714].
pub(crate) fn pending(world: &World, uid: u32) -> bool {
    world.questions.contains_key(&uid) || world.questions.values().any(|q| q.asker == uid)
}

/// 0x3080 from the client: the answer to its open question. Without one the
/// answer is dropped, as the original drops it [F OpenVSRO, 3fd41c714].
pub(crate) fn answer(world: &mut World, session: SessionId, packet: Packet) -> Result<(), Reason> {
    let Packet::GameInvite(GameInvite::Response(response)) = packet else {
        return Err(Reason::NotHandled);
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let question = world.questions.remove(&uid).ok_or(Reason::NotHandled)?;
    end(world, uid, question, End::Answered(response));
    Ok(())
}

/// Ends the questions whose time is up. A target that left the world keeps
/// its question until then, so its asker hears the timeout [S].
pub(crate) fn tend(world: &mut World) {
    let now = world.steps();
    let due: Vec<u32> = world
        .questions
        .iter()
        .filter(|(_, q)| q.due <= now)
        .map(|(target, _)| *target)
        .collect();
    for target in due {
        let question = world.questions.remove(&target).expect("listed above");
        end(world, target, question, End::Expired);
    }
}

fn end(world: &mut World, target: u32, question: Question, end: End) {
    match question.topic {
        Topic::NewParty { setup } => {
            party::founding_ended(world, question.asker, target, setup, end)
        }
    }
}
