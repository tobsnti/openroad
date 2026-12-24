//! Chat in the game, the local channel (type 1, "all"): a line goes to the
//! speaker and to every client the speaker is shown to (0x3026), then the
//! speaker gets the acknowledgement (0xB025). The vSRO server does it in that
//! order for a GM's local line, as type 3 (two GM accounts, each received its
//! own line) [V capture, peer vSRO]; for an ordinary player the type stays 1
//! [U]. The other channels come with parties, guilds and whispers.

use packets::agent::chat::chat_type;
use packets::agent::prelude::{ChatRequest, ChatResponse, ChatUpdate};
use packets::Packet;

use crate::world::{Phase, Reason, SessionId, World};

/// The longest line passed on, in bytes. The value is ours, the original's is
/// unknown [U]: far more than anybody types and far less than a frame. 0x3026
/// is longer than the request it answers, so a line that fills a frame has no
/// answer that fits one.
const MAX_LINE: usize = 1024;

/// 0x7025.
pub(crate) fn say(world: &mut World, session: SessionId, packet: Packet) -> Result<(), Reason> {
    let Packet::ChatRequest(request) = packet else {
        unreachable!("0x7025 decodes to ChatRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let ChatRequest {
        chat_type: chat_type::ALL,
        chat_index,
        message,
        ..
    } = request
    else {
        return Err(Reason::NotHandled);
    };
    if message.len() > MAX_LINE {
        return Err(Reason::NotHandled);
    }
    let line = ChatUpdate::All {
        sender_id: uid,
        message,
    };
    let listeners = world.observers(uid);
    world.broadcast(&listeners, Packet::ChatUpdate(line));
    let ack = ChatResponse {
        result: 1,
        error: None,
        chat_type: chat_type::ALL,
        chat_index,
    };
    world.send(session, Packet::ChatResponse(ack));
    Ok(())
}
