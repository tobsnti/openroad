//! What characters do to a monster and what a fight does to them: attacks and
//! their damage, the recovery and the death. The attacks also serve the other
//! requests of 0x7074.

pub(crate) mod api;
mod attack;
mod damage;
mod death;
mod recovery;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    attack::register(r);
    death::register(r);
    recovery::register(r);
}
