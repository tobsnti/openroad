//! Friends: a character asks another by its name, and after a yes each stands in
//! the other's list (0x3305) and hears when the other comes into the game or
//! leaves it (0x3B07).
//!
//! Idea: [`list`] knows who is whose friend and who is in the game, [`ask`]
//! which questions are open. Both go by the characters' ids in the store: a
//! friend need not be in the game, and a teleport gives a character another
//! unique id.
//!
//! A capture has only the empty list [V capture, peer vSRO]. All else is
//! [F OpenVSRO, e404152d5].

mod ask;
mod list;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    list::register(r);
    ask::register(r);
}

/// The codes of a request that names nobody, and of one whose character it
/// cannot be: itself to ask, or no friend to part with.
const NOBODY: u16 = 2;
const WRONG_ONE: u16 = 3;
