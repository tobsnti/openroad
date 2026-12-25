//! What a skill leaves on a character for a time. Only what a character casts
//! on itself, or has of a scroll, is here yet.

pub(crate) mod api;
mod cast;
mod scroll;
mod tables;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    cast::register(r);
    scroll::register(r);
}
