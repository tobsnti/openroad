//! A grab pet picks up what its owner sends it for ([`Task::Fetches`])
//! [F OpenVSRO, e404152d5].
//!
//! It takes what lies there into its own bag. Gold goes to its owner, and so does what
//! that one needs for a quest, or can neither trade nor throw away. Where characters
//! share what they pick up, another one may get what the pet would carry.

use packets::agent::inventory::InventoryOperationResult;
use packets::agent::pet::CosKind;
use packets::region::is_dungeon;

use super::pickup::{
    answer, gain, is_for_one, is_kept_from, leads_to, pickable, stow, take_away, KEPT_FOR_ANOTHER,
    PICK_REACH, PICK_STOP,
};
use super::share::{receiver, tell_others};
use crate::companion::Task;
use crate::held::held_item;
use crate::placed::{Dropped, GroundItem};
use crate::registrar::Registrar;
use crate::store::{Item, Position};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::{distance, in_world, short_of};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, step);
}

/// For how many steps a pet stays where it picked something up, to be sent for more.
const WAIT: u64 = 3 * STEPS_PER_SECOND;

/// The item log's number for gold or an item that a pet picked up.
const PICKED_UP_BY_PET: u8 = 114;

// Why a pet does not pick an item up (0xB0C5), next to why its owner would not.
/// There is no straight way to it.
const NO_WAY: u16 = 0x1899;
/// It is of the goods that a transport carries.
const NOT_FOR_A_PET: u16 = 0x18B1;
const PET_HAS_NO_ROOM: u16 = 0x18B4;
const OWNER_HAS_NO_ROOM: u16 = 0x18B5;
/// The one of those that share it whose turn it is has no room for it.
const RECEIVER_HAS_NO_ROOM: u16 = 0x189C;

/// Each step: a pet that is sent for an item runs there and picks it up.
fn step(world: &mut World) {
    let sent = world.companions().filter_map(|(uid, pet)| match pet.task {
        Task::Fetches(item) => Some((uid, pet.owner, item)),
        _ => None,
    });
    let sent: Vec<(u32, u32, u32)> = sent.collect();
    for (pet, owner, item) in sent {
        let rests = match fetch(world, pet, owner, item) {
            Ok(true) => WAIT,
            Ok(false) => continue,
            Err(code) => {
                world.tell_fetched(pet, item, Err(code));
                0
            }
        };
        let until = world.steps() + rests;
        let companion = world.companion_mut(pet).expect("it was sent");
        (companion.task, companion.rests_until) = (Task::Follows, until);
    }
}

/// The pet `pet` runs to `item`, or picks it up if it is in reach. Returns whether it
/// has it.
fn fetch(world: &mut World, pet: u32, owner: u32, item: u32) -> Result<bool, u16> {
    let find = pickable(world, owner, item)?;
    let ref_id = find.what.ref_id();
    let is_good = world.refdata().is_trade_good(ref_id);
    let shared = !is_good && !is_for_one(world, ref_id);
    if is_kept_from(world, owner, find.owner, shared) {
        return Err(KEPT_FOR_ANOTHER);
    }
    if is_good {
        return Err(NOT_FOR_A_PET);
    }
    let at = world.companion(pet).expect("it was sent").position;
    if distance(at, find.position) > PICK_REACH {
        run_to(world, pet, find.position)?;
        return Ok(false);
    }
    take(world, (pet, at), owner, item, find)?;
    Ok(true)
}

/// The pet `pet` sets out for an item at `there`, unless it is on its way there.
fn run_to(world: &mut World, pet: u32, there: Position) -> Result<(), u16> {
    let companion = world.companion(pet).expect("it was sent");
    if companion.walk.is_some_and(|walk| leads_to(walk, there)) {
        return Ok(());
    }
    let at = companion.position;
    let is_free = world.refdata().ground.way(at, in_world(there)).is_ok();
    if is_dungeon(there.region) || !is_free {
        return Err(NO_WAY);
    }
    let goal = short_of(in_world(at), in_world(there), PICK_STOP);
    world.send_companion(pet, goal, companion.data.run_speed);
    Ok(())
}

/// The pet whose unique id and place these are picks up `find`, which is `item`, for
/// `owner`. The client of who gets it is told so (0xB034), and that of its owner in any
/// case that the pet is done (0xB0C5).
fn take(
    world: &mut World,
    by: (u32, Position),
    owner: u32,
    item: u32,
    find: GroundItem,
) -> Result<(), u16> {
    let (pet, at) = by;
    let (receiver, got) = match find.what {
        Dropped::Gold { amount, .. } => {
            let got = gain(world, owner, amount, PICKED_UP_BY_PET);
            (owner, got.map(|got| got.by_pet(pet)))
        }
        Dropped::Item(found) => {
            let (receiver, got) = put(world, by, owner, item, found)?;
            (receiver, Some(got))
        }
    };
    take_away(world, item, find.position, (pet, at));
    let owner_knows = receiver == owner && got.is_some();
    if let Some(got) = got {
        answer(world, receiver, Ok(got));
    }
    if !owner_knows {
        world.tell_fetched(pet, item, Ok(()));
    }
    if let Dropped::Item(found) = find.what {
        tell_others(world, receiver, &found);
    }
    Ok(())
}

/// `found`, which is `item`, goes into the bag of the pet, or of its owner, or of the one
/// of those that share it whose turn it is, or of that one's pet. Returns who gets it and
/// what its client is told.
fn put(
    world: &mut World,
    (pet, at): (u32, Position),
    owner: u32,
    item: u32,
    found: Item,
) -> Result<(u32, InventoryOperationResult), u16> {
    if !is_for_a_pet(world, found.ref_id) {
        let got = stow(world, owner, found, PICKED_UP_BY_PET);
        let got = got.map_err(|_| OWNER_HAS_NO_ROOM)?;
        return Ok((owner, got.by_pet(pet)));
    }
    let receiver = receiver(world, owner, at);
    if receiver == owner {
        return Ok((owner, load(world, pet, owner, found)?));
    }
    if let Ok(got) = stow(world, receiver, found, PICKED_UP_BY_PET) {
        return Ok((receiver, got.by_pet(pet)));
    }
    let other = world
        .companions_of(receiver)
        .find(|(_, pet)| pet.kind == CosKind::GrabPet)
        .map(|(other, _)| other)
        .ok_or(RECEIVER_HAS_NO_ROOM)?;
    let got = load(world, other, receiver, found).map_err(|code| {
        world.tell_fetched(other, item, Err(code));
        RECEIVER_HAS_NO_ROOM
    })?;
    Ok((receiver, got))
}

/// Whether a pet carries the item `ref_id` when it picks it up.
fn is_for_a_pet(world: &World, ref_id: u32) -> bool {
    let row = world.refdata().item(ref_id);
    let passes_on = row.is_some_and(|row| row.can_trade() && row.can_drop());
    passes_on && !is_for_one(world, ref_id)
}

/// `found` goes into the bag of the pet `pet` of the character `owner`. What its client
/// is told is the item as it lies there now.
fn load(
    world: &mut World,
    pet: u32,
    owner: u32,
    mut found: Item,
) -> Result<InventoryOperationResult, u16> {
    world.number(&mut found);
    let held = world.stow_in_companion(pet, found);
    let held = held.map_err(|_| PET_HAS_NO_ROOM)?;
    world.log_item(PICKED_UP_BY_PET, (owner, None), &mut found);
    let record = held_item(&held, world);
    let items = world.refdata().items();
    let told = record.and_then(|item| InventoryOperationResult::pet_pickup(pet, &item, items));
    Ok(told.expect("every item of the itemdata has a record"))
}
