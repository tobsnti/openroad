//! What monsters drop, as the original's tables have it. A server has them only
//! if its user exported them from their database (`docs/shard-export.md`); of a
//! table that is missing nothing drops. How a monster's loot is drawn from them
//! is the loot feature's.

use std::collections::HashMap;

use fastrand::Rng;
use sro_textdata::drops::{
    ClassChances, RefCustomizingReservedItemDropForMonster, RefDropClassSelAlchemyAttrStone,
    RefDropClassSelAlchemyMagicStone, RefDropClassSelAlchemyTablet, RefDropClassSelAmmo,
    RefDropClassSelCure, RefDropClassSelEquip, RefDropClassSelRareEquip, RefDropClassSelRecover,
    RefDropClassSelReinforce, RefDropClassSelScroll, RefDropItemAssign, RefDropItemGroup,
    RefDropOptLvlSel, RefMonsterAssignedItemDrop, RefMonsterAssignedItemRndDrop,
};
use sro_textdata::itemdata::{ItemData, ItemDataRow};
use sro_textdata::{LoadError, Row, Table};

/// The kinds of item that are drawn by a monster's level, each with a
/// `_RefDropClassSel_*` table of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Equip,
    RareEquip,
    Recover,
    Cure,
    Ammo,
    Scroll,
    Reinforce,
    Tablet,
    MagicStone,
    AttrStone,
}

impl Kind {
    /// The kind that `item` is drawn as [F OpenVSRO, e404152d5].
    fn of(item: &ItemDataRow) -> Option<Kind> {
        Some(match item.type_ids()? {
            (3, 1, _, _) if item.rarity() == 2 => Kind::RareEquip,
            (3, 1, _, _) => Kind::Equip,
            (3, 3, 1, _) => Kind::Recover,
            (3, 3, 2, _) => Kind::Cure,
            (3, 3, 4, _) => Kind::Ammo,
            (3, 3, 3, _) => Kind::Scroll,
            (3, 3, 10, _) => Kind::Reinforce,
            (3, 3, 11, 3) => Kind::Tablet,
            (3, 3, 11, 1 | 7) => Kind::MagicStone,
            (3, 3, 11, 2) => Kind::AttrStone,
            _ => return None,
        })
    }
}

/// The tables. A class is a number from 1 on, and stands for the degree of the
/// items in it.
#[derive(Debug, Default)]
pub struct Drops {
    /// By the kind of item and the monster's level.
    chances: HashMap<(Kind, u8), Vec<f32>>,
    /// By the kind of item, the monster's country and the class.
    items: HashMap<(Kind, u8, u32), Vec<RefDropItemAssign>>,
    /// By the monster.
    given: HashMap<u32, Vec<RefMonsterAssignedItemDrop>>,
    given_groups: HashMap<u32, Vec<RefMonsterAssignedItemRndDrop>>,
    own: HashMap<u32, Vec<RefCustomizingReservedItemDropForMonster>>,
    /// By the group.
    groups: HashMap<u32, Vec<RefDropItemGroup>>,
    plus: Vec<RefDropOptLvlSel>,
}

impl Drops {
    /// Reads the tables: `text` gives the text of a file, which is empty for
    /// one that is missing. `items` tells the kind, the country and the class
    /// of an item.
    pub(crate) fn read<'a>(
        text: impl Fn(&str) -> &'a str,
        items: &ItemData,
    ) -> Result<Drops, LoadError> {
        let mut drops = Drops {
            given: rows_by(&text, |row: &RefMonsterAssignedItemDrop| row.monster)?,
            given_groups: rows_by(&text, |row: &RefMonsterAssignedItemRndDrop| row.monster)?,
            own: rows_by(&text, |row: &RefCustomizingReservedItemDropForMonster| {
                row.monster
            })?,
            groups: rows_by(&text, |row: &RefDropItemGroup| row.group)?,
            plus: rows(&text)?,
            ..Drops::default()
        };
        drops.add_chances::<RefDropClassSelEquip>(Kind::Equip, &text)?;
        drops.add_chances::<RefDropClassSelRareEquip>(Kind::RareEquip, &text)?;
        drops.add_chances::<RefDropClassSelRecover>(Kind::Recover, &text)?;
        drops.add_chances::<RefDropClassSelCure>(Kind::Cure, &text)?;
        drops.add_chances::<RefDropClassSelAmmo>(Kind::Ammo, &text)?;
        drops.add_chances::<RefDropClassSelScroll>(Kind::Scroll, &text)?;
        drops.add_chances::<RefDropClassSelReinforce>(Kind::Reinforce, &text)?;
        drops.add_chances::<RefDropClassSelAlchemyTablet>(Kind::Tablet, &text)?;
        drops.add_chances::<RefDropClassSelAlchemyMagicStone>(Kind::MagicStone, &text)?;
        drops.add_chances::<RefDropClassSelAlchemyAttrStone>(Kind::AttrStone, &text)?;
        for row in rows::<RefDropItemAssign>(&text)? {
            let item = i32::try_from(row.item).ok().and_then(|id| items.0.get(&id));
            let Some((item, kind)) = item.and_then(|item| Some((item, Kind::of(item)?))) else {
                continue;
            };
            if row.groups & 1 == 0 {
                continue;
            }
            let class = u32::try_from(row.class).unwrap_or(item.class());
            // Country 3 is every country.
            for country in 0..=1 {
                if matches!(item.country(), Some(of) if of == 3 || of == u32::from(country)) {
                    let class = drops.items.entry((kind, country, class));
                    class.or_default().push(row);
                }
            }
        }
        Ok(drops)
    }

    fn add_chances<'a, R: ClassChances>(
        &mut self,
        kind: Kind,
        text: &impl Fn(&str) -> &'a str,
    ) -> Result<(), LoadError> {
        for row in rows::<R>(text)? {
            let chances = row.chances().to_vec();
            self.chances.insert((kind, row.level()), chances);
        }
        Ok(())
    }

    /// The chance of each class of `kind`, from class 1 on, for a monster of
    /// `level`. What they leave of 1 is the chance of none.
    pub fn chances(&self, kind: Kind, level: u8) -> &[f32] {
        self.chances.get(&(kind, level)).map_or(&[], Vec::as_slice)
    }

    /// The items of a class that monsters of `country` drop: 0 China, 1 Europe.
    pub fn items(&self, kind: Kind, country: u8, class: u32) -> &[RefDropItemAssign] {
        let items = self.items.get(&(kind, country, class));
        items.map_or(&[], Vec::as_slice)
    }

    /// The items that only the monster of the ref id `monster` drops.
    pub fn given(&self, monster: u32) -> &[RefMonsterAssignedItemDrop] {
        self.given.get(&monster).map_or(&[], Vec::as_slice)
    }

    /// The groups of items that only it drops from.
    pub fn given_groups(&self, monster: u32) -> &[RefMonsterAssignedItemRndDrop] {
        self.given_groups.get(&monster).map_or(&[], Vec::as_slice)
    }

    /// The items of such a group.
    pub fn group(&self, group: u32) -> &[RefDropItemGroup] {
        self.groups.get(&group).map_or(&[], Vec::as_slice)
    }

    /// The plus that `draw`, from 0 to 1, gives a piece of equipment: 7 at most
    /// [F OpenVSRO, e404152d5].
    pub fn plus(&self, draw: f32) -> u8 {
        let row = self.plus.iter().find(|row| draw <= row.up_to);
        row.map_or(0, |row| row.plus.min(7))
    }

    /// The numbers it has instead of those of its rarity, none for most.
    pub fn own(&self, monster: u32) -> &[RefCustomizingReservedItemDropForMonster] {
        self.own.get(&monster).map_or(&[], Vec::as_slice)
    }
}

