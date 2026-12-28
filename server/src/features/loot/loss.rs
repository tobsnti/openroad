//! What a death costs a character of its things. Of 101 by a monster that is no robber of
//! its, by an enemy in a guild war or by a character that is no foe, from level 11 on, 6 cost it
//! what lies in one slot of its bag, a stack as a whole. A murderer loses more often, the more
//! penalty points it has, and unless it is in a guild war first what it wears. It lands beside
//! the character, and whoever comes first may have it [F OpenVSRO, e404152d5].

use packets::agent::ingame::CharacterDied;
use sro_textdata::itemdata::ItemDataRow;

use super::throw::{let_go, out_of_bag};
use crate::features::combat::api::SPARED_LEVEL;
use crate::features::inventory::api::{answer, in_slot, strip};
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Character, Item, BAG_START};
use crate::values::WEAPON_SLOT;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.on_death(died);
}

/// The character `uid` died and loses what [`lost`] says. Its client is told as if it had
/// thrown it away.
fn died(world: &mut World, uid: u32, _by: u32, cause: u8) {
    let points = world.guilt(uid).points;
    let mut chance = world.chance().fork();
    let player = world.player(uid).expect("who died is in the world");
    let session = player.session;
    let data = world.refdata();
    let slot = lost(&player.character, points, cause, data, &mut chance);
    let item = slot.and_then(|slot| match slot {
        BAG_START.. => out_of_bag(world, uid, slot),
        _ => strip(world, uid, slot),
    });
    if let Some(item) = item {
        let done = let_go(world, uid, item);
        world.send(session, answer(Ok(done)));
    }
}

/// How many of 101 deaths cost an item of who has `points`.
fn often(points: u32) -> u8 {
    match points {
        0 => 6,
        1..4_000 => 31,
        4_000..15_000 => 51,
        15_000..30_000 => 71,
        _ => 101,
    }
}

/// The slot whose item a death costs `character`, if any, that has `points`: none by a foe of
/// its job or in free battle. With some points it is first one that it wears ([`worn`]), but
/// not in a guild war. Of the slots of the bag each is as likely, and if the item in the one
/// that is drawn is to stay, none is lost.
///
/// The level is the one the death left it: who falls from level 11 to 10 keeps
/// everything, while the original draws by the level before.
pub(super) fn lost(
    character: &Character,
    points: u32,
    cause: u8,
    data: &RefData,
    chance: &mut fastrand::Rng,
) -> Option<u8> {
    let worn_too = match cause {
        CharacterDied::MONSTER | CharacterDied::CHARACTER => points > 0,
        CharacterDied::GUILD_WAR => false,
        _ => return None,
    };
    if character.level <= SPARED_LEVEL || chance.u8(..101) >= often(points) {
        return None;
    }
    let goes = |item: &Item| data.item(item.ref_id).is_some_and(falls);
    let worn = worn_too.then(|| worn(character, data, chance));
    let worn = worn.and_then(|slot| in_slot(&character.equipment, slot));
    if let Some(item) = worn.filter(goes) {
        return Some(item.slot);
    }
    let bag = &character.bag;
    let drawn = (!bag.is_empty()).then(|| bag[chance.usize(..bag.len())]);
    drawn.filter(goes).map(|item| item.slot)
}

/// One of the worn slots. In place of the weapon, the suit of a job and ammunition it is one
/// of the armour.
fn worn(character: &Character, data: &RefData, chance: &mut fastrand::Rng) -> u8 {
    const ARMOUR: u8 = 6;
    let slot = chance.u8(..BAG_START);
    let shot = |item: Item| {
        let kind = data.item(item.ref_id).and_then(ItemDataRow::type_ids);
        matches!(kind, Some((3, 3, 4, _)))
    };
    match slot {
        WEAPON_SLOT | SUIT_SLOT => chance.u8(..ARMOUR),
        _ if in_slot(&character.equipment, slot).is_some_and(shot) => chance.u8(..ARMOUR),
        _ => slot,
    }
}

/// Whether a death can cost a character this item. It keeps the equipment of a
/// Seal (rarity 2) or a set (6), event items and what holds a monster.
fn falls(row: &ItemDataRow) -> bool {
    let stays = match row.type_ids() {
        Some((3, 1, ..)) => matches!(row.rarity(), 2 | 6),
        Some((3, 2, ..) | (3, 3, 9, _)) => true,
        _ => false,
    };
    row.falls_at_death() && !stays
}
