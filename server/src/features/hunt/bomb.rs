//! The bombs that So-Ok gives at Halloween: an egg, red or black paint, dust or a cobweb, all
//! over the screen of whoever is hit.
//!
//! The user's data has the pictures, the sound and the rule: "you need to select an opponent to
//! use this. This only can be used in towns." [V PK2]. The original's client does not say in its
//! request whom it has selected, and shows nothing for a bomb [F OpenVSRO, e404152d5]. So the last
//! one it selected is meant, and our client shows the picture [S].

use std::ops::RangeInclusive;

use crate::registrar::Registrar;
use crate::world::World;

/// `ITEM_ETC_HALLOWEEN_BOMB_EGG` to `ITEM_ETC_HALLOWEEN_BOMB_SPIDERWEB`
const BOMBS: RangeInclusive<u32> = 26657..=26661;

/// The client's refusals "invalid target" and "cannot be used" [V original handler].
pub(super) const NOBODY: u16 = 3;
pub(super) const NOT_IN_TOWN: u16 = 0x183E;

pub(super) fn register(r: &mut Registrar) {
    for bomb in BOMBS {
        r.thrown(bomb, hits);
    }
}

/// Whom the character `uid` hits: the other one that its client has selected. Both are in a town.
fn hits(world: &World, uid: u32) -> Result<u32, u16> {
    let session = world.session_of(uid).ok_or(NOBODY)?;
    let hit = world.selected(session).filter(|hit| *hit != uid);
    let hit = hit.filter(|hit| world.knows(session, *hit) && world.player(*hit).is_some());
    let hit = hit.ok_or(NOBODY)?;
    let in_town = |uid| {
        let player = world.player(uid);
        player.is_some_and(|p| !world.refdata().is_battlefield(p.character.position.region))
    };
    if in_town(uid) && in_town(hit) {
        Ok(hit)
    } else {
        Err(NOT_IN_TOWN)
    }
}
