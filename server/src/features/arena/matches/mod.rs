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
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    fight::register(r);
    flags::register(r);
}

/// The numbers of the match that the character `uid` fights in now and of its team, and whether
/// it carries a flag, for who runs the server.
pub fn team_in_match(world: &World, uid: u32) -> Option<[u32; 3]> {
    let (layer, side) = side(world, uid).filter(|(layer, _)| runs(world, *layer))?;
    let carries = !carried(world, uid).is_empty();
    Some([layer.told(), side as u32, carries.into()])
}
