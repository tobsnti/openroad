//! How a character comes into the world, from the lobby or from another place,
//! and what takes it there: a teleport, a gate, a return scroll or somebody's call.

pub(crate) mod api;
mod copies;
mod entry;
mod exit;
mod gates;
mod holes;
mod loading;
mod party_call;
mod party_worlds;
mod recall;
mod scroll;
mod tables;
mod teleport;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    copies::register(r);
    entry::register(r);
    exit::register(r);
    holes::register(r);
    gates::register(r);
    loading::register(r);
    party_call::register(r);
    party_worlds::register(r);
    recall::register(r);
    scroll::register(r);
    teleport::register(r);
}
