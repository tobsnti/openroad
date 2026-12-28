//! What a character gains by a kill, and what it makes of its EXP and its skill
//! points: levels and stat points, masteries and skills, and what it takes back of these. Who is
//! new to it all has the mark of a beginner.

pub(crate) mod api;
mod beginner;
mod kill;
mod level;
mod skills;
mod tables;
#[cfg(test)]
mod tests;
mod withdraw;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    beginner::register(r);
    kill::register(r);
    level::register(r);
    skills::register(r);
    withdraw::register(r);
}
