//! What the clients send and get in the tests of several modules.

use bytes::Bytes;
use packets::agent::prelude::{ChatRequest, SelectEntityRequest};

use super::{frames, send};
use crate::store::AccountId;
use crate::world::{SessionId, World};

/// 0x7045 from `session`: select `npc`.
pub(crate) fn select(world: &mut World, session: SessionId, npc: u32) {
    send(world, session, SelectEntityRequest { unique_id: npc });
}

/// 0x3080 from `session`: the answer `body`.
pub(crate) fn answer(world: &mut World, session: SessionId, body: &[u8]) {
    world.receive(session, 0x3080, Bytes::copy_from_slice(body));
}

/// 0x7025 from `session`: `message` to the channel `chat_type`, the client's third
/// line.
pub(crate) fn say(world: &mut World, session: SessionId, chat_type: u8, message: &str) {
    let line = ChatRequest {
        chat_type,
        chat_index: 3,
        receiver: None,
        message: message.to_owned(),
    };
    send(world, session, line);
}

/// The chat frames `session` was sent.
pub(crate) fn chat(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = frames(world, session);
    frames.retain(|(opcode, _)| [0xB025, 0x3026].contains(opcode));
    frames
}

/// What the clients were sent so far is dropped.
pub(crate) fn drop_frames(world: &mut World, cast: &[(SessionId, u32)]) {
    for (session, _) in cast {
        world.take_frames(*session);
    }
}

/// The character `uid` logs out, and is erased as 7 days after its deletion.
pub(crate) fn erase(world: &mut World, session: SessionId, uid: u32) {
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(session);
    let account = AccountId(character.id);
    world.act(|world| world.erase_character(account, &character));
}

/// 0x304E: the gold the character has now.
pub(crate) fn gold(amount: u64) -> (u16, Vec<u8>) {
    (0x304E, [&[1], &amount.to_le_bytes()[..], &[0]].concat())
}

/// The body of an answer that refuses with `code`.
pub(crate) fn refusal(code: u16) -> Vec<u8> {
    [&[2][..], &code.to_le_bytes()].concat()
}

/// `text` with its length before it.
pub(crate) fn text(text: &str) -> Vec<u8> {
    let length = (text.len() as u16).to_le_bytes();
    [&length, text.as_bytes()].concat()
}