/// Which of `weights` the dice fall on; `None` if there are none.
pub(crate) fn weighted(
    weights: impl Iterator<Item = f32> + Clone,
    dice: &mut Rng,
) -> Option<usize> {
    let sum: f32 = weights.clone().sum();
    hit(dice.f32() * sum, weights)
}

/// Which of `shares`, laid end to end, `at` lies in; `None` past the last.
pub(crate) fn hit(mut at: f32, mut shares: impl Iterator<Item = f32>) -> Option<usize> {
    shares.position(|share| {
        at -= share;
        at < 0.0
    })
}

/// The rows of the file that holds `R`, by one of their numbers.
fn rows_by<'a, R: Row>(
    text: &impl Fn(&str) -> &'a str,
    number: impl Fn(&R) -> u32,
) -> Result<HashMap<u32, Vec<R>>, LoadError> {
    let mut by: HashMap<u32, Vec<R>> = HashMap::new();
    for row in rows(text)? {
        by.entry(number(&row)).or_default().push(row);
    }
    Ok(by)
}

/// The rows of the file that holds `R`.
fn rows<'a, R: Row>(text: &impl Fn(&str) -> &'a str) -> Result<Vec<R>, LoadError> {
    Ok(Table::parse(text(R::FILES[0]))?.into_rows())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::testing::row;
    use crate::refdata::RefData;

    /// A potion for both countries, a Chinese blade and its rare one. The rows
    /// put the potion into class 2 and leave the others in the class of their
    /// itemdata row; the last is not for monsters.
    #[test]
    fn an_item_is_found_by_its_kind_country_and_class() {
        let mut data = RefData::default();
        for (id, type_ids, country, rarity, class) in [
            ("4", ["3", "3", "1", "1"], "3", "0", "1"),
            ("107", ["3", "1", "6", "3"], "0", "0", "7"),
            ("4052", ["3", "1", "6", "3"], "0", "2", "9"),
        ] {
            let type_ids = (9..).zip(type_ids).collect::<Vec<_>>();
            let rest = [(1, id), (14, country), (15, rarity), (61, class)];
            data.add_items(&row(161, &[&type_ids, &rest[..]].concat()))
                .unwrap();
        }
        data.add_drops(|file| match file {
            "refdropitemassign.tsv" => {
                "1\t4\t10\t100\t2\t1\n\
                 1\t107\t20\t100\t-1\t1\n\
                 3\t4052\t30\t100\t-1\t1\n\
                 2\t4\t40\t100\t2\t1\n"
            }
            "refdropclasssel_scroll.tsv" => "20\t0.1\t0.2\t0.3\n",
            _ => "",
        })
        .unwrap();
        let drops = data.drops();
        let of = |kind, country, class| {
            let rows = drops.items(kind, country, class).iter();
            rows.map(|row| row.item).collect::<Vec<_>>()
        };
        assert_eq!(of(Kind::Recover, 0, 2), [4]);
        assert_eq!(of(Kind::Recover, 1, 2), [4]);
        assert_eq!(of(Kind::Equip, 0, 7), [107]);
        assert!(of(Kind::Equip, 1, 7).is_empty());
        assert_eq!(of(Kind::RareEquip, 0, 9), [4052]);
        assert_eq!(drops.chances(Kind::Scroll, 20), [0.1, 0.2, 0.3]);
        assert!(drops.chances(Kind::Scroll, 21).is_empty());
    }
}
