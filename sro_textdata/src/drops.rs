//! What monsters drop: seventeen tables of the vSRO server's shard database,
//! exported by the user as those of [`crate::nest`] are; the client's
//! `textdata` holds only the gold of a level.
//!
//! The loot of a monster comes in two ways. Most is drawn by the monster's
//! level, in rounds: gold ([`RefDropGold`]), and for each kind of item first a
//! class, which stands for the items' degree, from the kind's own table
//! ([`RefDropClassSelEquip`] and its nine siblings), then one of the class's
//! items ([`RefDropItemAssign`]). The rest is given to a monster by name:
//! items ([`RefMonsterAssignedItemDrop`]) and groups of items
//! ([`RefMonsterAssignedItemRndDrop`], [`RefDropItemGroup`]), and for a few
//! monsters other counts than the usual ones
//! ([`RefCustomizingReservedItemDropForMonster`]). What the server does with
//! each column is [F OpenVSRO, e404152d5] unless marked.

use crate::Row;

/// `_RefDropGold`: the gold of one pile.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refdropgold.tsv"], columns = 4)]
pub struct RefDropGold {
    /// The monster's level.
    #[row(key)]
    pub level: u8,
    /// Of 1, that a round gives gold at all.
    pub chance: f32,
    pub min: u32,
    pub max: u32,
}

/// `_RefDropOptLvlSel`: how many plus an equipment has when it drops.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refdropoptlvlsel.tsv"], columns = 3)]
pub struct RefDropOptLvlSel {
    #[row(key)]
    pub plus: u8,
    /// Of 1, that it has this many or fewer: a draw takes the first row it is
    /// not above.
    pub up_to: f32,
}

/// A row of a `_RefDropClassSel_*` table: a monster's level, with a chance for
/// each class of the kind of item.
pub trait ClassChances: Row {
    fn level(&self) -> u8;
    fn chances(&self) -> &[f32];
}

