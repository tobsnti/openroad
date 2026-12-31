//! The games in which two teams meet in a copy of a world of their own: the Battle Arena
//! ([`battle`]) and Capture the Flag ([`flag_war`]). How they fight there is the same in all of
//! them ([`self::matches`]), and so is most of what they may not do there ([`bars`])
//! [F OpenVSRO, e404152d5].

pub(crate) mod api;
mod bars;
mod battle;
mod flag_war;
mod matches;

use crate::registrar::Registrar;

pub(crate) fn register(r: &mut Registrar) {
    bars::register(r);
    battle::register(r);
    flag_war::register(r);
    matches::register(r);
}
