//! The time of a devil's spirit ([`crate::spirit`]): its owner awakens it with a click (0x704C),
//! and an item in the bag makes the time longer, also when it is over. The client counts it down
//! by itself, from the item's record and from 0x3078. No capture has any of this; all of it is
//! the original's [F OpenVSRO, e404152d5].

#[cfg(test)]
mod tests;

use packets::agent::character_data::{InventoryItem, ItemTypeData};
use packets::agent::spirit::DevilSpiritUpdate;
use packets::Packet;

use crate::boosts::Boosts;
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::spirit;
use crate::store::{Item, BAG_START};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::values;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Looked>();
    r.item_look(look);
    r.boosts(boosts);
    r.item_stays((3, 1, 14, 1), may_awaken, awaken);
    r.item_on((3, 3, 13, 16), may_extend, extend);
    r.timer(Stage::Timers, tell_who_is_over);
}

/// The spirit is awake, or its time is over. The client shows no text.
const AWAKENED: u16 = 2;

// Why the time does not get longer.
const NOT_IN_BAG: u16 = 0x1882;
const NO_SPIRIT: u16 = 3;
const NEVER_AWAKENED: u16 = 0x18F8;

/// Which bit of a spirit's record tells that it was awakened.
const WAS_AWAKENED: u32 = 1 << 31;

/// Until when it was looked whose time is over, in seconds since 1970.
#[derive(Default)]
struct Looked(u64);

/// The record of a spirit has the seconds that are left where that of other equipment has the
/// durability.
fn look(_: &World, item: &Item, record: &mut InventoryItem) {
    let ItemTypeData::Equipment(equipment) = &mut record.data else {
        return;
    };
    if item.awake_until > 0 {
        let left = spirit::time_left(item).min(WAS_AWAKENED - 1);
        equipment.durability = WAS_AWAKENED | left;
    }
}

fn boosts(world: &World, uid: u32) -> Boosts {
    let Some(player) = world.player(uid) else {
        return Boosts::default();
    };
    spirit::boosts(&player.character, world.refdata())
}

fn may_awaken(_: &World, _: u32, item: Item) -> Result<(), u16> {
    if item.awake_until > 0 {
        return Err(AWAKENED);
    }
    Ok(())
}

fn awaken(world: &mut World, uid: u32, item: Item) {
    let ends = unix_now() + seconds(world, item.ref_id);
    lying_in(world, uid, item.slot).awake_until = ends;
}

/// For how many seconds the item `ref_id` keeps a spirit awake: itself, or another one that it
/// is used on.
fn seconds(world: &World, ref_id: u32) -> u64 {
    let seconds = world.refdata().item(ref_id).and_then(|row| row.param(1));
    seconds.map_or(0, |seconds| u64::try_from(seconds).unwrap_or(0))
}

fn may_extend(world: &World, uid: u32, _: u32, slot: u32) -> Result<(), u16> {
    let player = world.player(uid).expect("who uses an item is a player");
    let c = &player.character;
    let slots = u32::from(BAG_START)..u32::from(c.inventory_size);
    if !slots.contains(&slot) {
        return Err(NOT_IN_BAG);
    }
    let mut bag = c.bag.iter();
    let item = bag.find(|item| u32::from(item.slot) == slot);
    let item = item.filter(|item| spirit::is_one(item, world.refdata()));
    match item.ok_or(NO_SPIRIT)?.awake_until {
        0 => Err(NEVER_AWAKENED),
        _ => Ok(()),
    }
}

/// The time of the spirit in `slot` gets longer by that of the item `ref_id`. One that is over
/// runs from now on.
fn extend(world: &mut World, uid: u32, ref_id: u32, slot: u32) {
    let more = seconds(world, ref_id);
    let slot = u8::try_from(slot).expect("it was asked for");
    let item = lying_in(world, uid, slot);
    item.awake_until = item.awake_until.max(unix_now()) + more;
    let seconds = i32::try_from(spirit::time_left(item)).unwrap_or(i32::MAX);
    tell(world, uid, DevilSpiritUpdate::Awake { slot, seconds });
}

fn lying_in(world: &mut World, uid: u32, slot: u8) -> &mut Item {
    let player = world.player_mut(uid).expect("who uses an item is a player");
    let mut bag = player.character.bag.iter_mut();
    bag.find(|item| item.slot == slot).expect("it is used")
}

/// Whoever wears a spirit whose time is over since the last look is told of it. It stays where
/// it is.
fn tell_who_is_over(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let now = unix_now();
    let last = std::mem::replace(&mut world.state_mut::<Looked>().0, now);
    let is_over = |item: &&Item| last < item.awake_until && item.awake_until <= now;
    let over = world.players().filter_map(|(uid, player)| {
        let spirit = player.character.avatar.iter().find(is_over)?;
        Some((uid, spirit.slot))
    });
    for (uid, slot) in over.collect::<Vec<_>>() {
        values::tell(world, uid);
        tell(world, uid, DevilSpiritUpdate::Over { slot });
    }
}

fn tell(world: &mut World, uid: u32, update: DevilSpiritUpdate) {
    if let Some(session) = world.session_of(uid) {
        world.send(session, Packet::DevilSpiritUpdate(update));
    }
}
