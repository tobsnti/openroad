//! Letters: a character writes to another by its name, and that one keeps the
//! letter until it deletes it ([`packets::agent::letter`]).
//!
//! Idea: the letters of all characters are in memory, by the characters' ids in
//! the store. So a letter reaches one that is not in the game, and each request
//! is answered at once.
//!
//! No capture has an answer to any of them. All here is [F OpenVSRO,
//! e404152d5], and what is not has its mark. Whom one letter can go to at once
//! (0x730C) says the module that has the group ([`Registrar::letter_group`]).

mod mailbox;
mod send;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    mailbox::register(r);
    send::register(r);
}
