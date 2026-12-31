//! A match: two teams that fight each other for a while in a copy of a world of their own
//! [F OpenVSRO, e404152d5]. The Battle Arena has matches, and so has Capture the Flag.
//!
//! Idea: here is what they have in common: how they fight ([`fight`]), and the flags that some
//! fight for ([`flags`]). When there is a match and what it brings is up to each game. A match is
//! known by its layer, and who is in it by the id in the store: a teleport gives a character a new
//! unique id.

mod fight;
mod flags;

pub(super) use self::fight::{
    close, gather, inside, leave, members, near, open, runs, side, tell, Rules,
};
pub(super) use self::flags::{carried, placed, raise, reaches, Kit, News};
use crate::registrar::Registrar;

pub(super) fn register(r: &mut Registrar) {
    fight::register(r);
    flags::register(r);
}
