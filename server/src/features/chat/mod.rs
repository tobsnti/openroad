//! Chat in the game (0x7025). A line goes into a channel, and the module that
//! has the channel says who hears it ([`Registrar::channel`]). The local one
//! (type 1, "all") is this module's: the speaker and every client it is shown
//! to. Whispers (type 2), which name their hearer, are not handled yet.
//!
//! The speaker gets an acknowledgement (0xB025) and hears its own line (0x3026).
//! In the local channel the line comes first and names the speaker by its
//! unique id. The vSRO server does it in that order for a GM's local line, as
//! type 3 (two GM accounts, each received its own line) [V capture, peer vSRO];
//! for an ordinary player the type stays 1 [U]. In the others the
//! acknowledgement comes first and the line carries the speaker's name
//! [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 3 of 3 lines to a party].

#[cfg(test)]
mod tests;

use packets::agent::chat::chat_type;
use packets::agent::prelude::{ChatRequest, ChatResponse, ChatUpdate};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(say, Phases::GAME);
    r.channel(chat_type::ALL, |world, uid| Ok(world.observers(uid)));
}

/// The longest line passed on, in bytes. The value is ours, the original's is
/// unknown [U]: far more than anybody types and far less than a frame. 0x3026
/// is longer than the request it answers, so a line that fills a frame has no
/// answer that fits one.
const MAX_LINE: usize = 1024;

/// 0x7025. Who may not speak in the channel gets 0xB025 `{2, code}`.
fn say(world: &mut World, session: SessionId, request: ChatRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (kind, message) = (request.chat_type, request.message);
    if message.len() > MAX_LINE {
        return Err(Reason::NotHandled);
    }
    let hearers = world.hearers(kind, uid).ok_or(Reason::NotHandled)?;
    let answer = Packet::ChatResponse(ChatResponse {
        result: if hearers.is_ok() { 1 } else { 2 },
        error: hearers.as_ref().err().copied(),
        chat_type: kind,
        chat_index: request.chat_index,
    });
    let Ok(hearers) = hearers else {
        world.send(session, answer);
        return Ok(());
    };
    if kind == chat_type::ALL {
        let line = ChatUpdate::All {
            sender_id: uid,
            message,
        };
        world.broadcast(&hearers, Packet::ChatUpdate(line));
        world.send(session, answer);
    } else {
        let speaker = world.player(uid);
        let speaker = speaker.expect("a character in the game has a player");
        // Behind the channel's number every other line is the same two strings.
        let line = ChatUpdate::Other {
            kind,
            sender: speaker.character.name.clone(),
            message,
        };
        world.send(session, answer);
        world.broadcast(&hearers, Packet::ChatUpdate(line));
    }
    Ok(())
}
