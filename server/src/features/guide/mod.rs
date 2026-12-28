//! The hints for new players. What each of them explains and when it comes is up to the client
//! and its tables [V PK2, `gameguidedata.txt`, `eventguidedata.txt`]. The server keeps which of
//! them a character has seen, and sends that with the character's record (0x3013), so that no
//! hint comes a second time [F OpenVSRO, e404152d5].
//!
//! Idea: the client shows a hint once it is told that the server keeps it, and asks again and
//! again until then.

mod tables;
#[cfg(test)]
mod tests;

use packets::agent::guide::{GameGuideFlagRequest, GameGuideFlagResponse};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_seen_hints.sql")];
    r.persist::<Hints>("guide", steps);
    r.handle(see, Phases::GAME);
    r.record(
        |record| record.extras.as_mut().map(|extras| &mut extras.guide_flag),
        |world, character| seen(world, character.id),
    );
    r.on_erase(|world, character| {
        world.state_mut::<Hints>().0.remove(character.id);
    });
}

/// A bit for each hint, the lowest for the topic 50001 of the help book
/// [V PK2, `gameguidedata.txt`].
const ALL: u64 = (1 << 28) - 1;

/// By the characters' ids in the store.
struct Hints(Kept<Seen>);

/// The bits of the hints that one character has seen.
#[derive(Clone)]
struct Seen(u64);

/// 0x70EA. The original keeps a bit that stands for no hint, too.
fn see(world: &mut World, session: SessionId, request: GameGuideFlagRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let id = world.player(uid).ok_or(Reason::NotHandled)?.character.id;
    let flags = request.flags & ALL;
    let seen = Seen(seen(world, id) | flags);
    world.state_mut::<Hints>().0.insert(id, seen);
    let answer = GameGuideFlagResponse::Seen { flags };
    world.send(session, Packet::GameGuideFlagResponse(answer));
    Ok(())
}

/// What the character with the id `character` in the store has seen.
fn seen(world: &World, character: u32) -> u64 {
    let seen = world.state::<Hints>().0.get(character);
    seen.map_or(0, |seen| seen.0)
}
