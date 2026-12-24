//! Coming into the game and leaving it: the login and the lobby, the way into
//! the world, and the logout.

pub(crate) mod api;
mod join;
mod lobby;
mod logout;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    join::register(r);
    lobby::register(r);
    logout::register(r);
}
