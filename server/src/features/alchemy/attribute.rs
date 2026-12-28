//! What an attribute stone makes of its item.

use sro_textdata::itemdata::{with_roll, ItemDataRow, HIGHEST_ROLL};

use super::codes::STONE_MISMATCH;
use super::stone::takes;
use crate::durability::keep_left;
use crate::refdata::RefData;
use crate::store::Item;

/// What a draw of 0 to 5 makes of a roll, in percent of the highest.
const STEPS: [u32; 6] = [0, 23, 43, 63, 83, 100];

/// The `Rarity` of a sealed item.
const SEALED: u8 = 2;

/// The white value that `stone` is for gets another roll.
pub(super) fn roll_anew(
    equipment: Item,
    row: &ItemDataRow,
    stone: &ItemDataRow,
    refdata: &RefData,
    dice: &mut fastrand::Rng,
) -> Result<Option<Item>, u16> {
    if stone.param(1) != row.degree().map(i64::from) {
        return Err(STONE_MISMATCH);
    }
    let place = row.rolled_by(stone).ok_or(STONE_MISMATCH)?;
    if !takes(stone, dice) {
        return Ok(None);
    }
    Ok(Some(roll_white(equipment, row, place, refdata, dice)))
}

/// `equipment` with another roll of its white value at `place`, better or worse.
pub(super) fn roll_white(
    mut equipment: Item,
    row: &ItemDataRow,
    place: usize,
    refdata: &RefData,
    dice: &mut fastrand::Rng,
) -> Item {
    let roll = new_roll(dice, row.rarity() == SEALED);
    keep_left(&mut equipment, refdata, |item| {
        item.variance = with_roll(item.variance, place, roll);
    });
    equipment
}

/// The lowest of four draws, or of five for a `sealed` item, makes the roll. In the
/// original it is no higher than the number of blue values the item can have
/// either; those of the user's itemdata can have nine, but for the tools of the
/// fortress war, which can have none.
pub(super) fn new_roll(dice: &mut fastrand::Rng, sealed: bool) -> u8 {
    let draws = if sealed { 5 } else { 4 };
    let lowest = (0..draws).map(|_| dice.usize(..STEPS.len())).min();
    let percent = STEPS[lowest.expect("there are draws")];
    (u32::from(HIGHEST_ROLL) * percent / 100) as u8
}
