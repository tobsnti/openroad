mod blue;
mod drop;
mod goods;
mod ground;
mod item;
mod loss;
mod party;
mod roll;
mod throw;

use crate::features::testing::fight::{arena, MANGNYANG};
use crate::features::testing::gold::add_piles;
use crate::features::testing::{character, row};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::World;

/// It runs 50 units a second.
fn hero() -> Character {
    character("Hero", 969.0, 1419.0)
}

/// The Mangnyang, a level 1 monster, which drops 28 to 59 gold
/// (`levelgold.txt:1`), and the first six columns of `leveldata.txt:1`.
fn golden() -> RefData {
    let mut refdata = arena(MANGNYANG);
    refdata.add_levels("1\t118\t1\t0\t0\t24\r\n").unwrap();
    add_piles(&mut refdata);
    refdata.add_level_gold("1\t28\t59\r\n");
    refdata
}

/// ITEM_ETC_HP_POTION_01, ITEM_CH_BLADE_01_C_RARE, ITEM_ETC_FIREWORK_SPIN and
/// ITEM_QNO_CH_CHEF_1.
const POTION: u32 = 4;
const RARE_BLADE: u32 = 4052;
const FIREWORK: u32 = 67;
const FOR_A_QUEST: u32 = 2201;

/// The columns of [`GOODS`]: the id, the TypeIDs behind the first, DecayTime,
/// rarity, CanDrop, CanPick, the size of a stack and the durability.
const COLUMNS: [usize; 10] = [1, 10, 11, 12, 13, 15, 20, 21, 57, 63];
const GOODS: [[&str; 10]; 4] = [
    ["4", "3", "1", "1", "180000", "0", "3", "1", "1000", "0"],
    ["4052", "1", "6", "3", "180000", "2", "3", "1", "1", "79"],
    ["67", "3", "6", "1", "1000", "0", "3", "0", "1", "0"],
    ["2201", "3", "9", "0", "180000", "0", "0", "1", "250", "0"],
];

/// The items as the user's data has them.
fn goods() -> RefData {
    let mut refdata = RefData::default();
    add_goods(&mut refdata);
    refdata
}

fn add_goods(refdata: &mut RefData) {
    for values in GOODS {
        let values: Vec<_> = COLUMNS.into_iter().zip(values).collect();
        let item = row(161, &[&[(9, "3")][..], &values].concat());
        refdata.add_items(&item).unwrap();
    }
}

/// What the character `uid` has in its bag, by slot.
fn bag(world: &World, uid: u32) -> Vec<Item> {
    let mut bag = world.player(uid).unwrap().character.bag.clone();
    bag.sort_by_key(|item| item.slot);
    bag
}
