//! What stands in place of a stall's booth: an item of the item mall that its owner uses once,
//! and the stall stands in its model from then on [F OpenVSRO, e404152d5:
//! `CGItemExpendable::UseSummonOrScroll`, `PC_STATIC_AVATAR`].
//!
//! Idea: a stall owns nothing and goes with its owner's last word, so the decoration is the
//! character's: a table of its own with one item a character. The stall asks for it when it
//! opens and when somebody comes near ([`of`]). Nothing changes it while a stall stands, for
//! who has a stall uses no item (`server/data/msgfilter.tsv`).
//!
//! The original has a second, timed decoration, which an item state of the same kind lends the
//! stall until it closes. This server has no item states, and no item of the user's itemdata
//! has a time, so there is only this one.

use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_decorations.sql")];
    r.persist::<Decorations>("stall_decorations", steps);
    r.item_use((3, 3, 3, 4), may_use, used);
    r.on_erase(|world, character| {
        world.state_mut::<Decorations>().0.remove(character.id);
    });
}

/// By the ids of the characters in the store.
pub(super) struct Decorations(pub Kept<Decoration>);

/// The item whose model the stall of a character stands in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Decoration(pub u32);

/// The item whose model the stall of the character `uid` stands in; 0 is the model of its race.
pub(super) fn of(world: &World, uid: u32) -> u32 {
    let character = world.player(uid).map(|player| player.character.id);
    let decoration = character.and_then(|id| world.state::<Decorations>().0.get(id));
    decoration.map_or(0, |decoration| decoration.0)
}

/// Any of them can be used: the original asks nothing but that the character lives, which the
/// use of items does for all of them.
fn may_use(_: &World, _: u32, _: u32) -> Result<(), u16> {
    Ok(())
}

/// The one that is used takes the place of the one before.
fn used(world: &mut World, uid: u32, ref_id: u32) {
    let player = world.player(uid).expect("who uses an item is a player");
    let character = player.character.id;
    let decorations = &mut world.state_mut::<Decorations>().0;
    decorations.insert(character, Decoration(ref_id));
}
