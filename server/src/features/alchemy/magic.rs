//! What a magic stone makes of its item.

use sro_textdata::itemdata::ItemDataRow;

use super::charges::one_more;
use super::codes::{CANT_BE_REINFORCED, ELIXIR_MISMATCH, NO_REINFORCE_STUFF, NO_ROOM};
use super::stone::takes;
use crate::blue::{counts, places_taken, BlueValue, BlueValues};
use crate::durability::keep_left;
use crate::refdata::RefData;
use crate::store::Item;

/// The item gets the blue value of `stone`, or another amount of it if it has it
/// already: one time more of a value that counts how often it helps. As in the original
/// it is drawn whether the stone takes before anything else is looked at, so one that
/// does not go with the item can be lost too.
pub(super) fn give(
    mut equipment: Item,
    row: &ItemDataRow,
    stone: &ItemDataRow,
    refdata: &RefData,
    dice: &mut fastrand::Rng,
) -> Result<Option<Item>, u16> {
    let options = refdata.magic_options();
    // Ours: nobody loses a stone for a value that comes to nothing here yet.
    let option = options.given_by(stone);
    let option = option.filter(|option| option.counted().is_some() || counts(option));
    let option = option.ok_or(NO_REINFORCE_STUFF)?;
    if !takes(stone, dice) {
        return Ok(None);
    }
    if row.degree() != Some(option.degree.into()) {
        return Err(CANT_BE_REINFORCED);
    }
    if !option.fits(row) {
        return Err(ELIXIR_MISMATCH);
    }
    let amount = match option.counted() {
        Some(counted) => one_more(&equipment, counted, refdata)?,
        None => dice.choice(option.amounts()).ok_or(NO_ROOM)?,
    };
    let mut values: Vec<BlueValue> = equipment.blue.iter().copied().collect();
    let is_the_same = |value: &&mut BlueValue| {
        let row = options.get(&value.option);
        row.is_some_and(|row| row.does_as(option))
    };
    if let Some(value) = values.iter_mut().find(is_the_same) {
        value.amount = amount;
    } else {
        if places_taken(&equipment) >= row.most_magic_options.into() {
            return Err(NO_ROOM);
        }
        let option = option.id;
        values.push(BlueValue { option, amount });
    }
    let blue = BlueValues::of(&values).ok_or(NO_ROOM)?;
    keep_left(&mut equipment, refdata, |item| item.blue = blue);
    Ok(Some(equipment))
}
