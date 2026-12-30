//! Chat in the game (0x7025). A line goes into a channel, and the module that
//! has the channel says who hears it ([`Registrar::channel`]). Three are this
//! module's own. The local one (type 1, "all") reaches the speaker and every
//! client it is shown to, as the original's does: it goes to the block the
//! speaker stands in and those around it, from which the speaker is seen
//! [F OpenVSRO, e404152d5]. What a game master says there is of type 3,
//! whichever of the two its client asked for. A whisper (type 2) names its one
//! hearer. A notice (type 7) is a game master's and reaches everyone in the game,
//! naming nobody.
//!
//! The speaker gets an acknowledgement (0xB025) and hears its own line (0x3026).
//! In the local channel the line comes first and names the speaker by its
//! unique id. The vSRO server does it in that order for a GM's local line, as
//! type 3 (two GM accounts, each received its own line) [V capture, peer vSRO];
//! for an ordinary player the type is 1 [F OpenVSRO, e404152d5]. In the others the
//! acknowledgement comes first and the line carries the speaker's name
//! [F OpenVSRO, 3fd41c714] [V capture, peer vSRO: 3 of 3 lines to a party].
//!
//! Whose whispers a character does not hear is in [`blocked`], and the item that speaks to all
//! players in [`global`].

pub(crate) mod api;
mod blocked;
mod flood;
mod global;
mod tables;
#[cfg(test)]
mod tests;

use packets::agent::chat::{chat_type, ChatRestriction};
use packets::agent::prelude::{ChatRequest, ChatResponse, ChatUpdate};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::sight::shown_name;
use crate::world::{Reason, SessionId, World};

use flood::Line;

pub(crate) fn register(r: &mut Registrar) {
    blocked::register(r);
    flood::register(r);
    global::register(r);
    r.handle(say, Phases::GAME);
}

/// The longest line passed on, in characters. The original counts bytes of a
/// code page [F OpenVSRO, e404152d5], where a Latin letter is one; here the text
/// is UTF-8, where some are two.
const MAX_LINE: usize = 128;

/// What 0xB025 tells who may not speak [F OpenVSRO, e404152d5].
const NO_SUCH_HEARER: u16 = 3;
const NOTHING_SAID: u16 = 0x2007;
const NO_GAME_MASTER: u16 = 0x2008;
const SILENCED: u16 = 0x200D;

/// 0x7025. Who may not speak there gets 0xB025 `{2, code}`.
fn say(world: &mut World, session: SessionId, request: ChatRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let gm = world.is_gm(uid);
    let message = cut(request.message);
    let kind = match request.chat_type {
        chat_type::ALL | chat_type::ALL_GM if gm => chat_type::ALL_GM,
        chat_type::ALL_GM => chat_type::ALL,
        kind => kind,
    };
    let hearers = match kind {
        chat_type::ALL => match flood::count(world, uid) {
            Line::Heard => Ok(world.observers(uid)),
            Line::Unheard => Err(SILENCED),
            Line::OneTooMany => {
                let seconds = flood::SILENCE_SECONDS;
                let silence = ChatRestriction { seconds };
                world.send(session, Packet::ChatRestriction(silence));
                return Ok(());
            }
        },
        chat_type::ALL_GM => Ok(world.observers(uid)),
        chat_type::NOTICE if gm => Ok(everyone(world)),
        chat_type::NOTICE => Err(NO_GAME_MASTER),
        chat_type::PM => {
            let name = request.receiver.unwrap_or_default();
            whispered_to(world, uid, &name, &message)
        }
        _ => world.hearers(kind, uid).ok_or(Reason::NotHandled)?,
    };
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
    let line = Packet::ChatUpdate(match kind {
        chat_type::ALL => ChatUpdate::All {
            sender_id: uid,
            message,
        },
        chat_type::ALL_GM => ChatUpdate::AllGm {
            sender_id: uid,
            message,
        },
        chat_type::NOTICE => ChatUpdate::Notice { message },
        _ => {
            let speaker = world.player(uid);
            let speaker = speaker.expect("a character in the game has a player");
            // In these two a character in the suit of its job goes by its alias
            // [F OpenVSRO, e404152d5].
            let sender = match kind {
                chat_type::PARTY | chat_type::STALL => shown_name(world, uid),
                _ => speaker.character.name.clone(),
            };
            // Behind the channel's number every other line is the same two strings.
            ChatUpdate::Other {
                kind,
                sender,
                message,
            }
        }
    });
    if matches!(kind, chat_type::ALL | chat_type::ALL_GM) {
        world.broadcast(&hearers, line);
        world.send(session, answer);
    } else {
        world.send(session, answer);
        world.broadcast(&hearers, line);
    }
    Ok(())
}

/// Everyone in the game reads `message` as a notice. For the operator of the server, who needs
/// no character for it [F OpenVSRO, e404152d5].
pub fn announce(world: &mut World, message: String) {
    let hearers = everyone(world);
    let message = cut(message);
    world.broadcast(&hearers, Packet::ChatUpdate(ChatUpdate::Notice { message }));
}

/// The NPC, monster or character `uid` says a text of the players' own files, by its `key`. Whoever
/// sees the speaker reads it in the chat and over its head [F OpenVSRO, e404152d5:
/// CGObjChar::SendProxyChat].
pub fn say_by(world: &mut World, uid: u32, key: &str) {
    let hearers = world.observers(uid);
    let line = ChatUpdate::Npc {
        sender_id: uid,
        message: key.to_owned(),
    };
    world.broadcast(&hearers, Packet::ChatUpdate(line));
}

/// Every NPC and monster that is `ref_id` in `characterdata` says it ([`say_by`]). `false` if there
/// is none.
pub fn have_say(world: &mut World, ref_id: u32, key: &str) -> bool {
    let npcs = world.npcs().filter(|(_, npc)| npc.ref_id == ref_id);
    let monsters = world
        .monsters()
        .filter(|(_, monster)| monster.ref_id == ref_id);
    let speakers = npcs.map(|(uid, _)| uid).chain(monsters.map(|(uid, _)| uid));
    let speakers: Vec<_> = speakers.collect();
    for uid in &speakers {
        say_by(world, *uid, key);
    }
    !speakers.is_empty()
}

fn everyone(world: &World) -> Vec<SessionId> {
    let players = world.players();
    players.map(|(_, player)| player.session).collect()
}

/// `message` without what is too long of it, as the original passes it on
/// [F OpenVSRO, e404152d5].
fn cut(mut message: String) -> String {
    if let Some((end, _)) = message.char_indices().nth(MAX_LINE) {
        message.truncate(end);
        message.push_str("...");
    }
    message
}

/// Who hears what the character `uid` whispers: the one of that very `name`,
/// but nobody if it is the speaker itself or blocks it [F OpenVSRO, e404152d5].
/// Who loads the world cannot be told and is not found; the original loses the
/// line and tells the speaker it was heard [U].
fn whispered_to(world: &World, uid: u32, name: &str, message: &str) -> Result<Vec<SessionId>, u16> {
    if message.is_empty() {
        return Err(NOTHING_SAID);
    }
    let named = world.player_named(name);
    let named = named.filter(|(_, player)| player.character.name == name);
    let (hearer, player) = named.ok_or(NO_SUCH_HEARER)?;
    Ok(if hearer == uid || blocked::blocks(world, hearer, uid) {
        Vec::new()
    } else {
        vec![player.session]
    })
}
