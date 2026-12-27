//! The blue values that equipment falls with.

use super::roll::{data, items, only, CLASSES};
use crate::blue::tests::{with_more_rows, with_rows};
use crate::durability::{left, most};
use crate::features::testing::row;
use crate::refdata::RefData;
use crate::store::Item;

const BLADE: u32 = 11;
const RING: u32 = 12;
const RARE_RING: u32 = 16;

// Rows of the user's `magicoption.txt`, by their ids.
const STRENGTH: u32 = 11;
const FROSTBITE: u32 = 17;
const IMMORTAL: [u32; 4] = [47, 48, 49, 50];
const NOT_REPARABLE: u32 = 65;
const DURABILITY: u32 = 80;

const MORE_ROWS: &str = "
    48  MATTR_ATHANASIA 2 0,3 atha 65538 196612 327686 weapon
    49  MATTR_ATHANASIA 3 0,3 atha 65538 196612 327686 weapon
    50  MATTR_ATHANASIA 4 0,3 atha 65538 196612 327686 weapon
    234 MATTR_REPAIR    1 0   rep 65538 196612 327686 weapon
";

/// What a monster of this `rarity` drops by `tables`, a blade with up to three blue
/// values, as nothing draws MATTR_REPAIR, and a ring with one.
pub(super) fn with_options(rarity: &str, tables: &[(&str, &str)]) -> RefData {
    let mut data = data("MOB", rarity, &[&[CLASSES], tables].concat());
    data = with_more_rows(with_rows(data), MORE_ROWS);
    let blade = [
        (0, "1"),
        (2, "6"),
        (3, "3"),
        (4, "MATTR_STR"),
        (5, "MATTR_ATHANASIA"),
        (6, "MATTR_DUR"),
        (7, "MATTR_REPAIR"),
    ];
    let ring = [(0, "1"), (2, "5"), (3, "3"), (4, "MATTR_RESIST_FROSTBITE")];
    let rows = [row(30, &blade), row(30, &ring)];
    data.add_options_of_loot(&rows.join("\n")).unwrap();
    data
}

/// The blades and rings of 500 titans, 60 of each.
fn of_titans() -> (RefData, Vec<Item>) {
    let equip = only(8, "1", 36);
    let tables = [
        ("refdropclasssel_equip.tsv", equip.as_str()),
        ("refdropclasssel_rareequip.tsv", equip.as_str()),
    ];
    let data = with_options("5", &tables);
    let items = items(&data, 500);
    (data, items)
}

/// The ids and the amounts of the blue values of `item`.
fn values(item: &Item) -> Vec<(u32, u16)> {
    let values = item.blue.iter();
    values.map(|value| (value.option, value.amount)).collect()
}

/// Whether `count` of `all` is this `share`, but for 1.5 of 100.
fn is_about(count: usize, all: usize, share: f32) -> bool {
    (count as f32 / all as f32 - share).abs() < 0.015
}

#[test]
fn three_pieces_in_ten_have_blue_values_and_every_rare_one() {
    let (_, items) = of_titans();
    let of = |ref_id| items.iter().filter(move |item| item.ref_id == ref_id);
    let blue = of(RING).filter(|ring| !values(ring).is_empty());
    let blue = Vec::from_iter(blue.map(values));
    assert!(is_about(blue.len(), of(RING).count(), 31.0 / 101.0));
    for amount in [1, 3, 5] {
        let these = blue.iter().filter(|ring| ring[..] == [(FROSTBITE, amount)]);
        assert!(is_about(these.count(), blue.len(), 1.0 / 3.0), "{amount}");
    }
    let rare = Vec::from_iter(of(RARE_RING).map(values));
    assert!(rare.len() > 10 && rare.iter().all(|ring| ring.len() == 1));
}

