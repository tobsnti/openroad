//! What lies on the ground: what a killed monster leaves behind, which is what
//! falls ([`roll`]) and for whom ([`drop`]), what a character throws away
//! ([`throw`]) and what its death costs it ([`loss`]); how it gets there and how
//! long it lies ([`ground`]), how a character picks it up ([`pickup`]) or its pet
//! ([`fetch`]), and who gets it then ([`share`]), or its transport ([`goods`]).
//!
//! No other feature calls this one. It is told of a kill and of a death
//! ([`Registrar::on_kill`], [`Registrar::on_death`]), and asks the fight, which
//! owns the request (0x7074), who is to pick something up.

mod drop;
mod fetch;
mod goods;
mod ground;
mod loss;
mod pickup;
mod roll;
mod share;
#[cfg(test)]
mod tests;
mod throw;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    drop::register(r);
    fetch::register(r);
    ground::register(r);
    loss::register(r);
    pickup::register(r);
    share::register(r);
    throw::register(r);
}
