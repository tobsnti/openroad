//! The item mall, and the silk that pays for what it sells.
//!
//! Idea: silk is a number that an account has. No money buys it here and no
//! website sells it: whoever runs the server grants it ([`api::grant`]).

pub(crate) mod api;
mod buy;
mod history;
mod silk;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    buy::register(r);
    history::register(r);
    silk::register(r);
}
