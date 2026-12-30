//! The devil's spirits (TypeIDs 3-1-14), which are worn in an avatar slot of their own.
//!
//! Idea: one sleeps until its owner awakens it. From then on its time runs out, whether it is
//! worn or not, and while some is left it gives who wears it the values and the skills of its
//! plus ([`RefData::gifts`]) [F OpenVSRO, e404152d5]. All of that follows from the moment when
//! it is over ([`Item::awake_until`]), so nothing is given or taken back when that comes. What
//! awakens it is in `features/spirit`.

use crate::boosts::Boosts;
use crate::clock::unix_now;
use crate::refdata::RefData;
use crate::store::{Character, Item};

pub(crate) fn is_one(item: &Item, refdata: &RefData) -> bool {
    let row = refdata.item(item.ref_id);
    matches!(row.and_then(|row| row.type_ids()), Some((3, 1, 14, _)))
}

/// For how many seconds `item` is awake yet.
pub(crate) fn time_left(item: &Item) -> u32 {
    let left = item.awake_until.saturating_sub(unix_now());
    u32::try_from(left).unwrap_or(u32::MAX)
}

/// The spirit that `c` wears, while it is awake.
pub(crate) fn worn(c: &Character) -> Option<&Item> {
    c.avatar.iter().find(|item| time_left(item) > 0)
}

/// The skills that the spirit of `c` lends it.
pub(crate) fn skills<'a>(c: &Character, refdata: &'a RefData) -> &'a [u32] {
    let gifts = worn(c).and_then(|spirit| refdata.gifts(spirit));
    gifts.map_or(&[], |gifts| &gifts.skills)
}

/// What the spirit of `c` adds to its values.
pub(crate) fn boosts(c: &Character, refdata: &RefData) -> Boosts {
    let gifts = worn(c).and_then(|spirit| refdata.gifts(spirit));
    let options = gifts.into_iter().flat_map(|gifts| &gifts.options);
    let row = |option| refdata.magic_options().get(option);
    options
        .filter_map(|gift| Some(Boosts::of_blue(row(&gift.option)?, gift.amount)))
        .sum()
}
