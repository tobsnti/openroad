//! What a skill leaves on a character for a time. Only the imbues are here
//! yet.

pub(crate) mod api;
mod imbue;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    imbue::register(r);
}
