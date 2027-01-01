//! What a skill or a scroll leaves on a character for a time, or gives it once.
//! What goes to a whole group is not here yet.

pub(crate) mod api;
mod cast;
mod curse;
mod disguise;
mod earned;
mod ground;
mod hidden;
mod music;
mod passive;
mod scroll;
mod tables;
#[cfg(test)]
mod tests;
mod trace;
mod wall;
mod whom;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    cast::register(r);
    hidden::register(r);
    disguise::register(r);
    passive::register(r);
    scroll::register(r);
    earned::register(r);
    wall::register(r);
    trace::register(r);
}
