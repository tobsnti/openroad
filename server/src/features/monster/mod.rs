//! What monsters do of themselves: their calm steps, their bodies and their
//! return. What a monster is and how a client is shown it is the core's
//! ([`crate::monster`]).
//!
//! This is a feature and not the core's: a monster that fights deals damage
//! and kills, and that is `features/combat`, which the core may not name (ADR
//! 0016).

pub(crate) mod api;
mod life;
mod wander;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    life::register(r);
    wander::register(r);
}
