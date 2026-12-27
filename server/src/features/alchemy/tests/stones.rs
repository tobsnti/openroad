//! What comes of an attribute stone, and what keeps it from running. No capture
//! has one, so all of this is the original's [F OpenVSRO, 3fd41c714].

use packets::agent::alchemy::{AlchemyStoneRequest, ALCHEMY_TYPE_ATTRIBUTE_STONE};
use sro_textdata::itemdata::{with_roll, HIGHEST_ROLL};

use super::*;
use crate::features::alchemy::stone::new_roll;

/// The stone for the attack of a weapon of the first degree, and that of the
/// second.
const ATTACK: u32 = 6895;
const ATTACK_2: u32 = 6896;
/// For the defence of a garment or a shield.
const DEFENCE: u32 = 6967;
const MAGIC_STONE: u32 = 6691;
/// Made up: they always take, and as seldom as there is.
const SURE: u32 = 1;
const UNSURE: u32 = 2;

/// The place of the attack among the rolls of a weapon.
const OF_THE_ATTACK: usize = 4;

/// The stones in the user's itemdata: ref, `TypeID4`, and of `Param1`, the text by
/// it and `Param4` the degree, the white value and the chance.
const STONES: &str = "
    6895  2  1 NATTR_PA   50
    6896  2  2 NATTR_PA   50
    6967  2  1 NATTR_PD   50
    6691  1  1 MATTR_INT  50
    1     2  1 NATTR_PA   100
    2     2  1 NATTR_PA   0
";

fn refdata() -> RefData {
    let rows = STONES.trim().lines().map(|line| {
        let columns = [1, 12, 118, 119, 124];
        let values = columns.into_iter().zip(line.split_whitespace());
        let kind = [(9, "3"), (10, "3"), (11, "11")];
        row(161, &values.chain(kind).collect::<Vec<_>>())
    });
    let mut refdata = super::refdata();
    let rows: Vec<String> = rows.collect();
    refdata.add_items(&rows.join("\n")).unwrap();
    refdata
}

fn scene(bag: &[Item]) -> Scene {
    let ada = with_bag("Ada", 0, 0..0, bag);
    let (world, who) = shard(refdata(), |_| {}, vec![ada]);
    Scene { world, who }
}

/// The request to use the stone in the second slot of the bag on the blade in the
/// first.
const USE: &str = "A> 7151 02 05 02 0D 0E";

fn stone(slots: Vec<u8>) -> AlchemyStoneRequest {
    AlchemyStoneRequest::Fuse {
        stone_type: ALCHEMY_TYPE_ATTRIBUTE_STONE,
        slots,
    }
}

/// A blade all of whose white values are the best they can be.
fn best_blade() -> Item {
    Item {
        variance: (0..7).fold(0, |rolls, place| with_roll(rolls, place, HIGHEST_ROLL)),
        ..item(13, BLADE, 1)
    }
}

