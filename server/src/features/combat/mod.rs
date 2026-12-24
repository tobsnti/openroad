//! What a fight and its wounds do to a character. The death and the recovery
//! are here; the attacks still are in [`crate::combat`].

pub(crate) mod api;
mod death;
mod recovery;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    death::register(r);
    recovery::register(r);
}
