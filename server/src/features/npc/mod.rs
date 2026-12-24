//! What an NPC and a gate building do for a character: they answer a click, and
//! a return scroll takes it home.

pub(crate) mod api;
mod gate;
mod scroll;
mod talk;
mod teleport;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    scroll::register(r);
    talk::register(r);
    teleport::register(r);
}
