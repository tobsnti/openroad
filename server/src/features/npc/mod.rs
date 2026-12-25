//! What an NPC and a gate building do for a character: they answer a click, buy
//! and sell, repair, keep its storage, and send it to another place.

pub(crate) mod api;
mod gate;
mod price;
mod repair;
mod selling;
mod shop;
mod storage;
mod talk;
mod teleporter;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    repair::register(r);
    selling::register(r);
    shop::register(r);
    storage::register(r);
    talk::register(r);
    teleporter::register(r);
}

/// The character `uid`, which is in the game.
fn character(world: &World, uid: u32) -> &Character {
    let player = world.player(uid);
    &player
        .expect("a character in the game has a player")
        .character
}
