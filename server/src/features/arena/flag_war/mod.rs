//! Capture the Flag: every two hours two teams fight for the flag in the middle of a cave
//! (0x34B1, 0x74B2) [F OpenVSRO, e404152d5].
//!
//! Idea: characters register for it one by one ([`rounds`]), and each match ([`game`]) has a
//! copy of the cave until the round is over. Who meets whom and who may come at all is as in
//! the Battle Arena, and how they fight as in any match ([`crate::features::arena::matches`]).

mod game;
mod rounds;
#[cfg(test)]
mod tests;

use packets::agent::flagwar::{FlagWarNotice, FlagWarUpdate};
use packets::Packet;

pub use self::rounds::{hurry, open};
use crate::registrar::{Phases, Registrar};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    rounds::register(r);
    game::register(r);
    r.handle(rounds::request, Phases::GAME);
    r.flag_war(rounds::offer);
}

fn notify(world: &mut World, uid: u32, notice: FlagWarNotice) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, packet(notice));
    }
}

fn packet(notice: FlagWarNotice) -> Packet {
    Packet::FlagWarUpdate(FlagWarUpdate::Notice { notice })
}
