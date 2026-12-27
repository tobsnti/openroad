//! What a monster drops, by small tables and by the user's.

use std::collections::BTreeMap;
use std::path::Path;

use fastrand::Rng;

use super::super::roll::loot;
use crate::features::testing::gold::add_piles;
use crate::features::testing::row;
use crate::placed::Dropped;
use crate::refdata::RefData;
use crate::store::Item;

/// MOB_CH_TIGERWOMAN_L3, whose ref id the monster of [`data`] has too.
const MOB: u32 = 7551;

/// The items of [`data`]: the id, the code name, the TypeIDs behind the first,
/// the level and the class.
const ITEMS: [[&str; 7]; 7] = [
    ["11", "BLADE", "1", "6", "3", "18", "8"],
    ["12", "RING", "1", "5", "3", "18", "8"],
    ["13", "BETTER_BLADE", "1", "6", "3", "21", "9"],
    ["14", "BETTER_SPEAR", "1", "6", "4", "21", "9"],
    ["4", "POTION", "3", "1", "1", "0", "1"],
    ["5", "PILL", "3", "2", "1", "0", "1"],
    ["2198", "ITEM_ETC_SCROLL_RETURN_02", "3", "3", "1", "0", "1"],
];

/// Their classes: of the better ones, three draws in four give the blade.
const CLASSES: (&str, &str) = (
    "refdropitemassign.tsv",
    "1\t11\t1\t100\t-1\t1\n1\t12\t1\t100\t-1\t1\n1\t13\t3\t100\t-1\t1\n1\t14\t1\t100\t-1\t1\n\
     1\t4\t1\t100\t-1\t1\n1\t5\t1\t100\t-1\t1\n",
);

