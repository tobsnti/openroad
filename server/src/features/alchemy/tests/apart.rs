//! What comes of equipment that is taken apart, and what keeps it in one piece. No
//! capture has one, so all of this is the original's [F OpenVSRO, e404152d5].

use packets::agent::alchemy::AlchemyDismantleRequest;

use super::*;
use crate::blue::tests::{blue, with_more_rows};
use crate::features::alchemy::apart::made;

const RONDO: u32 = 7492;
/// A rare one of the eighth degree.
const DAGGER: u32 = 11244;
const BANNER: u32 = 5893;
/// Stones of the eighth degree.
const ATTACK: u32 = 6902;
const DEFENCE: u32 = 6974;
const STRENGTH: u32 = 6686;

/// Rows of the user's itemdata: the ref, the code name, the type ids, the price, the
/// most in one slot, the class and, of a stone, `Param2` and `Param3`.
const THINGS: &str = "
    4      ITEM_ETC_HP_POTION_01               3 3 1 1    60       50    0
    107    ITEM_CH_BLADE_01_A                  3 1 6 3    890      1     1
    11244  ITEM_EU_DAGGER_08_C_RARE            3 1 6 13   5185000  1     24
    5893   ITEM_ETC_E051021_BLUEDRAGON_BUNTING 3 1 13 4   0        1     1
    8986   ITEM_COS_T_SUIT                     3 1 7 1    0        1     1
    24405  ITEM_MALL_NASRUN                    3 1 14 1   0        1     1
    3679   ITEM_ETC_ARCHEMY_REINFORCE_RECIPE   3 3 10 1   0        50    1
    6247   ITEM_ETC_ARCHEMY_ELEMENT_EARTH_01   3 3 11 5   75       5000  1
    6259   ITEM_ETC_ARCHEMY_ELEMENT_WATER_01   3 3 11 5   75       5000  1
    6271   ITEM_ETC_ARCHEMY_ELEMENT_FIRE_01    3 3 11 5   75       5000  1
    6283   ITEM_ETC_ARCHEMY_ELEMENT_WIND_01    3 3 11 5   75       5000  1
    6254   ITEM_ETC_ARCHEMY_ELEMENT_EARTH_08   3 3 11 5   660      5000  8
    6266   ITEM_ETC_ARCHEMY_ELEMENT_WATER_08   3 3 11 5   660      5000  8
    6278   ITEM_ETC_ARCHEMY_ELEMENT_FIRE_08    3 3 11 5   660      5000  8
    6290   ITEM_ETC_ARCHEMY_ELEMENT_WIND_08    3 3 11 5   660      5000  8
    6686   ITEM_ETC_ARCHEMY_MAGICSTONE_STR_08  3 3 11 1   285510   50    8  169090560 86179840
    6902   ITEM_ETC_ARCHEMY_ATTRSTONE_PA_08    3 3 11 2   271920   50    8  169090560 86179840
    6974   ITEM_ETC_ARCHEMY_ATTRSTONE_PD_08    3 3 11 2   271920   50    8  169090560 86179840
    7492   ITEM_ETC_ARCHEMY_RONDO_02           3 3 11 6   400      5000  1
";

/// Three attribute stones in four are for the attack.
const STONES: &str = "1\t6902\t3\t100\t8\t1\n1\t6974\t1\t100\t8\t1\n1\t6686\t1\t100\t8\t1\n";

/// The one that keeps everybody from repairing the item, and the one shown as a
/// reinforcement.
const UNREPAIRABLE: u32 = 65;
const REINFORCEMENT: u32 = 234;
const STR: u32 = 11;

fn things() -> RefData {
    let columns = [1, 2, 9, 10, 11, 12, 26, 57, 61, 120, 122];
    let mut refdata = with_items(RefData::default(), THINGS, &columns, &[(158, "9")]);
    let stones = |file: &str| match file {
        "refdropitemassign.tsv" => STONES,
        _ => "",
    };
    refdata.add_drops(stones).unwrap();
    with_more_rows(
        refdata,
        "
        11  MATTR_STR            1 1 str  65538 196608 0 weapon
        65  MATTR_NOT_REPARABLE  1 1 nrep 6     400    0 weapon
        234 MATTR_REPAIR         1 1 rep  1     0      0 weapon
        ",
    )
}

fn dagger(slot: u8, plus: u8) -> Item {
    Item {
        plus,
        ..item(slot, DAGGER, 1)
    }
}

/// Ada has `bag` and asks to take apart what lies in `slots`: what she is told.
fn take_apart(scene: &mut Scene, bag: &[Item], slots: &[u8]) -> Vec<(u16, Vec<u8>)> {
    run(scene, bag, |_| AlchemyDismantleRequest::new(slots.to_vec()));
    told(scene)
}

