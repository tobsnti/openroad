//! The blue values that help in alchemy. The amount of one is how often it still does: a
//! magic stone adds one time, and with the last the value is gone from its item
//! [F OpenVSRO, e404152d5].

use sro_textdata::magicoption::{ASTRAL, IMMORTAL, REPAIRS};

use super::codes::{ASTRAL_ABOVE_IMMORTAL, MAGIC_STONE_MAX, NO_HONOR_ITEM};
use crate::blue::{BlueValue, BlueValues};
use crate::refdata::RefData;
use crate::store::Item;

/// How often the value `tag` of `item`, which has `most` times at most, helps after a
/// stone for it, or the code of the refusal.
pub(super) fn one_more(
    item: &Item,
    (tag, most): (&str, u16),
    refdata: &RefData,
) -> Result<u16, u16> {
    let left = |tag| place_of(item, tag, refdata).map_or(0, |(_, value)| value.amount);
    let had = left(tag);
    match tag {
        REPAIRS if had == 0 => Err(NO_HONOR_ITEM),
        ASTRAL if left(IMMORTAL) <= had => Err(ASTRAL_ABOVE_IMMORTAL),
        _ if had >= most => Err(MAGIC_STONE_MAX),
        _ => Ok(had + 1),
    }
}

/// The first blue value of `item` with this `tag`, and its place among them.
fn place_of<'a>(item: &'a Item, tag: &str, refdata: &RefData) -> Option<(usize, &'a BlueValue)> {
    let options = refdata.magic_options();
    let mut values = item.blue.iter().enumerate();
    values.find(|(_, value)| options.get(&value.option).is_some_and(|row| row.is(tag)))
}

/// Whether `item` has the value of this `tag`. If so, it helped once more.
pub(super) fn use_one(item: &mut Item, tag: &str, refdata: &RefData) -> bool {
    let Some((at, _)) = place_of(item, tag, refdata) else {
        return false;
    };
    let mut values: Vec<BlueValue> = item.blue.iter().copied().collect();
    if values[at].amount > 1 {
        values[at].amount -= 1;
    } else {
        values.remove(at);
    }
    item.blue = BlueValues::of(&values).expect("no more than it had");
    true
}
