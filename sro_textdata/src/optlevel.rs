//! What an item gives for its plus: the blue values and the skills of a devil's spirit.
//!
//! Idea: `refabilitybyitemoptleveldata.txt` has a number for each plus of an item, and the two
//! other files say what that number stands for: `refmagicoptbyitemoptleveldata.txt` the blue
//! values, `refskillbyitemoptleveldata.txt` the skills. Nobody asks for the number, so
//! [`OptLevelTable`] leads from the item and its plus straight to the [`Gifts`].
//!
//! In the user's data ten items have rows: the devil's spirits of the item mall for +0 to +10
//! and the two that an event gave for +0. The eight coloured ones of the event have none
//! [V PK2], so whoever asks has to do without.

use std::collections::{BTreeMap, HashMap};

use crate::{LoadError, Row, Table};

/// What an item gives with one plus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gifts {
    /// In the order of the file, in which the original's tooltip lists them
    /// [F OpenVSRO, e404152d5].
    pub options: Vec<OptionGift>,
    pub skills: Vec<u32>,
}

/// A blue value that an item gives. The last column names a text of its own for the tooltip,
/// which none of the user's 250 rows has.
#[derive(Clone, Copy, Debug, PartialEq, Row)]
#[row(files = ["refmagicoptbyitemoptleveldata.txt"], columns = 5)]
pub struct OptionGift {
    link: u32,
    /// The id of its row in `magicoption.txt`.
    pub option: u32,
    pub amount: u16,
    /// Under which heading the tooltip has it: 0 the basic ones, 1 the additional ones, 2 the
    /// magic ones.
    pub tier: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Row)]
#[row(files = ["refskillbyitemoptleveldata.txt"], columns = 2)]
struct SkillGift {
    link: u32,
    skill: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Row)]
#[row(files = ["refabilitybyitemoptleveldata.txt"], columns = 4, service)]
struct Level {
    link: u32,
    item: u32,
    plus: u8,
}

/// The [`Gifts`] of each item, by its plus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OptLevelTable(HashMap<u32, BTreeMap<u8, Gifts>>);

impl OptLevelTable {
    /// The files that [`OptLevelTable::parse`] takes, in its order.
    pub const FILES: [&str; 3] = [Level::FILES[0], OptionGift::FILES[0], SkillGift::FILES[0]];

    pub fn parse([levels, options, skills]: [&str; 3]) -> Result<Self, LoadError> {
        let mut gifts: HashMap<u32, Gifts> = HashMap::new();
        for gift in Table::<OptionGift>::parse(options)?.into_rows() {
            gifts.entry(gift.link).or_default().options.push(gift);
        }
        for gift in Table::<SkillGift>::parse(skills)?.into_rows() {
            let skills = &mut gifts.entry(gift.link).or_default().skills;
            skills.push(gift.skill);
        }
        let mut table = Self::default();
        for level in Table::<Level>::parse(levels)?.into_rows() {
            let gifts = gifts.get(&level.link).cloned().unwrap_or_default();
            let of_item = table.0.entry(level.item).or_default();
            of_item.insert(level.plus, gifts);
        }
        Ok(table)
    }

    /// What `item` gives with this `plus`: the row of it, or that of the next lower one, as the
    /// original's client looks it up [F OpenVSRO, e404152d5].
    pub fn of(&self, item: u32, plus: u8) -> Option<&Gifts> {
        let (_, gifts) = self.0.get(&item)?.range(..=plus).next_back()?;
        Some(gifts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of the user's data: the red devil's spirit of the mall with +2 to +4.
    const FILES: [&str; 3] = [
        "1\t3\t24405\t2\n1\t4\t24405\t3\n1\t5\t24405\t4\n",
        "3\t354\t17\t0\txxx\t\n3\t355\t17\t0\txxx\t\n\
         4\t354\t18\t0\txxx\t\n4\t355\t18\t0\txxx\t\n4\t356\t1\t1\txxx\t\n",
        "3\t31142\n4\t31143\n4\t31151\n",
    ];

    #[test]
    fn an_item_gives_what_the_highest_row_up_to_its_plus_says() {
        let table = OptLevelTable::parse(FILES).unwrap();
        let gives = |plus| {
            let gifts = table.of(24405, plus)?;
            let options = gifts.options.iter();
            let options = options.map(|gift| (gift.option, gift.amount, gift.tier));
            Some((options.collect(), gifts.skills.clone()))
        };
        let third = (
            vec![(354, 18, 0), (355, 18, 0), (356, 1, 1)],
            vec![31143, 31151],
        );
        assert_eq!(gives(1), None);
        assert_eq!(
            gives(2),
            Some((vec![(354, 17, 0), (355, 17, 0)], vec![31142]))
        );
        assert_eq!(gives(3), Some(third));
        // The row of +4 is there, but no other file has its number.
        assert_eq!(gives(9), Some((vec![], vec![])));
        assert_eq!(table.of(24971, 3), None);
    }
}
