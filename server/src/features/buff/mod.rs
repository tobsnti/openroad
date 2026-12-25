//! What a skill leaves on a character for a time, or gives it once. What goes to a
//! whole group is not here yet.

pub(crate) mod api;
mod cast;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    cast::register(r);
}
