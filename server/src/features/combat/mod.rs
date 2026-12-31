//! What characters and monsters do to each other and what a fight does to a
//! character: attacks, blows and their damage, the states they bring, what wears
//! down, the recovery and the death. The attacks also serve the other requests of 0x7074.

mod ailment;
pub(crate) mod api;
mod attack;
mod batter;
mod blow;
mod credit;
mod curse;
mod damage;
mod death;
mod falcon;
mod knockdown;
mod leap;
mod penalty;
mod recovery;
mod scene;
mod stance;
mod stone;
mod target;
#[cfg(test)]
mod tests;
mod trap;
mod wall;
mod wear;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    attack::register(r);
    curse::register(r);
    ailment::register(r);
    blow::register(r);
    death::register(r);
    falcon::register(r);
    knockdown::register(r);
    penalty::register(r);
    recovery::register(r);
    stance::register(r);
    stone::register(r);
    trap::register(r);
}
