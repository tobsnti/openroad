//! What a character makes of its EXP and its skill points: levels and stat
//! points, masteries and skills.

pub(crate) mod api;
mod level;
mod skills;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    level::register(r);
    skills::register(r);
}
