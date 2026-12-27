//! A grab pet is sent for something that lies on the ground (0x70C5 action 8). It goes
//! there and picks it up as the loot has it (`features/loot`).

use packets::agent::pet::CosKind;

use super::own;
use crate::companion::Task;
use crate::world::World;

/// Why a pet does not go for an item (0xB0C5): it is on its way after its owner, or for
/// another item [F OpenVSRO, e404152d5].
pub(super) const BUSY: u16 = 0x189C;

/// The character `uid` sends its pet `pet` for `item`. One that waits after it picked
/// something up goes at once.
pub(super) fn send(world: &mut World, uid: u32, pet: u32, item: u32) {
    let grabs = own(world, uid, pet).filter(|pet| pet.kind == CosKind::GrabPet);
    let Some(companion) = grabs else {
        return;
    };
    let is_free = match companion.task {
        Task::Follows => companion.walk.is_none(),
        Task::Fetches(_) => false,
        Task::Waits(_) => true,
    };
    if is_free {
        world.companion_mut(pet).expect("just seen").task = Task::Fetches(item);
    } else {
        world.tell_fetched(pet, item, Err(BUSY));
    }
}