/// The lowest of four draws of 1 to 6 is how often one of the four options of a blade is
/// drawn, so that 37.6 of 100 with any have this one. An option is of the first degree
/// if that is all of its chance, and one of 0.3 for each is of the first four.
#[test]
fn an_item_has_few_blue_values_and_none_twice() {
    let (data, items) = of_titans();
    let blades = items.iter().filter(|item| item.ref_id == BLADE);
    let blades = Vec::from_iter(blades.map(values));
    let with = |option| {
        let has = |blade: &&Vec<(u32, u16)>| blade.iter().any(|value| value.0 == option);
        blades.iter().filter(has).count()
    };
    let share = 0.376 * 31.0 / 101.0;
    assert!(is_about(with(STRENGTH), blades.len(), share));
    assert!(is_about(with(DURABILITY), blades.len(), share));
    let immortal = IMMORTAL.map(with);
    let all = immortal.iter().sum();
    assert!(is_about(all, blades.len(), share));
    for (count, share) in immortal.into_iter().zip([0.3, 0.3, 0.3, 0.1]) {
        assert!((count as f32 / all as f32 - share).abs() < 0.05, "{count}");
    }
    let options = data.magic_options();
    for blade in &blades {
        let mut names = Vec::from_iter(blade.iter().map(|(id, _)| &options[id].codename));
        names.sort();
        names.dedup();
        assert_eq!(names.len(), blade.len(), "{blade:?}");
        let fits = |(id, amount): &(u32, u16)| options[id].amounts().contains(amount);
        assert!(blade.iter().all(fits), "{blade:?}");
    }
}

/// How much of its 100 durability is left of a piece and how much it can have at most,
/// without what its blue values give.
fn durability(item: &Item, data: &RefData) -> (u32, u32) {
    let raised = values(item).into_iter().find(|(id, _)| *id == DURABILITY);
    let raised = raised.map_or(0, |(_, percent)| u32::from(percent));
    (left(item, data), most(item, data) - raised)
}

#[test]
fn a_piece_falls_with_the_durability_of_its_kind() {
    let (data, items) = of_titans();
    let raised = |item: &&Item| values(item).iter().any(|value| value.0 == DURABILITY);
    assert!(items.iter().any(|item| raised(&item)));
    let whole = |item| durability(item, &data) == (100, 100);
    assert!(items.iter().all(whole));
}

/// The pieces of equipment that fall before the rounds of a unique by `tables`: those
/// that nobody can repair, and the others.
fn of_uniques(tables: &[(&str, &str)]) -> (RefData, Vec<Item>, Vec<Item>) {
    let equip = only(8, "0.0000001", 36);
    let equip = ("refdropclasssel_equip.tsv", equip.as_str());
    let data = with_options("3", &[&[equip], tables].concat());
    let pieces = items(&data, 1000).into_iter();
    let pieces = pieces.filter(|item| item.ref_id == BLADE);
    let (unrepairable, others) = pieces.partition(|item| {
        let last = values(item).pop();
        last == Some((NOT_REPARABLE, 0))
    });
    (data, unrepairable, others)
}

/// Five to eight times such a piece falls if it has blue values, and up to twice another.
/// It lasts five times as long. Of 100, 410 percent are 409, as in the original.
#[test]
fn nobody_can_repair_the_first_pieces_of_a_unique() {
    let (data, unrepairable, others) = of_uniques(&[]);
    assert!(unrepairable.len().abs_diff(6500 * 31 / 101) < 200);
    assert!(others.len().abs_diff(1000 * 31 / 101) < 60);
    let lasts = |item| {
        let (left, most) = durability(item, &data);
        left.abs_diff(500) <= 1 && most.abs_diff(500) <= 1
    };
    assert!(unrepairable.iter().all(lasts));
}

/// Of a monster with numbers of its own they fall if it has a row for that.
#[test]
fn a_monster_may_have_its_own_pieces_that_nobody_can_repair() {
    let pieces = "7551\t3\t2\t0\t3\t3\t\t\t\n";
    let row = format!("{pieces}7551\t3\t4\t0\t65\t100\t0\t\t\n");
    for (rows, with_the_row) in [(pieces, false), (&row, true)] {
        let table = ("refcustomizingreserveditemdropformonster.tsv", rows);
        let (_, unrepairable, others) = of_uniques(&[table]);
        let (these, none) = match with_the_row {
            true => (unrepairable, others),
            false => (others, unrepairable),
        };
        assert!(these.len().abs_diff(3000 * 31 / 101) < 120, "{rows}");
        assert_eq!(none.len(), 0, "{rows}");
    }
}
