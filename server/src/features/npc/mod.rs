//! What an NPC and a gate building do for a character: they answer a click, buy
//! and sell, and keep its storage; and a return scroll takes it home.

pub(crate) mod api;
mod gate;
mod price;
mod scroll;
mod selling;
mod shop;
mod storage;
mod talk;
mod teleport;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    scroll::register(r);
    selling::register(r);
    shop::register(r);
    storage::register(r);
    talk::register(r);
    teleport::register(r);
}
