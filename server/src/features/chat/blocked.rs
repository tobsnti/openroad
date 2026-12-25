//! Whose whispers a character does not hear (0x730D). It blocks them by name,
//! and its client is sent the names with its record (0x3013). Who is blocked is
//! not told so: its whisper counts as heard [F OpenVSRO, e404152d5].

use std::collections::BTreeSet;

use packets::agent::chat::WhisperBlockAction::{Block, Unblock};
use packets::agent::chat::{WhisperBlockRequest, WhisperBlockResponse};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_blocked_whispers.sql")];
    r.persist::<Blocked>("chat", steps);
    r.handle(change, Phases::GAME);
    r.record(
        |record| Some(&mut record.extras.as_mut()?.blocked_whispers),
        names,
    );
    r.on_erase(|world, character| {
        world.state_mut::<Blocked>().0.remove(character.id);
    });
}

/// How many names a character can block [F OpenVSRO, e404152d5].
const MOST: usize = 20;

/// What 0xB30D says [F OpenVSRO, e404152d5].
const DONE: u8 = 0;
const BLOCKED_ALREADY: u8 = 1;
const WRONG_NAME: u8 = 2;
const LIST_FULL: u8 = 3;
const NO_NAME: u8 = 4;

/// By the characters' ids in the store.
pub(super) struct Blocked(pub Kept<Names>);

/// The names one character blocks, in the order its client is sent them.
#[derive(Clone, Default)]
pub(super) struct Names(pub BTreeSet<String>);

/// 0x730D. A name has to match with its capitals, as it does for a whisper. It
/// may be nobody's: whether the original refuses that is up to its database [U].
fn change(
    world: &mut World,
    session: SessionId,
    request: WhisperBlockRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let player = world.player(uid);
    let player = player.expect("a character in the game has a player");
    let (me, my_name) = (player.character.id, player.character.name.clone());
    let WhisperBlockRequest { action, name } = request;
    let lists = &mut world.state_mut::<Blocked>().0;
    let mut names = lists.get(me).cloned().unwrap_or_default();
    // In the original's order.
    let result = match action {
        Block if names.0.contains(&name) => BLOCKED_ALREADY,
        Block if names.0.len() >= MOST => LIST_FULL,
        Block if name == my_name => WRONG_NAME,
        Block if !is_name(&name) => NO_NAME,
        Unblock if !names.0.contains(&name) => WRONG_NAME,
        Block => {
            names.0.insert(name.clone());
            DONE
        }
        Unblock => {
            names.0.remove(&name);
            DONE
        }
    };
    if result == DONE {
        lists.insert(me, names);
    }
    let answer = WhisperBlockResponse {
        action,
        result,
        name: (result == DONE).then_some(name),
    };
    world.send(session, Packet::WhisperBlockResponse(answer));
    Ok(())
}

/// Whether a list can hold `name`. The original takes up to 127 bytes
/// [F OpenVSRO, e404152d5]. In the store a NUL gets lost, and two names could
/// become one.
fn is_name(name: &str) -> bool {
    (1..128).contains(&name.len()) && !name.contains('\0')
}

/// The names that the character with the id `character` in the store blocks.
fn names(world: &World, character: u32) -> Vec<String> {
    let names = world.state::<Blocked>().0.get(character).into_iter();
    names.flat_map(|names| names.0.iter().cloned()).collect()
}

/// Whether the character `hearer` blocks the character `speaker`, both by their
/// unique ids.
pub(super) fn blocks(world: &World, hearer: u32, speaker: u32) -> bool {
    let (Some(hearer), Some(speaker)) = (world.player(hearer), world.player(speaker)) else {
        return false;
    };
    let names = world.state::<Blocked>().0.get(hearer.character.id);
    names.is_some_and(|names| names.0.contains(&speaker.character.name))
}
