//! What comes of a fuse when it runs.

use std::ops::RangeInclusive;

use packets::agent::alchemy::AlchemyReinforceResponse;
use sro_textdata::itemdata::ItemDataRow;
use sro_textdata::magicoption::{ASTRAL, IMMORTAL, LUCKY, STEADY};

use super::answer::{changed, ran, refuse};
use super::charges::use_one;
use super::codes::{DEGREE_MISMATCH, ELIXIR_MISMATCH, ELIXIR_NOT_LOADED, EQUIPMENT_NOT_LOADED};
use super::stuff::{find, Stuff};
use super::Kind;
use crate::boosts::Value;
use crate::durability::weaken;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

/// From this plus on, half of the failures destroy the item, and the other half
/// take [`WEAKER`] of its durability for good.
const RISKY: u8 = 5;

/// In percent. The original's upper end is 50 (MATTR_DEC_MAXDUR,
/// `magicoption.txt:3`), but it draws that once in 32768 times.
const WEAKER: RangeInclusive<u8> = 36..=49;

/// The plus that [`ASTRAL`] leaves an item that had as much or more.
const LEFT_BY_ASTRAL: u8 = 4;

/// By how much [`LUCKY`] raises the chance, in a hundred.
const LUCK: u16 = 5;

/// Runs the fuse of `stuff` for the character `uid`. It raises the plus of the
/// equipment by one, or [`fail`]s. One elixir and one powder are used up either way,
/// but not if the items do not go together.
pub(super) fn run(world: &mut World, session: SessionId, uid: u32, stuff: Stuff) {
    let mut dice = world.chance().fork();
    let worn_luck = world.boosts(uid).on(Value::Luck, 0.0) as u16;
    let bag = &world.player(uid).expect("in the game").character.bag;
    let refdata = world.refdata();
    let fuse = match Fuse::of(stuff, bag, worn_luck, refdata) {
        Ok(fuse) => fuse,
        Err(code) => return refuse(world, session, Kind::Elixir, code),
    };
    let Item { slot, plus, .. } = fuse.equipment;
    let succeeded = dice.u8(..100) < fuse.chance;
    let left = if succeeded {
        let plus = plus + 1;
        Some(Item {
            plus,
            ..fuse.equipment
        })
    } else {
        fail(fuse, refdata, &mut dice)
    };
    let ack = match left {
        Some(equipment) => changed(world, uid, succeeded, equipment),
        None => AlchemyReinforceResponse::broken(slot),
    };
    let broken = stuff.equipment.filter(|_| left.is_none());
    let used = [broken, stuff.elixir, stuff.powder].into_iter().flatten();
    ran(world, session, uid, Kind::Elixir, used, ack);
}

/// What a failure leaves of the equipment, `None` if nothing. Its blue values help
/// against each loss, but only against one that would come.
fn fail(fuse: Fuse, refdata: &RefData, dice: &mut fastrand::Rng) -> Option<Item> {
    let mut equipment = fuse.equipment;
    if equipment.plus >= RISKY {
        if dice.bool() {
            if !use_one(&mut equipment, STEADY, refdata) {
                weaken(&mut equipment, dice.u8(WEAKER), refdata);
            }
        } else if !fuse.spared && !use_one(&mut equipment, IMMORTAL, refdata) {
            return None;
        }
    }
    let astral = equipment.plus >= LEFT_BY_ASTRAL && use_one(&mut equipment, ASTRAL, refdata);
    equipment.plus = if astral { LEFT_BY_ASTRAL } else { 0 };
    Some(equipment)
}

/// A fuse whose items go together.
struct Fuse {
    /// Without the luck that it had for this fuse.
    equipment: Item,
    /// In a hundred.
    chance: u8,
    /// No failure destroys an item of the item mall.
    spared: bool,
}

impl Fuse {
    /// Of the items of `stuff` in `bag`, or the code of the refusal.
    fn of(stuff: Stuff, bag: &[Item], worn_luck: u16, refdata: &RefData) -> Result<Fuse, u16> {
        let find = |serial| find(serial, bag, refdata);
        let (mut equipment, row) = find(stuff.equipment).ok_or(EQUIPMENT_NOT_LOADED)?;
        let (_, elixir) = find(stuff.elixir).ok_or(ELIXIR_NOT_LOADED)?;
        let powder = find(stuff.powder).map(|(_, powder)| powder);
        let kind = row.type_ids().map_or(0, |(_, _, tid3, _)| tid3);
        let mut kinds = [1, 5].into_iter().flat_map(|n| packed(elixir, n));
        if !kinds.any(|strengthened| u32::from(strengthened) == kind) {
            return Err(ELIXIR_MISMATCH);
        }
        if powder.is_some_and(|powder| powder.param(1) != row.degree().map(i64::from)) {
            return Err(DEGREE_MISMATCH);
        }
        let plus = equipment.plus;
        let luck = || use_one(&mut equipment, LUCKY, refdata);
        Ok(Fuse {
            chance: chance(elixir, powder, plus, luck, worn_luck),
            equipment,
            spared: row.is_cash(),
        })
    }
}

/// The chance in a hundred to strengthen an item at `plus`: what the elixir gives
/// there, what the powder adds, if it is still not sure what `luck` does, and the
/// `worn_luck` of the character's costume, at least 10. The luck is used up by it, whatever
/// comes of the fuse.
pub(super) fn chance(
    elixir: &ItemDataRow,
    powder: Option<&ItemDataRow>,
    plus: u8,
    luck: impl FnOnce() -> bool,
    worn_luck: u16,
) -> u8 {
    let share = |row| u16::from(share(row, plus));
    let sum = share(elixir) + powder.map_or(0, share);
    let luck = if sum < 100 && luck() { LUCK } else { 0 };
    (sum + luck + worn_luck).clamp(10, 100) as u8
}

/// What `row`, an elixir's or a powder's, gives at `plus`: `Param2` to `Param4`
/// hold twelve of these, the last of which stands for every higher plus too.
fn share(row: &ItemDataRow, plus: u8) -> u8 {
    let step = usize::from(plus.min(11));
    packed(row, 2 + step / 4)[step % 4]
}

/// The four bytes in `Param<n>` of `row`, the highest first.
pub(super) fn packed(row: &ItemDataRow, n: usize) -> [u8; 4] {
    (row.param(n).unwrap_or(0) as u32).to_be_bytes()
}
