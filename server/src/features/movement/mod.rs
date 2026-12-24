//! How a character gets about: it walks where its client asks, and to where
//! another feature has it go.

pub(crate) mod api;
#[cfg(test)]
mod tests;
mod walking;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    walking::register(r);
}
