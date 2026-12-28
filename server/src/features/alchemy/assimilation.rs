//! The attribute assimilation: a stone that takes can change another value of its item
//! too, a white or a blue one, for better or worse. How often it does, in percent, is the
//! plus of the stone. One that was made or came of equipment has a plus, one that a
//! monster dropped has none [F OpenVSRO, e404152d5].

use fastrand::Rng;
use sro_textdata::itemdata::ItemDataRow;
use sro_textdata::magicoption::{ASSIMILATION_GUARD, NOT_REPARABLE};

use super::attribute::roll_white;
use super::charges::use_one;
use super::fuse::packed;
use crate::blue::{places_taken, BlueValue, BlueValues};
use crate::durability::keep_left;
use crate::refdata::RefData;
use crate::store::Item;

/// A new stone of `ref_id`. Its plus is one of those that its row has in `params`, each
/// as often as the others. Some stones have none, and so has everything else that is made
/// like a stone.
pub(super) fn new_stone(ref_id: u32, params: &[usize], refdata: &RefData, dice: &mut Rng) -> Item {
    let row = refdata.item(ref_id);
    let row = row.filter(|row| matches!(row.type_ids(), Some((3, 3, 11, 1 | 2))));
    let named = row
        .iter()
        .flat_map(|row| params.iter().flat_map(|n| packed(row, *n)));
    let pluses: Vec<u8> = named.filter(|plus| *plus > 0).collect();
    Item {
        plus: dice.choice(pluses).unwrap_or(0),
        ..Item::one(0, ref_id)
    }
}

/// What becomes of `equipment` after a stone of the row `stone` with this `plus` took.
/// Each of its white values and each place that its blue values take is as likely as the
/// others, but the value that an attribute stone is for stays as it is. Nothing changes
/// if the equipment has the [`ASSIMILATION_GUARD`].
pub(super) fn assimilate(
    mut equipment: Item,
    row: &ItemDataRow,
    stone: &ItemDataRow,
    plus: u8,
    refdata: &RefData,
    dice: &mut Rng,
) -> Item {
    if dice.u8(..=100) >= plus || use_one(&mut equipment, ASSIMILATION_GUARD, refdata) {
        return equipment;
    }
    let whites = row.white_values().len();
    let places = whites + places_taken(&equipment);
    if places == 0 {
        return equipment;
    }
    let place = dice.usize(..places);
    if row.rolled_by(stone) == Some(place) {
        equipment
    } else if place < whites {
        roll_white(equipment, row, place, refdata, dice)
    } else {
        draw_blue(equipment, place - whites, refdata, dice).unwrap_or(equipment)
    }
}

/// `equipment` with another amount of its blue value `at`. `None` if there is nothing to
/// change: what it lost for good of its durability, which takes the last place, stays,
/// and so does a value that counts how often it helps or, which is ours, one whose
/// amount says nothing.
fn draw_blue(mut equipment: Item, at: usize, refdata: &RefData, dice: &mut Rng) -> Option<Item> {
    let mut values: Vec<BlueValue> = equipment.blue.iter().copied().collect();
    let value = values.get_mut(at)?;
    let option = refdata.magic_options().get(&value.option)?;
    if option.counted().is_some() || option.codename == NOT_REPARABLE {
        return None;
    }
    value.amount = dice.choice(option.amounts())?;
    let blue = BlueValues::of(&values)?;
    keep_left(&mut equipment, refdata, |item| item.blue = blue);
    Some(equipment)
}
