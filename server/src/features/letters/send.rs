//! 0x7309: a character writes a letter to one other.

use packets::agent::letter::{LetterSendRequest, LetterSendResponse, LONGEST_LETTER, MOST_LETTERS};
use packets::Packet;

use super::mailbox::{deliver, Letter, Letters};
use crate::clock::unix_now;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(send, Phases::GAME);
}

/// Why a letter is not sent.
const NO_RECEIVER: u16 = 3;
const NOT_THERE: u16 = 0x640D;
const WRONG_TEXT: u16 = 0x6410;
const FULL: u16 = 0x6414;

/// 0x7309.
fn send(world: &mut World, session: SessionId, request: LetterSendRequest) -> Result<(), Reason> {
    let player = world.player(world.uid(session)?);
    let me = &player.ok_or(Reason::NotHandled)?.character;
    let (sender, ref_id) = (me.name.clone(), me.ref_id);
    let answer = match receiver(world, &request) {
        Ok(receiver) => {
            let letter = Letter {
                sender,
                ref_id,
                sent: unix_now(),
                text: request.text,
                is_read: false,
            };
            deliver(world, receiver, letter);
            LetterSendResponse::Sent
        }
        Err(code) => LetterSendResponse::Refused { code },
    };
    world.send(session, Packet::LetterSendResponse(answer));
    Ok(())
}

/// The character that gets the letter, or the code for why nobody does. The
/// checks come in the original's order. A character may write to itself, and
/// the capitals of a name do not count [U].
fn receiver(world: &World, letter: &LetterSendRequest) -> Result<u32, u16> {
    if letter.receiver.is_empty() {
        return Err(NO_RECEIVER);
    }
    if letter.text.is_empty() || letter.text.len() > LONGEST_LETTER {
        return Err(WRONG_TEXT);
    }
    let receiver = world.character_named(&letter.receiver).ok_or(NOT_THERE)?;
    if world.state::<Letters>().of(receiver).count() >= MOST_LETTERS {
        return Err(FULL);
    }
    Ok(receiver)
}
