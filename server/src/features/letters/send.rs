//! A character writes a letter to one other (0x7309), or one to many (0x730C).

use std::collections::BTreeMap;

use packets::agent::letter::{
    LetterFailure, LetterGroupRequest, LetterGroupResponse, LetterSendRequest, LetterSendResponse,
    LONGEST_LETTER, MOST_LETTERS,
};
use packets::Packet;

use super::mailbox::{deliver, Letter, Letters};
use crate::clock::unix_now;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(send, Phases::GAME);
    r.handle(send_to_group, Phases::GAME);
}

/// Why a letter is not sent.
const NO_RECEIVER: u16 = 3;
const NO_SUCH_GROUP: u16 = 5;
const NOT_THERE: u16 = 0x640D;
const WRONG_TEXT: u16 = 0x6410;
const FULL: u16 = 0x6414;

/// 0x7309.
fn send(world: &mut World, session: SessionId, request: LetterSendRequest) -> Result<(), Reason> {
    let letter = letter(world, world.uid(session)?, request.text)?;
    let receivers = [request.receiver];
    let sent = check(&receivers, &letter.text).and_then(|()| write(world, &receivers[0], letter));
    let answer = match sent {
        Ok(()) => LetterSendResponse::Sent,
        Err(code) => LetterSendResponse::Refused { code },
    };
    world.send(session, Packet::LetterSendResponse(answer));
    Ok(())
}

/// 0x730C. The answer names who does not get the letter, by the alphabet and
/// each once.
fn send_to_group(
    world: &mut World,
    session: SessionId,
    request: LetterGroupRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let letter = letter(world, uid, request.text)?;
    let group = world.receivers(request.kind, uid, request.receivers);
    let receivers = group.unwrap_or(Err(NO_SUCH_GROUP)).and_then(|receivers| {
        check(&receivers, &letter.text)?;
        Ok(receivers)
    });
    let answer = match receivers {
        Ok(receivers) => {
            let mut failed = BTreeMap::new();
            for receiver in receivers {
                if let Err(code) = write(world, &receiver, letter.clone()) {
                    failed.insert(receiver, code);
                }
            }
            let failure = |(receiver, code)| LetterFailure { receiver, code };
            let failed = failed.into_iter().map(failure).collect();
            LetterGroupResponse::Sent { failed }
        }
        Err(code) => LetterGroupResponse::Refused { code },
    };
    world.send(session, Packet::LetterGroupResponse(answer));
    Ok(())
}

/// The letter that the character `uid` writes now.
fn letter(world: &World, uid: u32, text: String) -> Result<Letter, Reason> {
    let me = &world.player(uid).ok_or(Reason::NotHandled)?.character;
    Ok(Letter {
        sender: me.name.clone(),
        ref_id: me.ref_id,
        sent: unix_now(),
        text,
        is_read: false,
    })
}

/// Whether the letter can be sent at all. The checks come in the original's
/// order.
fn check(receivers: &[String], text: &str) -> Result<(), u16> {
    if receivers.is_empty() || receivers.iter().any(String::is_empty) {
        return Err(NO_RECEIVER);
    }
    if text.is_empty() || text.len() > LONGEST_LETTER {
        return Err(WRONG_TEXT);
    }
    Ok(())
}

/// The character `receiver` gets the letter, or the code says why it does not.
/// A character may write to itself, and the capitals of a name do not count
/// [U].
fn write(world: &mut World, receiver: &str, letter: Letter) -> Result<(), u16> {
    let receiver = world.character_named(receiver).ok_or(NOT_THERE)?;
    if world.state::<Letters>().of(receiver).count() >= MOST_LETTERS {
        return Err(FULL);
    }
    deliver(world, receiver, letter);
    Ok(())
}
