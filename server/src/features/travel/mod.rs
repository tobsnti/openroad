//! How a character comes into the world, from the lobby or from another place,
//! and what takes it there: a teleport or a return scroll.

pub(crate) mod api;
mod loading;
mod scroll;
mod teleport;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    loading::register(r);
    scroll::register(r);
    teleport::register(r);
}
