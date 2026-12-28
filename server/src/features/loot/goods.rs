//! The goods that go from town to town, when they come from the ground: into the bag of
//! the transport of who picks them up.

use packets::agent::inventory::InventoryOperationResult;
use packets::agent::job::Job;

use super::pickup::PICKED_UP;
use crate::features::inventory::api as inventory;
use crate::features::travel::api::scroll_works;
use crate::held::held_item;
use crate::outfit::worn_suit;
use crate::store::Item;
use crate::world::World;

// Why goods stay on the ground [F OpenVSRO, e404152d5].
const TOO_FAR: u16 = 4;
const NO_TRANSPORT: u16 = 0x1861;
/// A trader takes only what it bought itself, and a hunter nothing.
const NOT_ITS_OWN: u16 = 0x1863;
const WITHOUT_A_SUIT: u16 = 0x1864;
/// Who has read the scroll to the thieves' den takes nothing more on the way.
const ON_ITS_WAY: u16 = 0x186E;
/// A thief takes only what others bought.
const NOT_STOLEN: u16 = 0x186F;

/// The character `uid` loads `found` on its transport. What its client is told is the
/// goods as they lie there now.
pub(super) fn load(
    world: &mut World,
    uid: u32,
    mut found: Item,
) -> Result<InventoryOperationResult, u16> {
    let character = &world.player(uid).expect("a picker is a player").character;
    let own = found.bought_by == character.id;
    match worn_suit(world.refdata(), character) {
        Some(Job::Trader) if own => {}
        Some(Job::Thief) if !own => {}
        Some(Job::Thief) => return Err(NOT_STOLEN),
        Some(Job::Trader | Job::Hunter) => return Err(NOT_ITS_OWN),
        None => return Err(WITHOUT_A_SUIT),
    }
    let cargo = world.cargo(uid).ok_or(NO_TRANSPORT)?;
    if !cargo.in_reach {
        return Err(TOO_FAR);
    }
    if scroll_works(world, uid) {
        return Err(ON_ITS_WAY);
    }
    let (transport, slots) = (cargo.pet, 0..cargo.size);
    let most = world.refdata().max_stack(found.ref_id);
    world.number(&mut found);
    let bag = world.cargo_mut(uid).expect("just seen");
    let held = inventory::add(bag, slots, most, found)?;
    world.log_item(PICKED_UP, (uid, None), &mut found);
    let record = held_item(&held, world);
    let items = world.refdata().items();
    let told =
        record.and_then(|item| InventoryOperationResult::pet_pickup(transport, &item, items));
    Ok(told.expect("every item of the itemdata has a record"))
}