/// The ten types of such rows.
macro_rules! class_chances {
    ($($(#[$doc:meta])* $name:ident($file:literal, $columns:literal, $classes:tt);)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Row)]
        #[row(files = [$file], columns = $columns)]
        pub struct $name {
            /// The monster's level.
            #[row(key)]
            pub level: u8,
            /// Of 1, for the classes 1, 2 and so on; what they leave of 1 is
            /// the chance of no item.
            pub chances: [f32; $classes],
        }

        impl ClassChances for $name {
            fn level(&self) -> u8 {
                self.level
            }

            fn chances(&self) -> &[f32] {
                &self.chances
            }
        }
    )*};
}
class_chances! {
    /// `_RefDropClassSel_Equip`: weapons, armour and jewellery. Three classes
    /// are a degree.
    RefDropClassSelEquip("refdropclasssel_equip.tsv", 37, 36);
    /// `_RefDropClassSel_RareEquip`: the same of rarity 2, one of 1,000 draws
    /// of equipment.
    RefDropClassSelRareEquip("refdropclasssel_rareequip.tsv", 37, 36);
    /// `_RefDropClassSel_Recover`: potions (3-3-1).
    RefDropClassSelRecover("refdropclasssel_recover.tsv", 8, 7);
    /// `_RefDropClassSel_Cure`: pills (3-3-2).
    RefDropClassSelCure("refdropclasssel_cure.tsv", 15, 14);
    /// `_RefDropClassSel_Ammo`: arrows and bolts (3-3-4).
    RefDropClassSelAmmo("refdropclasssel_ammo.tsv", 7, 6);
    /// `_RefDropClassSel_Scroll`: scrolls (3-3-3).
    RefDropClassSelScroll("refdropclasssel_scroll.tsv", 4, 3);
    /// `_RefDropClassSel_Reinforce`: what adds a plus (3-3-10).
    RefDropClassSelReinforce("refdropclasssel_reinforce.tsv", 3, 2);
    /// `_RefDropClassSel_Alchemy_Tablet`: tablets (3-3-11-3).
    RefDropClassSelAlchemyTablet("refdropclasssel_alchemy_tablet.tsv", 13, 12);
    /// `_RefDropClassSel_Alchemy_MagicStone`: magic stones (3-3-11-1 and -7).
    RefDropClassSelAlchemyMagicStone("refdropclasssel_alchemy_magicstone.tsv", 13, 12);
    /// `_RefDropClassSel_Alchemy_ATTRStone`: attribute stones (3-3-11-2).
    RefDropClassSelAlchemyAttrStone("refdropclasssel_alchemy_attrstone.tsv", 13, 12);
}

/// `_RefDropItemAssign`: an item that a class holds. The item's type says of
/// which kind of item, its country for the monsters of which.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refdropitemassign.tsv"], columns = 6)]
pub struct RefDropItemAssign {
    /// Bits: 1 drops from monsters, 2 comes out of an item taken apart. 0 is
    /// out of use.
    pub groups: u32,
    /// The item's ref id.
    pub item: u32,
    /// Its share in its class.
    pub weight: u32,
    /// The chance that it falls once it is drawn.
    pub percent: u32,
    /// Counted from 1; negative for the item's own `ItemClass`.
    pub class: i32,
    /// How many fall. An equipment is always one.
    pub count: u16,
}

/// `_RefDropItemGroup`: one item of a group.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refdropitemgroup.tsv"], columns = 6, service)]
pub struct RefDropItemGroup {
    pub group: u32,
    /// The item's ref id.
    #[row(skip = 1)]
    pub item: u32,
    /// Of 1, that it is taken once it is drawn.
    pub chance: f32,
    /// The group of magic options an equipment gets, 0 for none.
    pub options: u32,
}

/// `_RefMonster_AssignedItemDrop`: an item one monster drops. The columns
/// skipped here, nine magic options and the time an item is rented for, are
/// empty in every row [V Shard].
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refmonster_assigneditemdrop.tsv"], columns = 26)]
pub struct RefMonsterAssignedItemDrop {
    /// The monster's ref id.
    pub monster: u32,
    /// The item's ref id.
    pub item: u32,
    #[row(skip = 1)]
    pub plus: u8,
    /// How often it is drawn, between the two.
    pub draws_min: u8,
    pub draws_max: u8,
    /// Of 1, that a draw gives it.
    pub chance: f32,
}

/// `_RefMonster_AssignedItemRndDrop`: a group of items one monster drops from.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refmonster_assigneditemrnddrop.tsv"], columns = 10, service)]
pub struct RefMonsterAssignedItemRndDrop {
    /// The monster's ref id.
    pub monster: u32,
    pub group: u32,
    /// 1: each item of the group falls once at most.
    #[row(skip = 1)]
    pub once: u8,
    /// How many items fall, between the two.
    pub min: u8,
    pub max: u8,
    /// Of 1, that any fall.
    pub chance: f32,
}

/// `_RefCustomizingReservedItemDropForMonster`: a monster whose loot is
/// counted differently.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refcustomizingreserveditemdropformonster.tsv"], columns = 9)]
pub struct RefCustomizingReservedItemDropForMonster {
    /// The monster's ref id.
    pub monster: u32,
    /// The rarity the monster has when it spawns.
    pub rarity: u8,
    /// 4: a magic option that the equipment of group 0 gets, not a count.
    pub command: u32,
    /// What it sets: 0 equipment, 1 rare equipment, 6 what adds a plus,
    /// 10 tablets, 11 gold, 12 draws, 14 return scrolls.
    pub group: u8,
    /// Groups 0, 6, 10 and 14: the fewest and the most that fall. 11: how many
    /// times the gold, and how many rounds. 12: how often a round tries each
    /// kind of item, and how many rounds where 11 is not set. 1: one of how
    /// many pieces of equipment is rare, and how many times the chance of
    /// every class.
    pub values: [u32; 2],
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::nest::test::numbered;

    #[test]
    fn each_field_reads_its_own_column() {
        let gold = RefDropGold {
            level: 0,
            chance: 1.0,
            min: 2,
            max: 3,
        };
        assert_eq!(numbered::<RefDropGold>(None).rows(), [gold]);
        let plus = RefDropOptLvlSel {
            plus: 0,
            up_to: 1.0,
        };
        assert_eq!(numbered::<RefDropOptLvlSel>(None).rows(), [plus]);
        // One of the ten that `class_chances` writes.
        let classes = RefDropClassSelScroll {
            level: 0,
            chances: [1.0, 2.0, 3.0],
        };
        assert_eq!(numbered::<RefDropClassSelScroll>(None).rows(), [classes]);
        let assigned = RefDropItemAssign {
            groups: 0,
            item: 1,
            weight: 2,
            percent: 3,
            class: 4,
            count: 5,
        };
        assert_eq!(numbered::<RefDropItemAssign>(None).rows(), [assigned]);
        let of_a_group = RefDropItemGroup {
            group: 1,
            item: 3,
            chance: 4.0,
            options: 5,
        };
        assert_eq!(numbered::<RefDropItemGroup>(None).rows(), [of_a_group]);
        let item = RefMonsterAssignedItemDrop {
            monster: 0,
            item: 1,
            plus: 3,
            draws_min: 4,
            draws_max: 5,
            chance: 6.0,
        };
        assert_eq!(numbered::<RefMonsterAssignedItemDrop>(None).rows(), [item]);
        let group = RefMonsterAssignedItemRndDrop {
            monster: 1,
            group: 2,
            once: 4,
            min: 5,
            max: 6,
            chance: 7.0,
        };
        assert_eq!(
            numbered::<RefMonsterAssignedItemRndDrop>(None).rows(),
            [group]
        );
        let counts = RefCustomizingReservedItemDropForMonster {
            monster: 0,
            rarity: 1,
            command: 2,
            group: 3,
            values: [4, 5],
        };
        let read = numbered::<RefCustomizingReservedItemDropForMonster>(None);
        assert_eq!(read.rows(), [counts]);
    }
}
