//! What the blue values that help in alchemy do, how often, and what a stone adds to
//! them. No capture has one, so all of this is the original's [F OpenVSRO, e404152d5].

use super::magic::used;
use super::*;
use crate::blue::tests::{blue, with_more_rows, with_rows};
use crate::features::alchemy::assimilation::assimilate;

const IMMORTAL: u32 = 47;
const STEADY: u32 = 53;
const LUCKY: u32 = 59;
const ASTRAL: u32 = 212;
const APE: u32 = 377;
const REPAIR: u32 = 234;
/// The luck of a set, which no stone gives.
const LUCK_SET: u32 = 363;

/// The stones for them.
const IMMORTAL_STONE: u32 = 6847;
const STEADY_STONE: u32 = 6859;
const LUCKY_STONE: u32 = 6871;
const ASTRAL_STONE: u32 = 6883;
const APE_STONE: u32 = 24999;
const REPAIR_STONE: u32 = 19717;

/// Their rows in the user's itemdata, for [`with_stones`]. The last is for the eighth
/// degree there.
const STONES: &str = "
    6847  7 1 MATTR_ATHANASIA 100
    6859  7 1 MATTR_SOLID     100
    6871  7 1 MATTR_LUCK      100
    6883  7 1 MATTR_ASTRAL    100
    24999 7 1 MATTR_APE       100
    19717 7 1 MATTR_REPAIR    100
";

/// Rows of the user's `magicoption.txt`, for [`with_more_rows`].
const ROWS: &str = "
    53  MATTR_SOLID  1 0,3 soli 65538 196612 327686 weapon armor shield
    59  MATTR_LUCK   1 0,3 luck 65538 196612 327686 weapon armor shield accessory
    212 MATTR_ASTRAL 1 0,3 astr 65538 196612 327686 weapon armor shield accessory
    377 MATTR_APE    1 1   ape  65538 196612 327686 weapon armor shield accessory
    234 MATTR_REPAIR 1 0   rep  65538 196612 327686 weapon armor shield
    363 MATTR_LUCK_SET 10 1 luck 65538 196612 327686 armor
";

fn refdata() -> RefData {
    with_more_rows(with_rows(super::refdata()), ROWS)
}

type Values = Vec<(u32, u16)>;

fn values(item: &Item) -> Values {
    let values = item.blue.iter();
    values.map(|value| (value.option, value.amount)).collect()
}

/// All that a fuse can leave of a blade with this plus and these values: its plus,
/// whether it lost durability, and its values. `None` if it is gone.
fn outcomes(plus: u8, had: &[(u32, u16)]) -> BTreeSet<Option<(u8, bool, Values)>> {
    let mut scene = scene_of(refdata(), &[]);
    let blade = Item {
        plus,
        ..blue(13, BLADE, had)
    };
    let mut outcome = |_| {
        let left = fused(&mut scene, blade, ELIXIR)?;
        Some((left.plus, left.max_durability_cut > 0, values(&left)))
    };
    (0..150).map(&mut outcome).collect()
}

/// Half of the failures on +5 would destroy the blade and the other half weaken it. Each
/// value helps against its own loss only, and with the last time it is gone.
#[test]
fn a_loss_is_spared_as_often_as_the_blade_can() {
    let immortal = outcomes(5, &[(IMMORTAL, 2)]);
    let expected = [
        Some((0, false, vec![(IMMORTAL, 1)])),
        Some((0, true, vec![(IMMORTAL, 2)])),
        Some((6, false, vec![(IMMORTAL, 2)])),
    ];
    assert_eq!(immortal, BTreeSet::from(expected));

    let steady = outcomes(5, &[(STEADY, 1)]);
    let expected = [
        None,
        Some((0, false, vec![])),
        Some((6, false, vec![(STEADY, 1)])),
    ];
    assert_eq!(steady, BTreeSet::from(expected));
}

/// It takes one time of each if a failure would destroy the blade and take its plus.
#[test]
fn a_spared_blade_can_keep_some_of_its_plus() {
    let both = outcomes(7, &[(IMMORTAL, 1), (ASTRAL, 3), (STEADY, 2)]);
    let expected = [
        Some((4, false, vec![(ASTRAL, 2), (STEADY, 2)])),
        Some((4, false, vec![(IMMORTAL, 1), (ASTRAL, 2), (STEADY, 1)])),
        Some((8, false, vec![(IMMORTAL, 1), (ASTRAL, 3), (STEADY, 2)])),
    ];
    assert_eq!(both, BTreeSet::from(expected));

    let on_four = outcomes(4, &[(ASTRAL, 2)]);
    let expected = [
        Some((4, false, vec![(ASTRAL, 1)])),
        Some((5, false, vec![(ASTRAL, 2)])),
    ];
    assert_eq!(on_four, BTreeSet::from(expected));
    // Less than it would leave is lost as ever, and none is used up.
    let below = outcomes(3, &[(ASTRAL, 2)]);
    let expected = [
        Some((0, false, vec![(ASTRAL, 2)])),
        Some((4, false, vec![(ASTRAL, 2)])),
    ];
    assert_eq!(below, BTreeSet::from(expected));
}

