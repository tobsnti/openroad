//! How a character gets about: it walks where its client asks, and to what lies
//! on the ground to pick it up.

pub(crate) mod api;
mod ground;
#[cfg(test)]
mod tests;
mod walking;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    ground::register(r);
    walking::register(r);
}
