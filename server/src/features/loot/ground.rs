//! What time brings to an item on the ground. First anybody may pick it up, and when its
//! DecayTime is up it goes.

use packets::agent::ingame::DropUnlocked;
use packets::Packet;

use crate::placed::GroundItem;
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, tend);
}

/// Writes into the item log that the character `uid` threw `amount` gold away or
/// picked it up, as the original does from 10,000 on [F OpenVSRO, e404152d5].
pub(super) fn log_gold(world: &mut World, operation: u8, uid: u32, amount: u32) {
    if amount >= 10_000 {
        world.log_gold(operation, (uid, None), amount.into());
    }
}

/// Each step: the items that are kept no longer are anybody's (0x304D), and
/// those whose time is up go (0x3016). The clients that know them are told.
fn tend(world: &mut World) {
    let now = world.steps();
    let kept_until = |item: &GroundItem| Some(item.owner?.until);
    for uid in due(world, |item| kept_until(item).is_some_and(|end| end <= now)) {
        world.ground_item_mut(uid).expect("it lies there").owner = None;
        let observers = world.observers(uid);
        let unlocked = DropUnlocked { unique_id: uid };
        world.broadcast(&observers, Packet::DropUnlocked(unlocked));
    }
    for uid in due(world, |item| item.decays <= now) {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_ground_item(uid);
    }
}

/// The unique ids of the items on the ground for which `is_due` holds.
fn due(world: &World, is_due: impl Fn(&GroundItem) -> bool) -> Vec<u32> {
    let items = world.ground_items().filter(|(_, item)| is_due(item));
    items.map(|(uid, _)| uid).collect()
}