/// What came of `piece`, once for each of 600 seeds.
fn all_made(refdata: &RefData, piece: Item) -> Vec<Vec<Item>> {
    let row = refdata.item(piece.ref_id).unwrap();
    let mut dice = (0..600).map(fastrand::Rng::with_seed);
    let made = dice
        .by_ref()
        .map(|mut dice| made(&piece, row, refdata, &mut dice));
    made.map(Option::unwrap).collect()
}

/// It becomes elements, which the client is told of as they lie in the bag; then the
/// rondo and the blade are gone, and the answer comes last. The store has it all too.
#[test]
fn a_blade_becomes_elements() {
    let mut scene = scene_of(things(), &[]);
    let bag = [item(13, BLADE, 1), item(14, RONDO, 3)];
    let mut told = take_apart(&mut scene, &bag, &[13]);
    let after = told.split_off(4);
    let expected = [
        (0x3040, vec![14, 8, 2, 0]),
        (0xB034, vec![1, 15, 13, 4]),
        (0xB157, vec![1]),
    ];
    assert_eq!(after, expected);

    let left = scene.held();
    let mut lie = BTreeMap::from([(14, (RONDO, 2))]);
    for (opcode, body) in told {
        assert!(opcode == 0xB034 && body.starts_with(&[1, 14]), "{body:?}");
        let (slot, tail) = (body[2], &body[body.len() - 6..]);
        let ref_id = u32::from_le_bytes(tail[..4].try_into().unwrap());
        lie.insert(slot, (ref_id, u16::from_le_bytes([tail[4], tail[5]])));
    }
    let in_bag = left[A].0.iter();
    let in_bag: BTreeMap<_, _> = in_bag.map(|i| (i.slot, (i.ref_id, i.count))).collect();
    assert_eq!(lie, in_bag);

    let mut world = on_store(scene.world.take_store(), things(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

/// Two pairs of different elements of its degree. A part of the price of the
/// equipment buys them, a greater one the more plus it has, and there is one more.
#[test]
fn the_elements_go_by_the_price_and_the_plus() {
    let refdata = things();
    let blade = item(13, BLADE, 1);
    for (plus, first, second) in [(0, 2..=3, 2..=2), (5, 4..=4, 3..=3)] {
        let (mut counts, mut pairs) = ([BTreeSet::new(), BTreeSet::new()], BTreeSet::new());
        for made in all_made(&refdata, Item { plus, ..blade }) {
            let [a, b, c, d] = made[..] else {
                panic!("{made:?}");
            };
            for (at, (one, other)) in [(a, b), (c, d)].into_iter().enumerate() {
                counts[at].extend([one.count, other.count]);
                pairs.insert((one.ref_id, other.ref_id));
            }
        }
        assert_eq!(counts, [first, second].map(BTreeSet::from_iter), "+{plus}");
        assert_eq!(pairs.len(), 12, "+{plus}");
        assert!(pairs.iter().all(|(one, other)| one != other), "+{plus}");
    }
}

/// More than one slot holds comes as several stacks.
#[test]
fn many_elements_are_several_stacks() {
    for made in all_made(&things(), dagger(13, 20)) {
        let elements = made.iter().filter(|item| item.ref_id < STRENGTH);
        let counts: Vec<u16> = elements.map(|item| item.count).collect();
        let [5000, a, 5000, b, c, d] = counts[..] else {
            panic!("{counts:?}");
        };
        assert!([a, b].iter().all(|count| (107..=500).contains(count)));
        assert!([c, d].iter().all(|count| (3929..=4321).contains(count)));
    }
}

/// Dear equipment gives up to two attribute stones, and by its blue values up to two
/// magic stones. What it lost for good of its durability counts as one of them.
#[test]
fn dear_equipment_gives_stones_too() {
    let refdata = things();
    let strong = |values: &[(u32, u16)]| blue(13, DAGGER, values);
    let cut = Item {
        max_durability_cut: 10,
        ..dagger(13, 0)
    };
    let (some, most) = (BTreeSet::from([1, 2]), BTreeSet::from([2]));
    let cases = [
        (dagger(13, 0), BTreeSet::from([0])),
        (cut, some.clone()),
        (strong(&[(STR, 1)]), some.clone()),
        (strong(&[(STR, 1), (STR, 2)]), most),
    ];
    for (piece, magic) in cases {
        let (mut attribute, mut by_blue) = (BTreeSet::new(), BTreeSet::new());
        let (mut attack, mut defence) = (0, 0);
        for made in all_made(&refdata, piece) {
            let count = |ref_id| made.iter().filter(|item| item.ref_id == ref_id).count();
            attribute.insert(count(ATTACK) + count(DEFENCE));
            by_blue.insert(count(STRENGTH));
            attack += count(ATTACK);
            defence += count(DEFENCE);
        }
        assert_eq!((attribute, by_blue), (some.clone(), magic), "{piece:?}");
        let share = attack as f32 / (attack + defence) as f32;
        assert!((0.7..0.8).contains(&share), "{share}");
    }
}

/// The elements have none.
#[test]
fn the_stones_that_come_of_it_have_a_plus() {
    let made = all_made(&things(), blue(13, DAGGER, &[(STR, 1)]));
    let (elements, stones): (Vec<Item>, Vec<Item>) = made
        .into_iter()
        .flatten()
        .partition(|item| item.ref_id < STRENGTH);
    let pluses = |items: Vec<Item>| BTreeSet::from_iter(items.iter().map(|item| item.plus));
    assert_eq!(pluses(elements), BTreeSet::from([0]));
    assert_eq!(pluses(stones), BTreeSet::from([5, 10, 20, 30, 35]));
}

/// A rondo for each 20,000 of the price and one more, from the first stacks.
#[test]
fn the_rondo_comes_from_the_first_stacks() {
    let mut scene = scene_of(things(), &[]);
    let bag = [
        dagger(13, 0),
        item(20, RONDO, 100),
        item(16, RONDO, 100),
        item(14, RONDO, 100),
    ];
    let told = take_apart(&mut scene, &bag, &[13]);
    let expected = [
        (0xB034, vec![1, 15, 14, 4]),
        (0xB034, vec![1, 15, 16, 4]),
        (0x3040, vec![20, 8, 40, 0]),
        (0xB034, vec![1, 15, 13, 4]),
        (0xB157, vec![1]),
    ];
    assert_eq!(told[told.len() - 5..], expected);
}

/// Whoever is refused keeps everything.
#[test]
fn what_keeps_equipment_together() {
    let mut scene = scene_of(things(), &[]);
    let (blade, rondo) = (item(13, BLADE, 1), item(14, RONDO, 1));
    let is = |values: &[(u32, u16)]| blue(13, BLADE, values);
    let nothing: &[u8] = &[];
    let cases = [
        (vec![blade, rondo], nothing, 0x5810),
        (vec![blade, rondo], &[6], 0x5811),
        (vec![blade, rondo], &[112], 0x5811),
        (vec![blade, rondo], &[15], 3),
        (vec![item(13, POTION, 1), rondo], &[13], 0x5806),
        (vec![item(13, TRADER_SUIT, 1), rondo], &[13], 0x5806),
        (vec![item(13, BANNER, 1), rondo], &[13], 0x5816),
        (vec![item(13, NASRUN, 1), rondo], &[13], 0x5817),
        (
            vec![is(&[(STR, 1), (UNREPAIRABLE, 6)]), rondo],
            &[13],
            0x5813,
        ),
        (vec![is(&[(REINFORCEMENT, 1)]), rondo], &[13], 0x5815),
        (vec![blade, rondo, item(15, BLADE, 1)], &[13, 15], 0x5812),
        (vec![blade], &[13], 0x5807),
        (vec![dagger(13, 0), item(14, RONDO, 259)], &[13], 0x5807),
    ];
    for (bag, slots, code) in cases {
        let [low, high] = u16::to_le_bytes(code);
        let told = take_apart(&mut scene, &bag, slots);
        assert_eq!(told, [(0xB157, vec![2, low, high])], "{bag:?}");
        assert_eq!(unnumbered(&scene.character(A).bag), bag);
    }
}

/// The slots of the blade and the rondo do not count as free, for they are used up last.
#[test]
fn what_comes_of_it_needs_room() {
    let mut scene = scene_of(things(), &[]);
    let size = scene.character(A).inventory_size;
    let mut bag = vec![item(13, BLADE, 1), item(14, RONDO, 1)];
    bag.extend((15..size).map(|slot| item(slot, POTION, 1)));
    let told = take_apart(&mut scene, &bag, &[13]);
    assert_eq!(told, [(0xB157, vec![2, 0x08, 0x58])]);
    assert_eq!(unnumbered(&scene.character(A).bag), bag);

    for (at, element) in [6247, 6259, 6271, 6283].into_iter().enumerate() {
        bag[2 + at] = item(15 + at as u8, element, 4990);
    }
    let told = take_apart(&mut scene, &bag, &[13]);
    assert_eq!(told.last(), Some(&(0xB157, vec![1])));
}

#[test]
fn nothing_comes_apart_while_an_elixir_waits() {
    let bag = [item(13, BLADE, 1), item(14, ELIXIR, 1), item(15, RONDO, 1)];
    let mut scene = scene_of(things(), &bag);
    scene.play("A> 7150 02 03 02 0D 0E");
    scene.play("A> 7157 01 0D");
    assert_eq!(unnumbered(&scene.character(A).bag), bag);
}
