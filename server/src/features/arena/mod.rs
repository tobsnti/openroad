//! The Battle Arena: rounds in which characters meet in an arena and fight for points (0x34D2,
//! 0x74D3) [F OpenVSRO, e404152d5].
//!
//! Idea: each of the four kinds of rounds goes by itself ([`rounds`]). Who may ([`entry`])
//! registers for one of its games, then the teams are made up ([`teams`]), and each match
//! ([`game`]) has a copy of an arena until the round is over, what it brings coming at its end
//! ([`reward`]). A match is known by its layer, and who is in it by the id in the store: a
//! teleport gives a character a new unique id.

mod entry;
mod game;
mod reward;
mod rounds;
mod teams;
#[cfg(test)]
mod tests;

pub use rounds::open;

use packets::agent::barena::{ArenaNotice, ArenaUpdate};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    rounds::register(r);
    game::register(r);
    r.handle(entry::request, Phases::GAME);
}

/// The unique id of the character with the `id` in the store, if it is in the game.
fn uid_of(world: &World, id: u32) -> Option<u32> {
    let mut players = world.players();
    let (uid, _) = players.find(|(_, player)| player.character.id == id)?;
    Some(uid)
}

fn tell(world: &mut World, uid: u32, update: ArenaUpdate) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, Packet::ArenaUpdate(update));
    }
}

fn notify(world: &mut World, uid: u32, notice: ArenaNotice) {
    tell(world, uid, ArenaUpdate::Notice { notice });
}
