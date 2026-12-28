//! What a stone with a plus changes besides the value it is for. No capture has one, so
//! all of this is the original's [F OpenVSRO, e404152d5].

use super::stones::{best_blade, stone, MAGIC_STONE, SURE};
use super::*;
use crate::blue::tests::{blue, with_more_rows, with_rows};
use crate::features::alchemy::assimilation::{assimilate, new_stone};

const STR: u32 = 11;
const IMMORTAL: u32 = 47;
const REINFORCEMENT: u32 = 234;

fn refdata() -> RefData {
    let refdata = with_rows(super::stones::refdata());
    with_more_rows(refdata, "234 MATTR_REPAIR 1 0 rep 65538 0 0 weapon")
}

/// Seven white values, three blue ones and what it lost for good of its durability. No
/// stone gives so much strength.
fn blade() -> Item {
    Item {
        max_durability_cut: 10,
        blue: blue(13, BLADE, &[(STR, 9), (IMMORTAL, 1), (REINFORCEMENT, 1)]).blue,
        ..best_blade()
    }
}

/// The places of `before` that are others `now`: the white values, then the blue ones.
fn changed(before: &Item, now: &Item) -> Vec<usize> {
    let rolls = before.variance ^ now.variance;
    let whites = (0..7).filter(|place| rolls >> (5 * place) & 31 > 0);
    let blue = before.blue.iter().zip(now.blue.iter()).enumerate();
    let blue = blue.filter(|(_, (before, now))| before != now);
    whites.chain(blue.map(|(at, _)| 7 + at)).collect()
}

/// Each of the eleven places is as likely as the others. The attack stays with a stone
/// that is for it, and three stay with each: what counts how often it helps, the
/// reinforcement, and what the blade lost for good.
#[test]
fn a_plus_changes_one_place_more() {
    let refdata = refdata();
    let row = |ref_id| refdata.item(ref_id).unwrap();
    let mut dice = fastrand::Rng::with_seed(1);
    let mut times = |stone, plus| {
        let mut times = BTreeMap::new();
        for _ in 0..1111 {
            let now = assimilate(blade(), row(BLADE), row(stone), plus, &refdata, &mut dice);
            *times.entry(changed(&blade(), &now)).or_insert(0) += 1;
        }
        times.into_iter().unzip::<_, i32, Vec<_>, Vec<_>>()
    };
    let near = |times: &[i32], expected: i32| {
        let mut times = times.iter();
        times.all(|times| (times - expected).pow(2) <= 16 * expected)
    };
    let nothing_and = |places: &[usize]| -> Vec<Vec<usize>> {
        let places = places.iter().map(|place| vec![*place]);
        [vec![]].into_iter().chain(places).collect()
    };
    let (places, by_attack) = times(SURE, 100);
    assert_eq!(places, nothing_and(&[0, 1, 2, 3, 5, 6, 7]));
    assert!(near(&by_attack[1..], 100), "{by_attack:?}");
    let (places, by_magic) = times(MAGIC_STONE, 100);
    assert_eq!(places, nothing_and(&[0, 1, 2, 3, 4, 5, 6, 7]));
    assert!(near(&by_magic[1..], 100), "{by_magic:?}");
    let (_, seldom) = times(SURE, 30);
    assert!(near(&seldom[..1], 1111 - 210), "{seldom:?}");
    assert_eq!(times(SURE, 0).0, nothing_and(&[]));
}

/// The client is told once, of the blade as it is after both.
#[test]
fn the_plus_is_that_of_the_stone_itself() {
    let mut scene = scene_of(refdata(), &[]);
    let mut others = |plus| {
        let mut others = BTreeSet::new();
        for _ in 0..30 {
            let sure = Item {
                plus,
                ..item(14, SURE, 1)
            };
            run(&mut scene, &[blade(), sure], stone);
            let told: Vec<_> = told(&mut scene).iter().map(|(opcode, _)| *opcode).collect();
            assert_eq!(told, [0xB151, 0xB034]);
            others.extend(changed(&blade(), &scene.character(A).bag[0]));
        }
        others
    };
    assert_eq!(others(0), BTreeSet::from([4]));
    assert!(others(100).len() > 2);
}

/// Rows of the user's itemdata: the ref, the type ids, and `Param2` and `Param3`. The
/// last one, a potion, is made as stones are.
#[test]
fn a_new_stone_has_a_plus_of_its_row() {
    let columns = [1, 9, 10, 11, 12, 120, 122];
    let rows = "
        6679  3 3 11 1  169090560 86179840
        6895  3 3 11 2  169090560 86179840
        6847  3 3 11 7  0 0
        23997 3 3 11 1  0 0
        7097  3 3 13 1  -1 -1
    ";
    let refdata = with_items(RefData::default(), rows, &columns, &[]);
    let mut dice = fastrand::Rng::with_seed(1);
    let mut pluses = |ref_id, params: &[usize]| {
        let stones = (0..200).map(|_| new_stone(ref_id, params, &refdata, &mut dice));
        let pluses: BTreeSet<u8> = stones.map(|stone| stone.plus).collect();
        Vec::from_iter(pluses)
    };
    for stone in [6679, 6895] {
        assert_eq!(pluses(stone, &[2]), [10, 20, 30]);
        assert_eq!(pluses(stone, &[2, 3]), [5, 10, 20, 30, 35]);
    }
    for other in [6847, 23997, 7097] {
        assert_eq!(pluses(other, &[2, 3]), [0]);
    }
}
