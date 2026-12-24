//! What lies on the ground: what a killed monster leaves behind, which is what
//! falls ([`roll`]) and for whom ([`drop`]), and what a character throws away
//! ([`throw`]); how it gets there and how long it lies ([`ground`]), how a
//! character picks it up ([`pickup`]) and who gets it then ([`share`]).
//!
//! No other feature calls this one. It is told of a kill
//! ([`Registrar::on_kill`]), and asks the fight, which owns the request
//! (0x7074), who is to pick something up.

mod drop;
mod ground;
mod pickup;
mod roll;
mod share;
#[cfg(test)]
mod tests;
mod throw;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    drop::register(r);
    ground::register(r);
    pickup::register(r);
    share::register(r);
    throw::register(r);
}
