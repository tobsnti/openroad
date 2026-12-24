//! Coming into the game and leaving it: the login, the way from the lobby into
//! the world, and the logout.

pub(crate) mod api;
mod join;
mod logout;
#[cfg(test)]
mod tests;
mod ticket;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    join::register(r);
    logout::register(r);
    ticket::register(r);
}
