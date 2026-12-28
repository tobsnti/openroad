//! Coming to the agent and leaving it: the login and the logout.

pub(crate) mod api;
mod logout;
#[cfg(test)]
mod tests;
mod ticket;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    logout::register(r);
    ticket::register(r);
}