/// Luck is used up by each fuse that is not sure without it, if it succeeds as well.
#[test]
fn luck_is_used_up_whatever_comes_of_the_fuse() {
    let expected = [
        Some((0, false, vec![(LUCKY, 1)])),
        Some((1, false, vec![(LUCKY, 1)])),
    ];
    assert_eq!(outcomes(0, &[(LUCKY, 2)]), BTreeSet::from(expected));

    let mut scene = scene_of(refdata(), &[]);
    let blade = blue(13, BLADE, &[(LUCKY, 2)]);
    let bag = [blade, item(14, ELIXIR, 1), item(15, POWDER, 1)];
    run(&mut scene, &bag, elixir);
    let sure = &scene.character(A).bag[0];
    assert_eq!((sure.plus, values(sure)), (1, vec![(LUCKY, 2)]));
}

/// What `stone` makes of a blade with these values, or what it is refused with.
fn after(had: &[(u32, u16)], stone: u32) -> Result<Values, u16> {
    let mut scene = scene_of(with_stones(refdata(), STONES), &[]);
    let told = |told: Vec<u8>| u16::from_le_bytes([told[1], told[2]]);
    used(&mut scene, blue(13, BLADE, had), stone).map_err(told)
}

/// The item may have had it when it fell, or from a set.
#[test]
fn a_stone_adds_one_time_up_to_six() {
    for (stone, option) in [
        (IMMORTAL_STONE, IMMORTAL),
        (STEADY_STONE, STEADY),
        (LUCKY_STONE, LUCKY),
        (APE_STONE, APE),
    ] {
        assert_eq!(after(&[], stone), Ok(vec![(option, 1)]));
        let more = after(&[(option, 5), (ASTRAL, 1)], stone);
        assert_eq!(more, Ok(vec![(option, 6), (ASTRAL, 1)]));
        assert_eq!(after(&[(option, 6)], stone), Err(0x5422));
    }
    let of_a_set = after(&[(LUCK_SET, 2)], LUCKY_STONE);
    assert_eq!(of_a_set, Ok(vec![(LUCK_SET, 3)]));
}

/// Each needs one more time of "Immortal" than there is of "Astral".
#[test]
fn a_stone_for_astral_needs_immortal() {
    assert_eq!(after(&[], ASTRAL_STONE), Err(0x5424));
    let as_many = [(IMMORTAL, 2), (ASTRAL, 2)];
    assert_eq!(after(&as_many, ASTRAL_STONE), Err(0x5424));
    let one_more = [(ASTRAL, 1), (IMMORTAL, 2)];
    let expected = vec![(ASTRAL, 2), (IMMORTAL, 2)];
    assert_eq!(after(&one_more, ASTRAL_STONE), Ok(expected));
}

#[test]
fn only_an_honor_item_takes_a_stone_for_repairs() {
    assert_eq!(after(&[], REPAIR_STONE), Err(0x5425));
    let more = after(&[(REPAIR, 6)], REPAIR_STONE);
    assert_eq!(more, Ok(vec![(REPAIR, 7)]));
    assert_eq!(after(&[(REPAIR, 7)], REPAIR_STONE), Err(0x5422));
}

/// A stone changes no other value while this one is there, and only a stone that would
/// have done so uses it up.
#[test]
fn the_other_values_stay_as_they_are() {
    let refdata = with_stones(refdata(), "1 1 1 MATTR_STR 100");
    let row = |ref_id| refdata.item(ref_id).unwrap();
    let mut dice = fastrand::Rng::with_seed(1);
    let mut after = |amount, plus| {
        let blade = blue(13, BLADE, &[(APE, amount), (IMMORTAL, 1)]);
        let now = assimilate(blade, row(BLADE), row(1), plus, &refdata, &mut dice);
        assert_eq!(now.variance, blade.variance);
        values(&now)
    };
    for _ in 0..50 {
        assert_eq!(after(2, 101), [(APE, 1), (IMMORTAL, 1)]);
        assert_eq!(after(1, 101), [(IMMORTAL, 1)]);
        assert_eq!(after(1, 0), [(APE, 1), (IMMORTAL, 1)]);
    }
}
