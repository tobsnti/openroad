//! What an NPC and a gate building do for a character: they answer a click, buy
//! and sell, trade in the goods of the towns, repair, keep its storage, and send
//! it to another place.

mod gate;
mod market;
mod price;
mod repair;
mod room;
mod selling;
mod shop;
mod special;
mod storage;
mod tables;
mod talk;
mod teleporter;
#[cfg(test)]
mod tests;
mod trade;

use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    market::register(r);
    repair::register(r);
    room::register(r);
    selling::register(r);
    shop::register(r);
    special::register(r);
    storage::register(r);
    talk::register(r);
    teleporter::register(r);
    trade::register(r);
}

/// The character `uid`, which is in the game.
fn character(world: &World, uid: u32) -> &Character {
    let player = world.player(uid);
    &player
        .expect("a character in the game has a player")
        .character
}