/// A Chinese monster of level 20 called `name`, and `tables` for what it drops.
fn data(name: &str, rarity: &str, tables: &[(&str, &str)]) -> RefData {
    let mut data = RefData::default();
    let kind = [(9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let monster = [(1, "7551"), (2, name), (15, rarity), (57, "20"), (59, "1")];
    let monster = row(105, &[&kind[..], &monster].concat());
    data.add_characters(&monster).unwrap();
    for [id, code, tid2, tid3, tid4, level, class] in ITEMS {
        let kind = [(9, "3"), (10, tid2), (11, tid3), (12, tid4)];
        let item = [(1, id), (2, code), (33, level), (61, class)];
        let item = row(161, &[kind, item].concat());
        data.add_items(&item).unwrap();
    }
    data.add_drops(|file| {
        let table = tables.iter().find(|(name, _)| *name == file);
        table.map_or("", |(_, text)| *text)
    })
    .unwrap();
    data
}

/// A row of a table of `classes` classes: at level 20 only `class` is drawn,
/// with `chance`.
fn only(class: usize, chance: &str, classes: usize) -> String {
    row(classes + 1, &[(0, "20"), (class, chance)])
}

/// How many of each item fell in `kills` for a killer of `level`, by its ref id.
fn fallen(data: &RefData, kills: u64, level: u8) -> BTreeMap<u32, u32> {
    let mut fallen = BTreeMap::new();
    let monster = data.monster(MOB).unwrap();
    for seed in 0..kills {
        for what in loot(data, Rng::with_seed(seed), MOB, &monster, level) {
            *fallen.entry(what.ref_id()).or_default() += 1;
        }
    }
    fallen
}

/// The items that fell in `kills` for a killer of the monster's level.
fn items(data: &RefData, kills: u64) -> Vec<Item> {
    let monster = data.monster(MOB).unwrap();
    let found = |seed| loot(data, Rng::with_seed(seed), MOB, &monster, 20);
    let items = (0..kills).flat_map(found).map(|what| match what {
        Dropped::Item(item) => item,
        gold => panic!("{gold:?}"),
    });
    items.collect()
}

/// A potion and a pill that are certain: a normal monster drops one round of
/// them, a champion two, and a titan's 60 rounds end at the 60th find.
#[test]
fn a_monster_drops_rounds_by_its_rarity() {
    let certain = only(1, "1", 7);
    let pill = only(1, "1", 14);
    let tables = [
        CLASSES,
        ("refdropclasssel_recover.tsv", certain.as_str()),
        ("refdropclasssel_cure.tsv", pill.as_str()),
    ];
    for (rarity, each) in [("0", 1), ("1", 2), ("5", 30)] {
        let fallen = fallen(&data("MOB", rarity, &tables), 1, 20);
        assert_eq!(fallen, BTreeMap::from([(4, each), (5, each)]), "{rarity}");
    }
}

/// A pill for one try in 20: a party monster tries nine times where another
/// does once, and a giant one 36 times in each of its five rounds. Its gold is
/// nine times that of an ordinary monster.
#[test]
fn a_party_monster_drops_more() {
    let pill = only(1, "0.05", 14);
    let tables = [CLASSES, ("refdropclasssel_cure.tsv", pill.as_str())];
    let pills = |rarity| fallen(&data("MOB", rarity, &tables), 2000, 20)[&5];
    for (rarity, about) in [("0", 100), ("16", 740), ("20", 8422)] {
        let pills = pills(rarity);
        assert!(pills.abs_diff(about) < 50 + about / 50, "{rarity}: {pills}");
    }
    let gold = |rarity| {
        let mut data = data("MOB", rarity, &[]);
        add_piles(&mut data);
        data.add_level_gold("20\t28\t59\r\n");
        let monster = data.monster(MOB).unwrap();
        let found = |seed| loot(&data, Rng::with_seed(seed), MOB, &monster, 20);
        let piles = (0..100).flat_map(found).map(|what| match what {
            Dropped::Gold { amount, .. } => amount,
            Dropped::Item(item) => panic!("{item:?}"),
        });
        piles.sum::<u32>()
    };
    assert_eq!(gold("16"), 9 * gold("0"));
}

/// Class 9 is certain, but its items are above the monster's level: for the
/// blade falls that of class 8, and for the spear nothing.
#[test]
fn an_item_above_the_monsters_level_gives_way_to_one_of_its_type() {
    let equip = only(9, "1", 36);
    let tables = [CLASSES, ("refdropclasssel_equip.tsv", equip.as_str())];
    let fallen = fallen(&data("MOB", "0", &tables), 10_000, 20);
    let [(11, blades)] = Vec::from_iter(fallen)[..] else {
        panic!("only the blade falls");
    };
    assert!(blades.abs_diff(7500) < 200, "{blades}");
}

/// The further the killer's level is above the monster's 20, the fewer of the
/// titan's 60 pills fall: all up to 26, 60 % at 30 and none at 45.
#[test]
fn fewer_fall_for_a_killer_far_above() {
    let pill = only(1, "1", 14);
    let tables = [CLASSES, ("refdropclasssel_cure.tsv", pill.as_str())];
    let data = data("MOB", "5", &tables);
    let pills = |level| fallen(&data, 100, level).remove(&5).unwrap_or(0);
    assert_eq!((pills(1), pills(26), pills(45)), (6000, 6000, 0));
    assert!(pills(30).abs_diff(3600) < 200, "{}", pills(30));
}

/// A unique drops 10 to 20 return scrolls, and 5 to 10 times has a chance of
/// 3 in 10 for equipment, never of a ring. What its rounds draw is next to
/// nothing here.
#[test]
fn a_unique_drops_scrolls_and_equipment() {
    let equip = only(8, "0.0000001", 36);
    let tables = [CLASSES, ("refdropclasssel_equip.tsv", equip.as_str())];
    let data = data("MOB", "3", &tables);
    let monster = data.monster(MOB).unwrap();
    let scrolls = |seed| {
        let found = loot(&data, Rng::with_seed(seed), MOB, &monster, 20);
        found.iter().filter(|what| what.ref_id() == 2198).count()
    };
    assert!((0..100).all(|seed| (10..=20).contains(&scrolls(seed))));
    let fallen = fallen(&data, 1000, 20);
    assert_eq!(fallen.get(&12), None);
    assert!(fallen[&11].abs_diff(2250) < 200, "{fallen:?}");
}

/// Two pieces of an item that is given to the monster fall each time, unless a
/// quest called it.
#[test]
fn a_monster_drops_what_is_given_to_it() {
    let given = row(26, &[(0, "7551"), (1, "4"), (4, "2"), (5, "2"), (6, "1")]);
    let tables = [("refmonster_assigneditemdrop.tsv", given.as_str())];
    let potions = |name| fallen(&data(name, "0", &tables), 1, 20);
    assert_eq!(potions("MOB"), BTreeMap::from([(4, 2)]));
    assert_eq!(potions("MOB_QT_01"), BTreeMap::new());
}

/// Each white value of a piece of equipment has a roll of its own, the lowest of
/// three draws and so 7.26 of 31 on average. A blade has seven of them, a ring two
/// and a pill none.
#[test]
fn the_white_values_of_equipment_are_rolled() {
    let equip = only(8, "1", 36);
    let pill = only(1, "1", 14);
    let tables = [
        CLASSES,
        ("refdropclasssel_equip.tsv", equip.as_str()),
        ("refdropclasssel_cure.tsv", pill.as_str()),
    ];
    let items = items(&data("MOB", "5", &tables), 500);
    for (ref_id, values) in [(11, 7), (12, 2), (5, 0)] {
        let these = items.iter().filter(|item| item.ref_id == ref_id);
        let variances: Vec<u64> = these.map(|item| item.variance).collect();
        for place in 0..values {
            let rolls = variances
                .iter()
                .map(|variance| (variance >> (5 * place)) % 32);
            let average = rolls.sum::<u64>() as f32 / variances.len() as f32;
            assert!((average - 7.26).abs() < 0.3, "{ref_id} {place}: {average}");
        }
        let beyond = |variance: &u64| variance >> (5 * values) == 0;
        assert!(variances.iter().all(beyond), "{ref_id}");
    }
}

/// A single item that is given to the monster falls as its row has it, with its plus
/// and the lowest white values. Those of a piece from a group are rolled.
#[test]
fn a_single_item_falls_as_its_row_has_it() {
    let single = [
        (0, "7551"),
        (1, "12"),
        (3, "5"),
        (4, "1"),
        (5, "1"),
        (6, "1"),
    ];
    let single = row(26, &single);
    let tables = [
        ("refmonster_assigneditemdrop.tsv", single.as_str()),
        (
            "refmonster_assigneditemrnddrop.tsv",
            "1\t7551\t2\tGROUP\t0\t1\t1\t1\t0\t0\n",
        ),
        ("refdropitemgroup.tsv", "1\t2\tGROUP\t11\t1\t0\n"),
    ];
    let items = items(&data("MOB", "0", &tables), 1);
    let [blade, ring] = &items[..] else {
        panic!("{items:?}");
    };
    assert_eq!(
        (blade.ref_id, blade.plus, blade.variance > 0),
        (11, 0, true)
    );
    assert_eq!((ring.ref_id, ring.plus, ring.variance), (12, 5, 0));
}

/// A unique for which the tables have numbers of its own drops by these: twice
/// the pill that is certain in a round, no return scrolls, and equipment three
/// times by a chance of 3 in 10. Its group gives two potions.
#[test]
fn a_monster_may_have_numbers_of_its_own() {
    let equip = only(8, "0.0000001", 36);
    let pill = only(1, "1", 14);
    let tables = [
        CLASSES,
        ("refdropclasssel_equip.tsv", equip.as_str()),
        ("refdropclasssel_cure.tsv", pill.as_str()),
        (
            "refcustomizingreserveditemdropformonster.tsv",
            "7551\t3\t1\t11\t0\t2\t\t\t\n7551\t3\t1\t12\t1\t2\t\t\t\n\
             7551\t3\t2\t0\t3\t3\t\t\t\n",
        ),
        (
            "refmonster_assigneditemrnddrop.tsv",
            "1\t7551\t2\tGROUP\t0\t2\t2\t1\t0\t0\n",
        ),
        ("refdropitemgroup.tsv", "1\t2\tGROUP\t4\t1\t0\n"),
    ];
    let mut fallen = fallen(&data("MOB", "3", &tables), 1000, 20);
    let blades = fallen.remove(&11).unwrap();
    assert!(blades.abs_diff(900) < 120, "{blades}");
    assert_eq!(fallen, BTreeMap::from([(4, 2000), (5, 2000)]));
}

/// What 61 kills of the Tiger Woman gave on the vSRO server, 50 by a character
/// of level 29 and 11 by one of level 27 [V capture, peer vSRO]: piles of gold,
/// its return scrolls, potions, equipment, pills, ammunition and the rest. The
/// user's tables give as many of each. Without the tables of
/// `docs/shard-export.md` she drops the gold, the scrolls and 40 elixirs.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
fn the_tiger_woman_drops_what_she_did() {
    let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
    let dir = Path::new(&dir);
    let data = RefData::load(dir).unwrap();
    let expected = if dir.join("refdropitemassign.tsv").exists() {
        [274, 574, 279, 270, 202, 143, 260]
    } else {
        [274, 574, 0, 0, 0, 0, 40]
    };
    let mut drawn = [0; 7];
    for (kills, level) in [(5000, 29), (1100, 27)] {
        for (ref_id, count) in fallen(&data, kills, level) {
            let item = data.item(ref_id).unwrap();
            drawn[match item.type_ids().unwrap() {
                _ if item.is_gold() => 0,
                _ if ref_id == 2198 => 1,
                (3, 3, 1, _) => 2,
                (3, 1, ..) => 3,
                (3, 3, 2, _) => 4,
                (3, 3, 4, _) => 5,
                _ => 6,
            }] += count;
        }
    }
    println!("{expected:?} {drawn:?}");
    for (expected, drawn) in expected.into_iter().zip(drawn) {
        let (expected, drawn) = (expected as f32, drawn as f32 / 100.0);
        let (apart, most) = ((expected - drawn).abs(), 3.0 * drawn.sqrt());
        assert!(apart <= most, "{expected} {drawn}");
    }
}
