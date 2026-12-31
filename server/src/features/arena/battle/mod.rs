//! The Battle Arena: rounds in which characters meet in an arena and fight for points (0x34D2,
//! 0x74D3) [F OpenVSRO, e404152d5].
//!
//! Idea: each of the four kinds of rounds goes by itself ([`rounds`]). Who may ([`entry`])
//! registers for one of its games, then the teams are made up ([`teams`]), and each match
//! ([`game`]) has a copy of an arena until the round is over, what it brings coming at its end
//! ([`reward`]).

mod entry;
mod game;
mod reward;
mod rounds;
mod teams;
#[cfg(test)]
mod tests;

use packets::agent::barena::{ArenaNotice, ArenaUpdate};
use packets::Packet;

pub(super) use self::entry::may_come;
pub use self::rounds::{hurry, open};
pub(super) use self::teams::{draw, highest, Teams};
use crate::registrar::{Phases, Registrar};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    rounds::register(r);
    game::register(r);
    r.handle(entry::request, Phases::GAME);
    r.greeting(entry::greeting);
}

/// The unique id of the character with the `id` in the store, if it is in the game.
fn uid_of(world: &World, id: u32) -> Option<u32> {
    Some(world.player_of(id)?.0)
}

fn tell(world: &mut World, uid: u32, update: ArenaUpdate) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, Packet::ArenaUpdate(update));
    }
}

fn notify(world: &mut World, uid: u32, notice: ArenaNotice) {
    tell(world, uid, ArenaUpdate::Notice { notice });
}
