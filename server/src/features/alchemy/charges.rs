//! The blue values that help in alchemy. The amount of one is how often it still does, and
//! with the last time it is gone from its item [F OpenVSRO, e404152d5].

use crate::blue::{BlueValue, BlueValues};
use crate::refdata::RefData;
use crate::store::Item;

/// Whether `item` has the value of this `tag`. If so, it helped once more.
pub(super) fn use_one(item: &mut Item, tag: &str, refdata: &RefData) -> bool {
    let options = refdata.magic_options();
    let helps = |value: &BlueValue| options.get(&value.option).is_some_and(|row| row.is(tag));
    let mut values: Vec<BlueValue> = item.blue.iter().copied().collect();
    let Some(at) = values.iter().position(helps) else {
        return false;
    };
    if values[at].amount > 1 {
        values[at].amount -= 1;
    } else {
        values.remove(at);
    }
    item.blue = BlueValues::of(&values).expect("no more than it had");
    true
}
