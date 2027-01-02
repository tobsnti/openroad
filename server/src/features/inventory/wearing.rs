//! Putting on and taking off: 0x7034 op 0 between the bag and the worn slots 0
//! to 12 [F OpenVSRO, e404152d5]. What is told and in which order is also what
//! nine captured changes show (2026-08-25 12:11) [V capture, peer vSRO].
//!
//! Idea: a change is one or two exchanges, each between a worn slot and a slot
//! of the bag: the item asked for, and what cannot stay in the other hand.
//! [`put_on`] and [`take_off`] find them before anything moves, so a request
//! that is refused changes nothing.

use std::iter;

use packets::agent::inventory::InventoryMoveRequest;
use packets::agent::prelude::{EntityEquip, EntityUnequip};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::moving::{in_slot, landing};
use super::operation::{NOTHING_THERE, NO_ROOM, NO_SUCH_SLOT};
use crate::durability::is_broken;
use crate::features::combat::api as combat;
use crate::features::movement::api::update_speeds;
use crate::refdata::RefData;
use crate::store::{Character, Item, BAG_START};
use crate::values::{self, WEAPON_SLOT};
use crate::world::World;

/// Holds a shield, or what the weapon shoots.
const OFF_HAND_SLOT: u8 = 7;
/// The slots behind it are jewels, and no one else is told of them.
const LAST_SEEN_SLOT: u8 = 8;

/// The client says that this item can't be put on (`UIIT_MSG_STRGERR_EQUIPITEM`).
pub(super) const NOT_WORN_THERE: u16 = 0x180E;
const OTHER_SEX: u16 = 0x1816;
const OTHER_RACE: u16 = 0x182F;
/// Garments or robes together with other armour.
const MIXED_ARMOUR: u16 = 0x1832;
/// The hands are busy while the character attacks.
const BUSY: u16 = 0x1834;
const BROKEN: u16 = 0x1837;
const LEVEL_TOO_LOW: u16 = 0x186C;

/// What lies in these two slots changes places. One slot is worn and one is in
/// the bag, and one of them may be empty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Exchange {
    pub from: u8,
    pub to: u8,
}

impl Exchange {
    fn worn(self) -> u8 {
        self.from.min(self.to)
    }

    fn bag(self) -> u8 {
        self.from.max(self.to)
    }
}

/// What an item is to the one who wears it.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Garments and robes.
    Cloth,
    Armour,
    Jewel,
    Shield,
    Weapon {
        two_handed: bool,
        shoots: Option<Shot>,
    },
    Ammunition(Shot),
}

#[derive(Clone, Copy, PartialEq)]
enum Shot {
    Arrow,
    Bolt,
}

/// What the item of `row` is, and the slots it is worn in. `None` for what
/// cannot be worn, or only in the slot of a module ([`exchange`]).
fn kind(row: &ItemDataRow) -> Option<(Kind, &'static [u8])> {
    let (3, group, family, part) = row.type_ids()? else {
        return None;
    };
    let armour: &[u8] = match part {
        1 => &[0],
        2 => &[2],
        3 => &[1],
        4 => &[4],
        5 => &[3],
        6 => &[5],
        _ => &[],
    };
    let jewel: &[u8] = match part {
        1 => &[9],
        2 => &[10],
        3 => &[11, 12],
        _ => &[],
    };
    let shoots = match part {
        6 => Some(Shot::Arrow),
        12 => Some(Shot::Bolt),
        _ => None,
    };
    let two_handed = row.is_two_handed();
    match (group, family, part) {
        (1, 1 | 9, _) => Some((Kind::Cloth, armour)),
        (1, 2 | 3 | 10 | 11, _) => Some((Kind::Armour, armour)),
        (1, 5 | 12, _) => Some((Kind::Jewel, jewel)),
        (1, 4, _) => Some((Kind::Shield, &[OFF_HAND_SLOT])),
        (1, 6, _) => Some((Kind::Weapon { two_handed, shoots }, &[WEAPON_SLOT])),
        (3, 4, 1) => Some((Kind::Ammunition(Shot::Arrow), &[OFF_HAND_SLOT])),
        (3, 4, 2) => Some((Kind::Ammunition(Shot::Bolt), &[OFF_HAND_SLOT])),
        _ => None,
    }
}

