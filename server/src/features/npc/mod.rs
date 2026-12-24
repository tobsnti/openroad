//! What an NPC and a gate building do for a character: they answer a click, buy
//! and sell, repair, and keep its storage; and a return scroll takes it home.

pub(crate) mod api;
mod gate;
mod price;
mod repair;
mod scroll;
mod selling;
mod shop;
mod storage;
mod talk;
mod teleport;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    repair::register(r);
    scroll::register(r);
    selling::register(r);
    shop::register(r);
    storage::register(r);
    talk::register(r);
    teleport::register(r);
}

/// The character `uid`, which is in the game.
fn character(world: &World, uid: u32) -> &Character {
    let player = world.player(uid);
    &player
        .expect("a character in the game has a player")
        .character
}
