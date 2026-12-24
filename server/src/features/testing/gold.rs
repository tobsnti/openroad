//! Gold and items on the ground, for the tests of the modules.

use packets::agent::ingame::{ActionCommand, ActionTarget, ObjectActionRequest};

use super::{character, row};
use crate::placed::{Dropped, GroundItem};
use crate::refdata::RefData;
use crate::sight;
use crate::world::World;

/// The steps a pile lies (180000 ms).
pub(crate) const LIES: u64 = 5400;

/// The piles as the user's data holds them (`itemdata_5000.txt:1` to `:3`):
/// ITEM_ETC_GOLD_01 to _03 (3/3/5), from 1, 1000 and 10000 gold on.
pub(crate) fn add_piles(refdata: &mut RefData) {
    for (id, code, least) in [
        ("1", "ITEM_ETC_GOLD_01", "1"),
        ("2", "ITEM_ETC_GOLD_02", "1000"),
        ("3", "ITEM_ETC_GOLD_03", "10000"),
    ] {
        let kind = [(9, "3"), (10, "3"), (11, "5"), (13, "180000"), (21, "1")];
        let pile = [&[(1, id), (2, code), (118, least)][..], &kind].concat();
        refdata.add_items(&row(160, &pile)).unwrap();
    }
}

/// `amount` gold, kept for nobody, falls to the ground at (`x`, `z`) of the
/// characters' region; the unique id of the pile.
pub(crate) fn drop_pile(world: &mut World, amount: u32, x: f32, z: f32) -> u32 {
    fall(world, Dropped::Gold { ref_id: 1, amount }, x, z)
}

/// [`drop_pile`] with something else.
pub(crate) fn fall(world: &mut World, what: Dropped, x: f32, z: f32) -> u32 {
    let item = world.place_ground_item(GroundItem {
        what,
        position: character("", x, z).position,
        owner: None,
        dropper: 0,
        decays: world.steps() + LIES,
    });
    sight::item_dropped(world, item);
    item
}

pub(crate) fn pickup(item: u32) -> ObjectActionRequest {
    let target = ActionTarget::Entity { unique_id: item };
    ObjectActionRequest::Execute(ActionCommand::Pickup(target))
}