/// The character `uid` puts on what lies in slot `from` of the bag, or takes
/// off what it wears there. What was exchanged, the item asked for first, or
/// the code of the refusal.
pub(super) fn change(world: &mut World, uid: u32, from: u8, to: u8) -> Result<Vec<Exchange>, u16> {
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    let (c, refdata) = (&player.character, world.refdata());
    let moved = in_slot(&c.equipment, from).or(in_slot(&c.bag, from));
    let shield = moved.and_then(|item| kind_of(item, refdata)) == Some(Kind::Shield);
    let asked = Exchange { from, to };
    let hands = asked.worn() == WEAPON_SLOT || shield && asked.worn() == OFF_HAND_SLOT;
    if hands && combat::actions(world, uid) > 0 {
        return Err(BUSY);
    }
    let exchanges = if to < BAG_START {
        put_on(c, refdata, asked)?
    } else {
        take_off(c, refdata, from)?
    };
    carry_out(world, uid, &exchanges);
    Ok(exchanges)
}

/// What `request` exchanges, one slot of which is a module's: whether the item
/// belongs there, only the module knows. What is taken off goes to the slot asked
/// for if that is free.
pub(crate) fn exchange(
    world: &World,
    uid: u32,
    request: &InventoryMoveRequest,
) -> Result<Exchange, u16> {
    let player = world.player(uid);
    let c = &player
        .expect("a character in the game has a player")
        .character;
    let (from, to) = (request.source, request.target);
    if to >= BAG_START {
        in_slot(&c.equipment, from).ok_or(NOTHING_THERE)?;
        let to = landing(&c.bag, BAG_START..c.inventory_size, to, NO_SUCH_SLOT)?;
        return Ok(Exchange { from, to });
    }
    let item = in_slot(&c.bag, from).ok_or(NOTHING_THERE)?;
    let row = row(item, world.refdata()).ok_or(NOT_WORN_THERE)?;
    may_wear(c, world.refdata(), item, row)?;
    Ok(Exchange { from, to })
}

fn put_on(c: &Character, refdata: &RefData, asked: Exchange) -> Result<Vec<Exchange>, u16> {
    let Exchange { from, to } = asked;
    if from >= c.inventory_size {
        return Err(NO_SUCH_SLOT);
    }
    let item = in_slot(&c.bag, from).ok_or(NOTHING_THERE)?;
    let row = row(item, refdata).ok_or(NOT_WORN_THERE)?;
    let (new, slots) = kind(row).ok_or(NOT_WORN_THERE)?;
    may_wear(c, refdata, item, row)?;
    if !slots.contains(&to) {
        return Err(NOT_WORN_THERE);
    }
    let worn = |slot| in_slot(&c.equipment, slot).and_then(|item| kind_of(item, refdata));
    // Where the other hand is emptied to: the slot the new item leaves will do
    // when nothing comes back to it.
    let room = || {
        let left = in_slot(&c.equipment, to).is_none().then_some(from);
        c.free_slots().next().or(left).ok_or(NO_ROOM)
    };
    let other_hand = match new {
        Kind::Cloth | Kind::Armour => {
            let mut others = (0..=5).filter(|slot| *slot != to).filter_map(worn);
            if others.any(|other| other != new) {
                return Err(MIXED_ARMOUR);
            }
            None
        }
        Kind::Jewel => None,
        Kind::Weapon { two_handed, shoots } => {
            let load = shoots.and_then(|shot| {
                let fits = |item: &&Item| kind_of(**item, refdata) == Some(Kind::Ammunition(shot));
                c.bag.iter().filter(fits).map(|item| item.slot).min()
            });
            match (worn(OFF_HAND_SLOT), load) {
                (Some(Kind::Ammunition(_)), _) if shoots.is_some() => None,
                (_, Some(load)) => Some(Exchange {
                    from: load,
                    to: OFF_HAND_SLOT,
                }),
                (None, None) => None,
                (Some(Kind::Shield), None) if !two_handed => None,
                (Some(_), None) => Some(Exchange {
                    from: OFF_HAND_SLOT,
                    to: room()?,
                }),
            }
        }
        Kind::Shield => match worn(WEAPON_SLOT) {
            Some(Kind::Weapon {
                two_handed: true, ..
            }) => Some(Exchange {
                from: WEAPON_SLOT,
                to: room()?,
            }),
            _ => None,
        },
        Kind::Ammunition(shot) => match worn(WEAPON_SLOT) {
            Some(Kind::Weapon { shoots, .. }) if shoots == Some(shot) => None,
            _ => return Err(NOT_WORN_THERE),
        },
    };
    Ok(iter::once(asked).chain(other_hand).collect())
}

