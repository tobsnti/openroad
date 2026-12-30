//! Putting on a costume and taking it off: 0x7034 ops 36 and 35, between the bag and
//! the avatar slots [F OpenVSRO, e404152d5]. No capture holds one of them.
//!
//! Idea: an avatar slot says nothing of what lies in it, because the original's client
//! asks for the first free one. What a costume is, and whether one of its kind is worn
//! already, only the items themselves say.

use packets::agent::inventory::{
    ChainedMove, CostumeOffRequest, CostumeOnRequest, InventoryOperationResult,
};
use packets::agent::prelude::{EntityEquip, EntityUnequip};
use packets::{Packet, SubKind};

use super::moving::{in_slot, landing};
use super::operation::{operation, NOTHING_THERE, NO_ROOM, NO_SUCH_SLOT};
use super::wearing::{may_wear, row, NOT_WORN_THERE};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::spirit;
use crate::store::{Character, Item, BAG_START};
use crate::values;
use crate::world::World;

/// How many avatar slots there are.
const SLOTS: u8 = 5;
/// The slot is none of the bag or of the avatar. The client shows no text.
const OUTSIDE: u16 = 3;
/// The devil's spirit was never awakened, or its time is over.
const ASLEEP: u16 = 0x18F9;

/// TypeID 3 and 4 of a costume.
type Kind = (u32, u32);
const DRESS: Kind = (13, 2);
/// Wings and what else is worn on a dress.
const ATTACHMENT: Kind = (13, 3);

pub(super) fn register(r: &mut Registrar) {
    operation(r, put_on);
    operation(r, take_off);
}

/// Whoever sees the character is told of it (0x3038), and its client of its values
/// (0x303D), to which a costume adds its blue ones.
fn put_on(
    world: &mut World,
    uid: u32,
    request: CostumeOnRequest,
) -> Result<InventoryOperationResult, u16> {
    let CostumeOnRequest { source, target } = request;
    let c = &world
        .player(uid)
        .expect("who asks is in the game")
        .character;
    let (costume, target) = may_put_on(c, world.refdata(), source, target)?;
    let c = &mut world.player_mut(uid).expect("found above").character;
    c.bag.retain(|item| item.slot != source);
    c.avatar.push(Item {
        slot: target,
        ..costume
    });
    let worn = EntityEquip {
        unique_id: uid,
        slot: target,
        ref_id: costume.ref_id,
        opt_level: Some(costume.plus),
    };
    world.broadcast(&world.observers(uid), Packet::EntityEquip(worn));
    values::tell(world, uid);
    Ok(InventoryOperationResult::InventoryToAvatar {
        source,
        target,
        amount: 0,
        chained: Vec::new(),
    })
}

/// What lies in slot `source` of the bag, and the avatar slot it goes to: the one asked
/// for, or the first free one if something lies there.
fn may_put_on(c: &Character, refdata: &RefData, source: u8, target: u8) -> Result<(Item, u8), u16> {
    if source < BAG_START {
        return Err(OUTSIDE);
    }
    let costume = in_slot(&c.bag, source).ok_or(NOTHING_THERE)?;
    if target >= BAG_START {
        return Err(NO_SUCH_SLOT);
    }
    may_wear(
        c,
        refdata,
        costume,
        row(costume, refdata).ok_or(NOT_WORN_THERE)?,
    )?;
    let kind = kind_of(costume, refdata).ok_or(NOT_WORN_THERE)?;
    let dress = worn(c, refdata, DRESS).and_then(|dress| row(dress, refdata));
    let has_hold = dress.is_some_and(|dress| dress.child_item_count > 0);
    if worn(c, refdata, kind).is_some() || kind == ATTACHMENT && !has_hold {
        return Err(NOT_WORN_THERE);
    }
    if spirit::is_one(&costume, refdata) && spirit::time_left(&costume) == 0 {
        return Err(ASLEEP);
    }
    Ok((costume, landing(&c.avatar, 0..SLOTS, target, OUTSIDE)?))
}

/// A costume taken off goes to the first free slot of the bag, whatever slot was asked
/// for. A dress takes along what is attached to it, which goes first.
fn take_off(
    world: &mut World,
    uid: u32,
    request: CostumeOffRequest,
) -> Result<InventoryOperationResult, u16> {
    let c = &world
        .player(uid)
        .expect("who asks is in the game")
        .character;
    let refdata = world.refdata();
    let costume = in_slot(&c.avatar, request.source).ok_or(NOTHING_THERE)?;
    let is_dress = kind_of(costume, refdata) == Some(DRESS);
    let attached = worn(c, refdata, ATTACHMENT).filter(|_| is_dress);
    let mut free = c.free_slots();
    let target = free.next().ok_or(NO_ROOM)?;
    let attached = match attached {
        Some(item) => Some((item, free.next().ok_or(NO_ROOM)?)),
        None => None,
    };
    drop(free);
    for (item, slot) in attached.into_iter().chain([(costume, target)]) {
        let c = &mut world.player_mut(uid).expect("found above").character;
        c.avatar.retain(|worn| worn.slot != item.slot);
        c.bag.push(Item { slot, ..item });
        let gone = EntityUnequip {
            unique_id: uid,
            slot: item.slot,
            ref_id: item.ref_id,
        };
        world.broadcast(&world.observers(uid), Packet::EntityUnequip(gone));
    }
    values::tell(world, uid);
    let chained = attached.map(|(item, target)| ChainedMove {
        op: CostumeOffRequest::KIND,
        source: item.slot,
        target,
        amount: 0,
    });
    Ok(InventoryOperationResult::AvatarToInventory {
        source: costume.slot,
        target,
        amount: 0,
        chained: chained.into_iter().collect(),
    })
}

/// What the character wears of this `kind`.
fn worn(c: &Character, refdata: &RefData, kind: Kind) -> Option<Item> {
    let mut costumes = c.avatar.iter().copied();
    costumes.find(|costume| kind_of(*costume, refdata) == Some(kind))
}

/// `None` for what is no costume: all of them have the TypeIDs 3-1-13, a devil's spirit
/// 3-1-14.
fn kind_of(item: Item, refdata: &RefData) -> Option<Kind> {
    match row(item, refdata)?.type_ids()? {
        (3, 1, family @ 13..=14, part) => Some((family, part)),
        _ => None,
    }
}
