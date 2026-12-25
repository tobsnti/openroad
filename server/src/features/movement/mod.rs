//! How a character gets about: it goes where its client asks, and to where
//! another feature has it go, running or walking. In between it stands or sits.

pub(crate) mod api;
mod motion;
mod riding;
#[cfg(test)]
mod tests;
mod walking;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    motion::register(r);
    walking::register(r);
}
