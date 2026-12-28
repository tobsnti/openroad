//! What comes of a fuse when it runs.

use std::ops::RangeInclusive;

use packets::agent::alchemy::AlchemyReinforceResponse;
use sro_textdata::itemdata::ItemDataRow;

use super::answer::{changed, ran, refuse};
use super::codes::{DEGREE_MISMATCH, ELIXIR_MISMATCH, ELIXIR_NOT_LOADED, EQUIPMENT_NOT_LOADED};
use super::stuff::{find, Stuff};
use super::Kind;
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

/// Runs the fuse of `stuff` for the character `uid`. It raises the plus of the
/// equipment by one, or takes all of it. One elixir and one powder are used up
/// either way, but not if the items do not go together.
pub(super) fn run(world: &mut World, session: SessionId, uid: u32, stuff: Stuff) {
    let bag = &world.player(uid).expect("in the game").character.bag;
    let fuse = match Fuse::of(stuff, bag, world.refdata()) {
        Ok(fuse) => fuse,
        Err(code) => return refuse(world, session, Kind::Elixir, code),
    };
    let dice = world.chance();
    let succeeded = dice.u8(..100) < fuse.chance;
    let risky = !succeeded && fuse.equipment.plus >= RISKY;
    let weaker = (risky && dice.bool()).then(|| dice.u8(WEAKER));
    let breaks = risky && weaker.is_none() && !fuse.spared;

    let ack = if breaks {
        AlchemyReinforceResponse::broken(fuse.equipment.slot)
    } else {
        let mut equipment = fuse.equipment;
        equipment.plus = if succeeded { equipment.plus + 1 } else { 0 };
        if let Some(percent) = weaker {
            weaken(&mut equipment, percent, world.refdata());
        }
        changed(world, uid, succeeded, equipment)
    };
    let broken = stuff.equipment.filter(|_| breaks);
    let used = [broken, stuff.elixir, stuff.powder].into_iter().flatten();
    ran(world, session, uid, Kind::Elixir, used, ack);
}

/// A fuse whose items go together.
struct Fuse {
    equipment: Item,
    /// In a hundred.
    chance: u8,
    /// No failure destroys an item of the item mall.
    spared: bool,
}

impl Fuse {
    /// Of the items of `stuff` in `bag`, or the code of the refusal.
    fn of(stuff: Stuff, bag: &[Item], refdata: &RefData) -> Result<Fuse, u16> {
        let find = |serial| find(serial, bag, refdata);
        let (equipment, row) = find(stuff.equipment).ok_or(EQUIPMENT_NOT_LOADED)?;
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
        Ok(Fuse {
            equipment,
            chance: chance(elixir, powder, equipment.plus),
            spared: row.is_cash(),
        })
    }
}

/// The chance in a hundred to strengthen an item at `plus`: what the elixir gives
/// there and what the powder adds, at least 10.
pub(super) fn chance(elixir: &ItemDataRow, powder: Option<&ItemDataRow>, plus: u8) -> u8 {
    let share = |row| u16::from(share(row, plus));
    let sum = share(elixir) + powder.map_or(0, share);
    sum.clamp(10, 100) as u8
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
