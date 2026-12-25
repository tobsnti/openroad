//! What time brings to an item on the ground: it goes when its DecayTime is up.

use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, tend);
}

/// Each step: the items whose time is up go, and the clients that know them
/// are told (0x3016).
fn tend(world: &mut World) {
    let now = world.steps();
    let due: Vec<u32> = world
        .ground_items()
        .filter(|(_, item)| item.decays <= now)
        .map(|(uid, _)| uid)
        .collect();
    for uid in due {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_ground_item(uid);
    }
}
