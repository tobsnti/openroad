//! What a grab pet carries. Its owner puts items in and takes them out (0x7034 ops
//! 16, 26 and 27) [F OpenVSRO, e404152d5], and the pet itself brings some from the
//! ground (`features/loot`). The bag is the pet's own, so it goes where the item goes
//! that calls the pet. In the bag of a transport the owner can only move what is there
//! (op 16).

use packets::agent::inventory::{
    InventoryOperationResult, PetBagMoveRequest, PetBagPutRequest, PetBagTakeRequest,
};
use packets::agent::pet::CosKind;

use super::pets::{stored, stored_mut};
use super::{own, transport};
use crate::features::inventory::api::{add, in_slot, landing, operation, rearrange, NOT_POSSIBLE};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Item, BAG_START};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    operation(r, move_inside);
    operation(r, put);
    operation(r, take);
    r.companion_bag(stow);
}

/// How many slots it has [F OpenVSRO, 3fd41c714].
pub(super) const SIZE: u8 = 28;

// Why an item goes neither in nor out (0xB034) [F OpenVSRO, e404152d5].
/// The pet is not the character's own, or has no bag.
const NO_BAG: u16 = 3;
const NO_SUCH_SLOT: u16 = 2;
const NOTHING_THERE: u16 = 0x1811;
const NOT_FOR_A_PET: u16 = 0x18B1;

/// Op 16: moves an item inside the bag, of a pet or of the transport.
fn move_inside(
    world: &mut World,
    uid: u32,
    request: PetBagMoveRequest,
) -> Result<InventoryOperationResult, u16> {
    let PetBagMoveRequest {
        cos_unique_id,
        source,
        target,
        amount,
    } = request;
    let cargo = transport::cargo(world, uid).filter(|cargo| cargo.pet == cos_unique_id);
    let summoner = summoner(world, uid, cos_unique_id);
    let (carried, size) = match (&cargo, summoner) {
        (Some(cargo), _) => (cargo.items, cargo.size),
        (None, Some(summoner)) => (&*stored(world, summoner).bag, SIZE),
        (None, None) => return Err(NOT_POSSIBLE),
    };
    let mut items = carried.to_vec();
    let amount = rearrange(world.refdata(), &mut items, size, (source, target), amount)?;
    match summoner {
        Some(summoner) => stored_mut(world, summoner).bag = items,
        None => *transport::cargo_mut(world, uid).expect("just seen") = items,
    }
    Ok(InventoryOperationResult::PetToPet {
        cos_unique_id,
        source,
        target,
        amount,
    })
}

/// Op 27: an item of its owner's goes into the bag of the pet.
fn put(
    world: &mut World,
    uid: u32,
    request: PetBagPutRequest,
) -> Result<InventoryOperationResult, u16> {
    let PetBagPutRequest {
        cos_unique_id,
        inventory_slot,
        pet_slot,
    } = request;
    let summoner = summoner(world, uid, cos_unique_id).ok_or(NO_BAG)?;
    let carried = &stored(world, summoner).bag;
    let slot = landing(carried, 0..SIZE, pet_slot, NO_SUCH_SLOT)?;
    let player = world.player(uid).expect("who moves an item is a player");
    let item = in_slot(&player.character.bag, inventory_slot).ok_or(NOTHING_THERE)?;
    if !carries(world.refdata(), item.ref_id) {
        return Err(NOT_FOR_A_PET);
    }
    let own = &mut world.player_mut(uid).expect("found above").character.bag;
    own.retain(|held| held.slot != inventory_slot);
    stored_mut(world, summoner).bag.push(Item { slot, ..item });
    world.items_changed(uid, item.ref_id, -i32::from(item.count));
    Ok(InventoryOperationResult::InventoryToPet {
        cos_unique_id,
        inventory_slot,
        pet_slot: slot,
    })
}

/// Op 26: an item of the pet's comes into the bag of its owner.
fn take(
    world: &mut World,
    uid: u32,
    request: PetBagTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let PetBagTakeRequest {
        cos_unique_id,
        pet_slot,
        inventory_slot,
    } = request;
    let summoner = summoner(world, uid, cos_unique_id).ok_or(NO_BAG)?;
    let player = world.player(uid).expect("who moves an item is a player");
    let owner = &player.character;
    let slots = BAG_START..owner.inventory_size;
    let slot = landing(&owner.bag, slots, inventory_slot, NO_SUCH_SLOT)?;
    let item = in_slot(&stored(world, summoner).bag, pet_slot).ok_or(NOTHING_THERE)?;
    let carried = &mut stored_mut(world, summoner).bag;
    carried.retain(|held| held.slot != pet_slot);
    let own = &mut world.player_mut(uid).expect("found above").character.bag;
    own.push(Item { slot, ..item });
    world.items_changed(uid, item.ref_id, item.count.into());
    Ok(InventoryOperationResult::PetToInventory {
        cos_unique_id,
        pet_slot,
        inventory_slot: slot,
    })
}

/// `item` comes from the ground into the bag of the pet `pet`.
fn stow(world: &mut World, pet: u32, item: Item) -> Result<Item, u16> {
    let most = world.refdata().max_stack(item.ref_id);
    let summoner = world.companion(pet).expect("it picked it up").summoner;
    add(&mut stored_mut(world, summoner).bag, 0..SIZE, most, item)
}

/// Whether a pet carries the item `ref_id`, once its owner puts it in: none that calls
/// a pet itself, is a devil's spirit or for a quest, or cannot be traded.
fn carries(refdata: &RefData, ref_id: u32) -> bool {
    let kind = refdata.item(ref_id).and_then(|row| row.type_ids());
    let is_its_owners = matches!(kind, Some((3, 2, 1, _) | (3, 1, 14, _) | (3, 3, 9, _)));
    !is_its_owners && refdata.can_trade(ref_id)
}

/// The item that called the grab pet `pet` of the character `uid`.
fn summoner(world: &World, uid: u32, pet: u32) -> Option<u64> {
    let grabs = own(world, uid, pet).filter(|pet| pet.kind == CosKind::GrabPet);
    grabs.map(|pet| pet.summoner)
}