/// The attack gets another roll, a worse one as well, and nothing else changes.
#[test]
fn a_stone_rolls_one_white_value_anew() {
    let mut scene = scene(&[best_blade(), item(14, SURE, 2)]);
    scene.play(USE);
    steps(&mut scene.world, 120);
    let left = scene.held();
    let [blade, _] = left[A].0[..] else {
        panic!("{left:?}")
    };
    let roll = (blade.variance >> (5 * OF_THE_ATTACK)) as u8 & HIGHEST_ROLL;
    assert!([0, 7, 13, 19, 25].contains(&roll), "{roll}");
    let expected = Item {
        variance: with_roll(best_blade().variance, OF_THE_ATTACK, roll),
        ..best_blade()
    };
    assert_eq!(unnumbered(&left[A].0), [expected, item(14, SURE, 1)]);
    let variance: String = blade
        .variance
        .to_le_bytes()
        .map(|b| format!("{b:02X}"))
        .concat();
    let told = format!(
        "
        A< 3040 0E 08 0100
        A< B151 01 02 01 0D 00000000 6B000000 00 {variance} 54000000 00 0100 0200
        "
    );
    scene.told(&told, "a stone that took");

    // The store has it all too.
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

#[test]
fn a_stone_that_does_not_take_is_all_that_is_lost() {
    let mut scene = scene(&[]);
    let mut failures = 0;
    for _ in 0..100 {
        run(&mut scene, &[best_blade(), item(14, UNSURE, 1)], stone);
        let told = told(&mut scene);
        let gone = (0xB034, vec![1, 15, 14, 4]);
        if told == [(0xB151, vec![2, 0x23, 0x54]), gone.clone()] {
            assert_eq!(unnumbered(&scene.character(A).bag), [best_blade()]);
            failures += 1;
        } else {
            assert_eq!(told.last(), Some(&gone));
        }
    }
    // The chance is five in a hundred at least, and one more by the original.
    assert!((88..=98).contains(&failures), "{failures}");
}

/// The lowest of four draws counts, of five for a sealed item: most stones leave
/// the least there is, and one in 1296 the best.
#[test]
fn a_good_roll_is_rare() {
    let mut dice = fastrand::Rng::with_seed(1);
    let mut times = |sealed| {
        let mut times = BTreeMap::new();
        for _ in 0..12_960 {
            *times.entry(new_roll(&mut dice, sealed)).or_insert(0) += 1;
        }
        times.into_iter().unzip::<u8, i32, Vec<_>, Vec<_>>()
    };
    let near = |times: &[i32], expected: &[i32]| {
        let mut pairs = times.iter().zip(expected);
        pairs.all(|(times, expected)| (times - expected).pow(2) <= 16 * expected)
    };
    let (rolls, plain) = times(false);
    assert_eq!(rolls, [0, 7, 13, 19, 25, 31]);
    assert!(near(&plain, &[6710, 3690, 1750, 650, 150, 10]), "{plain:?}");
    let (_, sealed) = times(true);
    assert!(near(&sealed, &[7752, 3502, 1302, 352, 52, 2]), "{sealed:?}");
}

/// A plus does not keep a stone from an item, as it does an elixir.
#[test]
fn what_is_refused_at_once() {
    let mut scene = scene(&[
        item(13, BLADE, 1),
        item(14, ATTACK, 1),
        item(15, ATTACK, 1),
        item(16, ELIXIR, 1),
        item(17, MAGIC_STONE, 1),
        Item {
            plus: 250,
            ..item(18, BLADE, 1)
        },
    ]);
    for (slots, code) in [
        ("00", "1354"),
        ("01 0C", "1454"),
        ("01 14", "0300"),
        ("02 0E 0D", "0854"),
        ("02 0D 10", "1054"),
        ("02 0D 11", "1054"),
        ("03 0D 0E 0F", "1254"),
    ] {
        scene.play(&format!("A> 7151 02 05 {slots}\nA< B151 02 {code}"));
    }
    // An elixir takes no stone, a magic stone has nothing to change yet, and there
    // is no other kind.
    scene.play(
        "
        A> 7150 02 03 02 0D 0E
        A< B150 02 1054
        A> 7151 02 04 02 0D 11
        A< B151 02 1054
        A> 7151 02 06 02 0D 0E
        A> 7151 02 05 02 12 0E
        ",
    );
}

/// If the stone is not for this item, nothing is used up.
#[test]
fn what_is_refused_when_it_runs() {
    let mut scene = scene(&[]);
    let blade = item(13, BLADE, 1);
    for (bag, code) in [
        (vec![blade], 0x5407_u16),
        (vec![blade, item(14, ATTACK_2, 1)], 0x5421),
        (vec![blade, item(14, DEFENCE, 1)], 0x5421),
    ] {
        let [low, high] = code.to_le_bytes();
        run(&mut scene, &bag, stone);
        assert_eq!(told(&mut scene), [(0xB151, vec![2, low, high])]);
        assert_eq!(unnumbered(&scene.character(A).bag), bag);
    }
}

/// Who is at work with a stone can no more begin with an elixir than the other way
/// round, and each request is answered on its own opcode.
#[test]
fn a_stone_waits_like_an_elixir() {
    let mut scene = scene(&[item(13, BLADE, 1), item(14, SURE, 2), item(15, ELIXIR, 1)]);
    let held = scene.held();
    scene.play(USE);
    scene.play("A> 7150 02 03 02 0D 0F\nA< B150 02 1254");
    steps(&mut scene.world, 120);
    scene.told("", "both");

    scene.play(USE);
    scene.play("A> 7151 01\nA< B151 01 01");
    steps(&mut scene.world, 120);
    scene.told("", "a dropped stone");

    let uid = scene.who[A].1;
    scene.play(USE);
    scene.world.act(|world| assert!(kill(world, uid)));
    assert!(told(&mut scene).contains(&(0xB151, vec![1, 1])));
    steps(&mut scene.world, 120);
    assert_eq!(scene.held(), held);
}