/// An item taken off goes to the first free slot, whatever slot was asked for.
/// A bow or a crossbow takes its ammunition along.
fn take_off(c: &Character, refdata: &RefData, from: u8) -> Result<Vec<Exchange>, u16> {
    let item = in_slot(&c.equipment, from).ok_or(NOTHING_THERE)?;
    let shoots = |kind| matches!(kind, Kind::Weapon { shoots, .. } if shoots.is_some());
    let loaded = in_slot(&c.equipment, OFF_HAND_SLOT).and_then(|item| kind_of(item, refdata));
    let unload =
        kind_of(item, refdata).is_some_and(shoots) && matches!(loaded, Some(Kind::Ammunition(_)));
    let leaving = iter::once(from).chain(unload.then_some(OFF_HAND_SLOT));
    let mut free = c.free_slots();
    leaving
        .map(|from| {
            let to = free.next().ok_or(NO_ROOM)?;
            Ok(Exchange { from, to })
        })
        .collect()
}

/// Whether `held`, the item of the row `item`, is worn in its slot, and the
/// character may wear it. What else it wears is not looked at.
pub(crate) fn fits(c: &Character, refdata: &RefData, held: Item, item: &ItemDataRow) -> bool {
    let worn_there = kind(item).is_some_and(|(_, slots)| slots.contains(&held.slot));
    worn_there && may_wear(c, refdata, held, item).is_ok()
}

/// Whether the character may wear `held`, the item of the row `item`: it is for
/// its sex, not broken, for its level and for its race, in this order. Of the
/// masteries an item names, one is enough. The level of its job that a suit
/// takes is not looked at.
pub(super) fn may_wear(
    c: &Character,
    refdata: &RefData,
    held: Item,
    item: &ItemDataRow,
) -> Result<(), u16> {
    const LEVEL: u32 = 1;
    const MASTERIES: std::ops::RangeInclusive<u32> = 0x201..=0x206;
    const EVERY_RACE: u32 = 3;
    let model = refdata.row(c.ref_id);
    let sex = item.gender();
    if sex.is_some() && sex != model.and_then(|model| model.gender()) {
        return Err(OTHER_SEX);
    }
    if is_broken(&held, refdata) {
        return Err(BROKEN);
    }
    let level = |kind| match kind {
        LEVEL => c.level,
        _ => {
            let learned = c.masteries.iter().find(|(id, _)| *id == kind);
            learned.map_or(0, |(_, level)| *level)
        }
    };
    let enough = |(kind, least): (u32, u32)| u32::from(level(kind)) >= least;
    let (masteries, others): (Vec<_>, Vec<_>) = item
        .requirements()
        .partition(|(kind, _)| MASTERIES.contains(kind));
    let mastered = masteries.is_empty() || masteries.into_iter().any(enough);
    if !mastered || !others.into_iter().all(enough) {
        return Err(LEVEL_TOO_LOW);
    }
    let race = item.country();
    if race != Some(EVERY_RACE) && race != model.and_then(|model| model.country()) {
        return Err(OTHER_RACE);
    }
    Ok(())
}

