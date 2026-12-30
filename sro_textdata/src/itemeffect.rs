//! `itemeffect.txt`: what is seen on a character as it puts an item on, takes it off or uses it,
//! and as the time of the item runs out. A row names the code name in `skilleffect.txt` that
//! has the look and the sound of it.
//!
//! In the user's data these are ten devil's spirits, and the item that makes their time longer.
//! The section for whole kinds of items is empty there [V PK2] and is not read.

use crate::{LoadError, Row, Table};

/// When it is seen, by the numbers of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemMoment {
    PutOn = 0,
    TakenOff = 1,
    Used = 2,
    TimeOver = 3,
}

#[derive(Clone, Debug, PartialEq, Row)]
#[row(files = ["itemeffect.txt"], columns = 3, section = "itemcodename")]
struct ItemEffect {
    item: String,
    effect: String,
    moment: u8,
}

#[derive(Clone, Debug, Default)]
pub struct ItemEffects(Table<ItemEffect>);

impl ItemEffects {
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        Table::parse(text).map(Self)
    }

    /// The code name of what is seen for the `item`, itself named by its code name.
    pub fn of(&self, item: &str, moment: ItemMoment) -> Option<&str> {
        let mut rows = self.0.rows().iter();
        let row = rows.find(|row| row.item == item && row.moment == moment as u8)?;
        Some(&row.effect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of the user's data.
    const FILE: &str = "\
//\t\t\t\n\
#section\titemcodename\t\t\n\
ITEM_MALL_AVATAR_M_NASRUN\tITEMSKILL_MALL_AVATAR_NASRUN_AWAKE\t2\t\n\
ITEM_MALL_AVATAR_M_NASRUN\tITEMSKILL_MALL_AVATAR_NASRUN_EQUIP\t0\t\n\
#section\titemtypeid\t\t\t\t\t\n\
//  TID 1\tTID 2\tTID 3\tTID 4\tSkillEffect Codename\t\t\n";

    #[test]
    fn an_item_is_seen_in_another_way_at_each_moment() {
        let effects = ItemEffects::parse(FILE).unwrap();
        let spirit = |moment| effects.of("ITEM_MALL_AVATAR_M_NASRUN", moment);
        let awake = "ITEMSKILL_MALL_AVATAR_NASRUN_AWAKE";
        assert_eq!(spirit(ItemMoment::Used), Some(awake));
        let put_on = "ITEMSKILL_MALL_AVATAR_NASRUN_EQUIP";
        assert_eq!(spirit(ItemMoment::PutOn), Some(put_on));
        assert_eq!(spirit(ItemMoment::TimeOver), None);
        assert_eq!(effects.of("ITEM_ETC_HP_POTION_01", ItemMoment::Used), None);
    }
}
