//! What a character gains by a kill, and what it makes of its EXP and its skill
//! points: levels and stat points, masteries and skills.

pub(crate) mod api;
mod kill;
mod level;
mod skills;
#[cfg(test)]
mod tests;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    kill::register(r);
    level::register(r);
    skills::register(r);
}
