//! How a character comes into the world, from the lobby or from a teleport.

pub(crate) mod api;
mod loading;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    loading::register(r);
}
