//! What the sets of items give who wears several of their pieces.
//!
//! Idea: nothing of it is kept. Whoever asks for the values of a character has the pieces counted
//! that it wears then, so nothing is given or taken back when one is put on or taken off. A broken
//! one counts like any other [F OpenVSRO, e404152d5: CSetMagicOptionOP].

use std::collections::{BTreeMap, HashMap};

use sro_textdata::itemdata::ItemDataRow;
use sro_textdata::magicoption::MagicOptionRow;

use crate::boosts::Boosts;
use crate::refdata::RefData;
use crate::store::Item;

/// The tag of the blue value that raises the plus of all worn pieces of its set.
const RAISES_PLUS: &str = "reis";

/// With which plus each of the worn `equipment` counts: that of its own, and what its set adds.
pub(crate) fn plus<'a>(equipment: &[Item], refdata: &'a RefData) -> impl Fn(&Item) -> u8 + 'a {
    let raises = given(equipment, refdata).filter(|(_, row, _)| row.is(RAISES_PLUS));
    let raised: HashMap<u32, u8> = raises.map(|(set, _, by)| (set, by as u8)).collect();
    move |item: &Item| {
        let by = set_of(item, refdata).and_then(|set| raised.get(&set));
        item.plus.saturating_add(by.copied().unwrap_or(0))
    }
}

/// What the sets of the worn `equipment` add to the values of its wearer.
pub(crate) fn boosts(equipment: &[Item], refdata: &RefData) -> Boosts {
    given(equipment, refdata)
        .map(|(_, row, amount)| Boosts::of_blue(row, amount))
        .sum()
}

/// The blue values that the sets of the worn `equipment` give: the set, the row and the amount.
fn given<'a>(
    equipment: &[Item],
    refdata: &'a RefData,
) -> impl Iterator<Item = (u32, &'a MagicOptionRow, u16)> {
    let mut pieces: BTreeMap<u32, u8> = BTreeMap::new();
    for set in equipment.iter().filter_map(|item| set_of(item, refdata)) {
        *pieces.entry(set).or_default() += 1;
    }
    pieces.into_iter().flat_map(move |(id, pieces)| {
        let set = refdata.set(id).into_iter();
        let gifts = set.flat_map(move |set| set.gives(pieces));
        gifts.filter_map(move |gift| {
            let row = refdata.magic_options().get(&gift.option)?;
            Some((id, row, gift.amount))
        })
    })
}

fn set_of(item: &Item, refdata: &RefData) -> Option<u32> {
    refdata.item(item.ref_id).and_then(ItemDataRow::set_id)
}

#[cfg(test)]
pub(crate) mod tests {
    use packets::agent::ingame::Ailment;

    use super::*;
    use crate::blue::tests::with_more_rows;
    use crate::features::testing::row;

    pub(crate) const HELMET: u32 = 25445;
    const RING: u32 = 25429;
    const PLAIN: u32 = 3637;

    /// The sets 13, of armor, and 25, of accessories, as in the user's data, with an item of each
    /// and one of none. All have a made-up physical defense of 200, and 10 more with each plus.
    pub(crate) fn refdata() -> RefData {
        let mut refdata = RefData::default();
        for (id, set) in [(HELMET, "13"), (RING, "25"), (PLAIN, "0")] {
            let id = id.to_string();
            let cells = [(1, &id[..]), (9, "3"), (10, "1"), (11, "1"), (62, set)];
            let defense = [(65, "200"), (66, "200"), (67, "10")];
            let cells = [&cells[..], &defense].concat();
            refdata.add_items(&row(161, &cells)).unwrap();
        }
        let group = |id, first, second, third| {
            let cells = [(0, "1"), (1, id), (8, first), (10, second), (12, third)];
            row(19, &cells)
        };
        let gift = |group, option, amount| {
            let cells = [(0, "1"), (1, group), (2, "2"), (4, option), (6, amount)];
            row(12, &cells)
        };
        let groups = [group("13", "2", "3", "4"), group("25", "5", "6", "0")];
        let gifts = [
            gift("2", "389", "1"),
            gift("3", "389", "1"),
            gift("3", "390", "10"),
            gift("4", "389", "2"),
            gift("4", "390", "10"),
            gift("5", "389", "1"),
            gift("6", "389", "2"),
        ];
        refdata
            .add_sets([&groups.join("\n"), &gifts.join("\n")])
            .unwrap();
        with_more_rows(
            refdata,
            "
            389 MATTR_REINFORCE_ITEM_SET 1 1 reis 1      1      15 weapon armor accessory
            390 MATTR_RESIST_ALL_SET     1 1 rals 327690 983060 1638430 weapon armor accessory
            ",
        )
    }

    /// Items of these numbers in the first slots, of a plus of 3 each.
    fn wearing(items: &[u32]) -> Vec<Item> {
        let items = (0..).zip(items);
        let item = |(slot, &id)| Item {
            plus: 3,
            ..Item::one(slot, id)
        };
        items.map(item).collect()
    }

    #[test]
    fn a_set_raises_the_plus_of_its_own_pieces() {
        let refdata = refdata();
        let counts_with = |items: &[u32]| {
            let worn = wearing(items);
            let plus = plus(&worn, &refdata);
            worn.iter().map(plus).collect::<Vec<_>>()
        };
        assert_eq!(counts_with(&[HELMET, PLAIN]), [3, 3]);
        assert_eq!(counts_with(&[HELMET, HELMET, PLAIN, RING]), [4, 4, 3, 3]);
        let both = [HELMET, HELMET, RING, RING, RING, RING];
        assert_eq!(counts_with(&both), [4, 4, 5, 5, 5, 5]);
        assert_eq!(counts_with(&[HELMET; 6]), [5; 6]);
    }

    /// From four pieces on the set of armor is against ten states.
    #[test]
    fn a_set_makes_states_weaker() {
        let refdata = refdata();
        let left = |pieces| {
            let boosts = boosts(&wearing(&vec![HELMET; pieces]), &refdata);
            let left = Ailment::ALL.map(|state| boosts.weakened(100, state));
            left.into_iter().filter(|left| *left == 90).count()
        };
        assert_eq!([3, 4, 6].map(left), [0, 10, 10]);
    }
}
