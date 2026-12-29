//! How a character comes into the world, from the lobby or from another place,
//! and what takes it there: a teleport, a gate, a return scroll or somebody's call.

pub(crate) mod api;
mod copies;
mod gates;
mod loading;
mod recall;
mod scroll;
mod teleport;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    copies::register(r);
    gates::register(r);
    loading::register(r);
    recall::register(r);
    scroll::register(r);
    teleport::register(r);
}
