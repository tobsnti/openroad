//! What comes of a magic stone, and what keeps it from its item. No capture has one, so
//! all of this is the original's [F OpenVSRO, 3fd41c714], but for the stones whose value
//! this server does not reckon with yet, which are refused.

use packets::agent::alchemy::{AlchemyStoneRequest, ALCHEMY_TYPE_MAGIC_STONE};

use super::*;
use crate::blue::tests::{blue, with_more_rows, with_rows};

/// The stone for STR of the first degree, that of the second, one for MP, which no
/// weapon has, and one for what only a devil's spirit has.
const STR: u32 = 6679;
const STR_2: u32 = 6680;
const MP: u32 = 6775;
const UMDU: u32 = 24416;
/// Made up: stones for STR that always take, and as seldom as there is.
const SURE: u32 = 1;
const UNSURE: u32 = 2;

/// The ids of STR for the first and the second degree and of INT.
const OF_STR: u32 = 11;
const OF_STR_2: u32 = 12;
const OF_INT: u32 = 5;

/// The row for that stone in the user's `magicoption.txt`, for [`with_more_rows`].
const OF_A_SPIRIT: &str =
    "353 MATTR_NASRUN_UMDU 1 1 umdu 131076 393224 655360 avatar_special_armlet";

/// The stones in the user's itemdata, for [`with_stones`].
const STONES: &str = "
    6679  1  1 MATTR_STR               50
    6680  1  2 MATTR_STR               50
    6775  1  1 MATTR_MP                50
    24416 7  1 MATTR_NASRUN_UMDU       100
    1     7  1 MATTR_STR               100
    2     1  1 MATTR_STR               0
";

fn refdata() -> RefData {
    let refdata = with_more_rows(with_rows(super::refdata()), OF_A_SPIRIT);
    with_stones(refdata, STONES)
}

fn scene(bag: &[Item]) -> Scene {
    scene_of(refdata(), bag)
}

fn stone(slots: Vec<u8>) -> AlchemyStoneRequest {
    AlchemyStoneRequest::Fuse {
        stone_type: ALCHEMY_TYPE_MAGIC_STONE,
        slots,
    }
}

/// What `stone` made of the blue values of `blade`, or what her client was told instead.
pub(super) fn used(
    scene: &mut Scene,
    blade: Item,
    stone_: u32,
) -> Result<Vec<(u32, u16)>, Vec<u8>> {
    run(scene, &[blade, item(14, stone_, 1)], stone);
    let told = told(scene);
    let bag = &scene.character(A).bag;
    let gone = (0xB034, vec![1, 15, 14, 4]);
    let took = told[0].1.starts_with(&[1, 2, 1]);
    let is_used_up = bag.len() == 1;
    assert_eq!(told.contains(&gone), is_used_up);
    assert_eq!(told[0].0, 0xB151);
    let blue = |item: &Item| item.blue.iter().map(|v| (v.option, v.amount)).collect();
    let (now, before): (Vec<_>, Vec<_>) = (blue(&bag[0]), blue(&blade));
    if took {
        assert!(is_used_up);
        return Ok(now);
    }
    assert_eq!(now, before);
    let failed = told[0].1 == [2, 0x23, 0x54];
    assert_eq!(is_used_up, failed);
    Err(told[0].1.clone())
}

#[test]
fn a_stone_gives_a_blue_value() {
    let mut scene = scene(&[item(13, BLADE, 1), item(14, SURE, 2)]);
    scene.play("A> 7151 02 04 02 0D 0E");
    steps(&mut scene.world, 120);
    let left = scene.held();
    let amount = left[A].0[0].blue.iter().next().expect("it took").amount;
    assert!((1..=3).contains(&amount), "{amount}");
    let expected = blue(13, BLADE, &[(OF_STR, amount)]);
    assert_eq!(unnumbered(&left[A].0), [expected, item(14, SURE, 1)]);
    let told = format!(
        "
        A< 3040 0E 08 0100
        A< B151 01 02 01 0D 00000000 6B000000 00 0000000000000000 45000000 01 0B000000 0{amount}000000 0100 0200
        "
    );
    scene.told(&told, "a stone that took");

    // The store has it all too.
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

/// Each amount comes as often as the others. An item has no blue value twice: another
/// stone gives another amount of it, better or worse, in its place.
#[test]
fn another_stone_gives_another_amount() {
    let mut scene = scene(&[]);
    let blade = blue(13, BLADE, &[(OF_STR_2, 4), (OF_INT, 2)]);
    let mut times = BTreeMap::new();
    for _ in 0..300 {
        let now = used(&mut scene, blade, SURE).unwrap();
        assert_eq!((now[0].0, &now[1..]), (OF_STR_2, &[(OF_INT, 2)][..]));
        *times.entry(now[0].1).or_insert(0) += 1;
    }
    let (amounts, times): (Vec<_>, Vec<i32>) = times.into_iter().unzip();
    assert_eq!(amounts, [1, 2, 3]);
    assert!(times.iter().all(|n| (70..=130).contains(n)), "{times:?}");
}

/// The chance is five in a hundred at least, and one more by the original.
#[test]
fn a_stone_that_does_not_take_is_all_that_is_lost() {
    let mut scene = scene(&[]);
    let mut use_one = |_| used(&mut scene, item(13, BLADE, 1), UNSURE).is_err();
    let failures = (0..100).filter(|n| use_one(*n)).count();
    assert!((88..=98).contains(&failures), "{failures}");
}

/// A stone that takes is still not used up if it does not go with the item: it is for
/// another degree or another kind, or there is no room. What the item lost for good of
/// its durability takes room too.
#[test]
fn what_does_not_go_with_the_item() {
    let mut scene = scene(&[]);
    let mut refused = |blade, stone, code: u16| {
        let [low, high] = code.to_le_bytes();
        let told = (0..50).map(|_| used(&mut scene, blade, stone).unwrap_err());
        let told: BTreeSet<Vec<u8>> = told.collect();
        let failed = vec![2, 0x23, 0x54];
        assert_eq!(told, BTreeSet::from([vec![2, low, high], failed]));
    };
    let blade = item(13, BLADE, 1);
    refused(blade, STR_2, 0x540F);
    refused(blade, MP, 0x5409);
    let eight: Vec<(u32, u16)> = (1000..1008).map(|option| (option, 1)).collect();
    let nine = [&eight[..], &[(OF_INT, 1)]].concat();
    refused(blue(13, BLADE, &nine), STR, 2);
    let cut = Item {
        max_durability_cut: 40,
        ..blue(13, BLADE, &eight)
    };
    refused(cut, STR, 2);

    let whole = blue(13, BLADE, &eight);
    assert_eq!(used(&mut scene, whole, SURE).unwrap().len(), 9);
    let nine = blue(13, BLADE, &[&eight[..], &[(OF_STR, 1)]].concat());
    assert_eq!(used(&mut scene, nine, SURE).unwrap().len(), 9);
}

/// Nothing here reckons with that value of a devil's spirit, so the stone for it is refused
/// as one for nothing.
#[test]
fn a_stone_whose_value_does_not_count_is_kept() {
    let mut scene = scene(&[]);
    let blade = item(13, BLADE, 1);
    assert_eq!(used(&mut scene, blade, UMDU), Err(vec![2, 0x10, 0x54]));
    run(&mut scene, &[blade], stone);
    assert_eq!(told(&mut scene), [(0xB151, vec![2, 0x07, 0x54])]);
}
