//! Coming into the game and leaving it. Only the logout is here yet.

mod logout;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    logout::register(r);
}
