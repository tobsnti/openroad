//! What a killed monster leaves behind: what falls ([`roll`]) and for whom
//! ([`drop`]), how long it lies ([`ground`]) and how a character picks it up
//! ([`pickup`]).
//!
//! No other feature calls this one. It is told of a kill
//! ([`Registrar::on_kill`]), and asks the fight, which owns the request
//! (0x7074), who is to pick something up.

mod drop;
mod ground;
mod pickup;
mod roll;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    drop::register(r);
    ground::register(r);
    pickup::register(r);
}