/// Makes the exchanges and tells of them. Whoever sees the character is told
/// what it puts on (0x3038), or takes off with nothing in its place (0x3039).
/// Its client is told the values (0x303D) after each item it takes off, and at
/// the end. Each piece of armour that goes or comes tells the speeds (0x30D0).
pub(super) fn carry_out(world: &mut World, uid: u32, exchanges: &[Exchange]) {
    let observers = world.observers(uid);
    let (mut taken_off, mut put_on) = (Vec::new(), Vec::new());
    for exchange in exchanges {
        let (worn, bag) = (exchange.worn(), exchange.bag());
        let player = world.player_mut(uid).expect("checked by change");
        let c = &mut player.character;
        let old = in_slot(&c.equipment, worn);
        let new = in_slot(&c.bag, bag);
        c.bag.retain(|item| item.slot != bag);
        if worn <= LAST_SEEN_SLOT {
            let ref_id = new.or(old).expect("one slot is taken").ref_id;
            let row = new.and_then(|item| row(item, world.refdata()));
            let equipment = row.is_some_and(|row| row.is_equipment());
            let told = match new {
                Some(item) => Packet::EntityEquip(EntityEquip {
                    unique_id: uid,
                    slot: worn,
                    ref_id,
                    opt_level: equipment.then_some(item.plus),
                }),
                None => Packet::EntityUnequip(EntityUnequip {
                    unique_id: uid,
                    slot: worn,
                    ref_id,
                }),
            };
            world.broadcast(&observers, told);
        }
        taken_off.extend(old.map(|item| (item, bag)));
        put_on.extend(new.map(|item| (item, worn)));
    }
    for (item, slot) in taken_off {
        let c = &mut world.player_mut(uid).expect("checked by change").character;
        c.equipment.retain(|worn| worn.slot != item.slot);
        c.bag.push(Item { slot, ..item });
        values::tell(world, uid);
        tell_speeds(world, uid, item);
        world.items_changed(uid, item.ref_id, item.count.into());
    }
    for (item, slot) in put_on {
        let c = &mut world.player_mut(uid).expect("checked by change").character;
        c.equipment.push(Item { slot, ..item });
        tell_speeds(world, uid, item);
        world.items_changed(uid, item.ref_id, -i32::from(item.count));
    }
    values::tell(world, uid);
}

/// What the character `uid` wears in `slot`, if anything, is taken from it. Whoever sees it is
/// told as when it takes that off, and its client the values.
pub(crate) fn strip(world: &mut World, uid: u32, slot: u8) -> Option<Item> {
    let worn = &mut world.player_mut(uid)?.character.equipment;
    let at = worn.iter().position(|item| item.slot == slot)?;
    let item = worn.remove(at);
    if slot <= LAST_SEEN_SLOT {
        let told = EntityUnequip {
            unique_id: uid,
            slot,
            ref_id: item.ref_id,
        };
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::EntityUnequip(told));
    }
    tell_speeds(world, uid, item);
    values::tell(world, uid);
    Some(item)
}

/// A piece of armour came or went: the speeds of the character `uid`.
fn tell_speeds(world: &mut World, uid: u32, item: Item) {
    let kind = kind_of(item, world.refdata());
    if matches!(kind, Some(Kind::Cloth | Kind::Armour)) {
        update_speeds(world, uid);
    }
}

pub(super) fn row(item: Item, refdata: &RefData) -> Option<&ItemDataRow> {
    refdata.items().get(&i32::try_from(item.ref_id).ok()?)
}

fn kind_of(item: Item, refdata: &RefData) -> Option<Kind> {
    Some(kind(row(item, refdata)?)?.0)
}
