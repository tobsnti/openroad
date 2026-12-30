//! The sets of items, and what one gives who wears several pieces of it.
//!
//! Idea: `refsetitemgroup.txt` names the sets. For two to eleven worn pieces each has the number of
//! a group, and the rows of that group in `refmagicoptgroup.txt` are the blue values it gives.
//! Nobody asks for the number, so [`SetItem::gives`] leads from the count of worn pieces straight
//! to the [`SetGift`]s.
//!
//! In the user's data 24 sets of armor give some for two, four and six pieces and two of
//! accessories for two and four. The sets of the Roc, of weapons and of shields give none
//! [V PK2].

use std::collections::{BTreeMap, HashMap};

use crate::{LoadError, Row, Table};

/// `Type` of the rows of `refmagicoptgroup.txt` that are for a set.
const OF_A_SET: u8 = 2;
/// From how many pieces on a set can give something.
const FEWEST: u8 = 2;

/// A blue value that a set gives.
#[derive(Clone, Copy, Debug, PartialEq, Row)]
#[row(files = ["refmagicoptgroup.txt"], columns = 11, service)]
pub struct SetGift {
    group: u32,
    kind: u8,
    /// The id of its row in `magicoption.txt`.
    #[row(skip = 1)]
    pub option: u32,
    #[row(skip = 1)]
    pub amount: u16,
}

/// A set, and the group of what it gives from two pieces on up to eleven, 0 for nothing.
#[derive(Clone, Debug, PartialEq, Row)]
#[row(files = ["refsetitemgroup.txt"], columns = 18, service)]
pub struct SetRow {
    id: u32,
    #[row(skip = 2)]
    name: String,
    #[row(skip = 3)]
    groups: [u32; 10],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetItem {
    /// The key of its name.
    pub name: String,
    /// What it gives, by the count of worn pieces from which on it does.
    pub gifts: BTreeMap<u8, Vec<SetGift>>,
}

impl SetItem {
    /// What it gives who wears so many `pieces` of it: the values of the highest count up to that
    /// [F OpenVSRO, e404152d5: RefSetItemGroup::GetMagicOptGroup].
    pub fn gives(&self, pieces: u8) -> &[SetGift] {
        let gifts = self.gifts.range(..=pieces).next_back();
        gifts.map_or(&[], |(_, gifts)| gifts)
    }
}

/// The sets by their id, which their pieces name ([`crate::itemdata::ItemDataRow::set_id`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetItems(HashMap<u32, SetItem>);

impl SetItems {
    /// The files that [`SetItems::parse`] takes, in its order.
    pub const FILES: [&str; 2] = [SetRow::FILES[0], SetGift::FILES[0]];

    pub fn parse([sets, gifts]: [&str; 2]) -> Result<Self, LoadError> {
        let mut groups: HashMap<u32, Vec<SetGift>> = HashMap::new();
        for gift in Table::<SetGift>::parse(gifts)?.into_rows() {
            if gift.kind == OF_A_SET {
                groups.entry(gift.group).or_default().push(gift);
            }
        }
        let set = |row: SetRow| {
            let gifts = (FEWEST..).zip(row.groups);
            let gifts = gifts
                .filter_map(|(pieces, group)| Some((pieces, groups.get(&group)?.clone())))
                .collect();
            let name = row.name;
            (row.id, SetItem { name, gifts })
        };
        let sets = Table::<SetRow>::parse(sets)?.into_rows();
        Ok(Self(sets.into_iter().map(set).collect()))
    }

    pub fn get(&self, id: u32) -> Option<&SetItem> {
        self.0.get(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of the user's data without their Korean notes: a set of armor, one of the Roc, and the
    /// values of the first, among those of an item of the Roc.
    const FILES: [&str; 2] = [
        "//DBtoMedia\n\
         1\t1\tITEMSET_ROC_CH_M_RED_LIGHTNING\t\tSN_ITEMSET_ROC_RED_LIGHTNING\txxx\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t\n\
         1\t13\tITEM_11_SET_A_CH_M_HEAVY\t\tSN_ITEM_11_SET_A_DEFENSE\txxx\t0\t21\t2\t0\t3\t0\t4\t0\t0\t0\t0\t0\t\n",
        "1\t1\t1\tMAGIC_NOR_ROCSET_001\t357\t10\t6\t0\txxx\t0\txxx\t\n\
         1\t2\t2\tMAGIC_11_SET_A_DEFENSE_2\t389\t1\t1\t0\txxx\t0\txxx\t\n\
         1\t3\t2\tMAGIC_11_SET_A_DEFENSE_4\t389\t1\t1\t0\txxx\t0\txxx\t\n\
         1\t3\t2\tMAGIC_11_SET_A_DEFENSE_4\t390\t1\t10\t0\txxx\t0\txxx\t\n\
         1\t4\t2\tMAGIC_11_SET_A_DEFENSE_6\t389\t1\t2\t0\txxx\t0\txxx\t\n\
         1\t4\t2\tMAGIC_11_SET_A_DEFENSE_6\t390\t1\t10\t0\txxx\t0\txxx\t\n",
    ];

    #[test]
    fn a_set_gives_what_the_highest_count_up_to_the_worn_pieces_says() {
        let sets = SetItems::parse(FILES).unwrap();
        let armor = sets.get(13).unwrap();
        assert_eq!(armor.name, "SN_ITEM_11_SET_A_DEFENSE");
        let gives = |pieces| -> Vec<(u32, u16)> {
            let gifts = armor.gives(pieces).iter();
            gifts.map(|gift| (gift.option, gift.amount)).collect()
        };
        let expected = [
            vec![],
            vec![(389, 1)],
            vec![(389, 1)],
            vec![(389, 1), (390, 10)],
            vec![(389, 1), (390, 10)],
            vec![(389, 2), (390, 10)],
            vec![(389, 2), (390, 10)],
        ];
        assert_eq!([1, 2, 3, 4, 5, 6, 7].map(gives), expected);
        assert!(sets.get(1).unwrap().gifts.is_empty());
        assert!(sets.get(2).is_none());
    }
}
