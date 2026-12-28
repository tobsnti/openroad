//! What a tablet and elements become, and what keeps them as they are. No capture has
//! one, so all of this is the original's [F OpenVSRO, e404152d5].

use packets::agent::alchemy::{Alchemy7155Request, ALCHEMY_TYPE_DISJOIN, ALCHEMY_TYPE_MANUFACTURE};

use super::*;

/// It takes 110 of earth and 30 of each other element.
const TABLET: u32 = 6295;
const EARTH: u32 = 6247;
const WATER: u32 = 6259;
const FIRE: u32 = 6271;
const WIND: u32 = 6283;
/// What it is for.
const STRENGTH: u32 = 6679;

/// Rows of the user's itemdata: the ref, the code name, `TypeID3` and `TypeID4`, the
/// most in one slot, and `Param1` to `Param5` with the text by each.
const THINGS: &str = "
    4    ITEM_ETC_HP_POTION_01                1  1 50
    6247 ITEM_ETC_ARCHEMY_ELEMENT_EARTH_01    11 5 5000
    6259 ITEM_ETC_ARCHEMY_ELEMENT_WATER_01    11 5 5000
    6271 ITEM_ETC_ARCHEMY_ELEMENT_FIRE_01     11 5 5000
    6283 ITEM_ETC_ARCHEMY_ELEMENT_WIND_01     11 5 5000
    6295 ITEM_ETC_ARCHEMY_MAGICTABLET_STR_01  11 3 20   110 ITEM_ETC_ARCHEMY_ELEMENT_EARTH_01 30 ITEM_ETC_ARCHEMY_ELEMENT_WATER_01 30 ITEM_ETC_ARCHEMY_ELEMENT_FIRE_01 30 ITEM_ETC_ARCHEMY_ELEMENT_WIND_01 1 ITEM_ETC_ARCHEMY_MAGICSTONE_STR_01
    6679 ITEM_ETC_ARCHEMY_MAGICSTONE_STR_01   11 1 50   1 MATTR_STR 169090560
";

fn things() -> RefData {
    let columns = [
        1, 2, 11, 12, 57, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127,
    ];
    let all = [(9, "3"), (10, "3")];
    with_items(refdata(), THINGS, &columns, &all)
}

/// Two tablets, and elements for one stone and a few more.
fn enough() -> Vec<Item> {
    vec![
        item(13, TABLET, 2),
        item(14, WIND, 31),
        item(15, EARTH, 200),
        item(16, WATER, 30),
        item(17, FIRE, 30),
    ]
}

/// Ada has `bag` and asks for a stone of what lies in `slots`: what she is told.
fn make(scene: &mut Scene, bag: &[Item], slots: &[u8]) -> Vec<(u16, Vec<u8>)> {
    run(scene, bag, |_| Alchemy7155Request::Slots {
        alchemy_type: ALCHEMY_TYPE_MANUFACTURE,
        slots: slots.to_vec(),
    });
    told(scene)
}

/// The client is told of the stone, then of the elements in the order of the tablet, of
/// the tablet, and the answer comes last. The store has it all too.
#[test]
fn a_tablet_and_its_elements_become_a_stone() {
    let mut scene = scene_of(things(), &[]);
    let mut told = make(&mut scene, &enough(), &[13, 14, 15, 16, 17]);
    let after = told.split_off(1);
    let (opcode, given) = &told[0];
    assert_eq!((*opcode, &given[..3]), (0xB034, &[1, 14, 18][..]));
    let expected = [
        (0x3040, vec![15, 8, 90, 0]),
        (0xB034, vec![1, 15, 16, 4]),
        (0xB034, vec![1, 15, 17, 4]),
        (0x3040, vec![14, 8, 1, 0]),
        (0x3040, vec![13, 8, 1, 0]),
        (0xB155, vec![1, 2, 13, 1, 0, 0, 0]),
    ];
    assert_eq!(after, expected);

    let left = scene.held();
    let in_bag = left[A].0.iter().map(|i| (i.slot, i.ref_id, i.count));
    let expected = [
        (13, TABLET, 1),
        (14, WIND, 1),
        (15, EARTH, 90),
        (18, STRENGTH, 1),
    ];
    assert_eq!(in_bag.collect::<Vec<_>>(), expected);
    let mut world = on_store(scene.world.take_store(), things(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

/// The row of the stone names three, and a stone does not go onto one like it.
#[test]
fn its_plus_is_one_that_its_row_names() {
    let mut scene = scene_of(things(), &[]);
    let mut pluses = BTreeSet::new();
    for _ in 0..60 {
        let bag = [enough(), vec![item(18, STRENGTH, 1)]].concat();
        make(&mut scene, &bag, &[13, 14, 15, 16, 17]);
        let made = scene.character(A).bag.iter().find(|item| item.slot == 19);
        pluses.insert(made.expect("a stone").plus);
    }
    assert_eq!(pluses, BTreeSet::from([10, 20, 30]));
}

/// Whoever is refused keeps everything.
#[test]
fn what_keeps_elements_as_they_are() {
    let mut scene = scene_of(things(), &[]);
    let with = |change: &[Item]| {
        let mut bag = enough();
        for item in change {
            bag.retain(|held| held.slot != item.slot);
            bag.push(*item);
        }
        bag
    };
    let halves = [item(15, EARTH, 60), item(18, EARTH, 60)];
    let size = scene.character(A).inventory_size;
    let full: Vec<Item> = (18..size).map(|slot| item(slot, POTION, 1)).collect();
    let full_and_short = [full.clone(), vec![item(15, EARTH, 109)]].concat();
    let all: &[u8] = &[13, 14, 15, 16, 17];
    let cases: [(Vec<Item>, &[u8], u16); 12] = [
        (enough(), &[], 0x5810),
        (enough(), &[12, 14, 15, 16, 17], 0x5811),
        (enough(), &[13, 14, 15, 16, 112], 0x5811),
        (enough(), &[13, 14, 15, 16, 30], 3),
        (enough(), &[14, 13, 15, 16, 17], 0x5806),
        (with(&[item(17, TABLET, 1)]), all, 0x5806),
        (with(&[item(17, POTION, 1)]), all, 0x5806),
        (enough(), &[13, 14, 15, 16], 0x5809),
        (with(&[item(16, WATER, 29)]), all, 0x5809),
        (with(&halves), &[13, 14, 15, 16, 17, 18], 0x5809),
        (with(&full), all, 0x5808),
        (with(&full_and_short), all, 0x5809),
    ];
    for (bag, slots, code) in cases {
        let [low, high] = u16::to_le_bytes(code);
        let told = make(&mut scene, &bag, slots);
        assert_eq!(told, [(0xB155, vec![2, low, high])], "{slots:?} {bag:?}");
        assert_eq!(unnumbered(&scene.character(A).bag), bag);
    }
}

/// A character may close the window whenever it likes, but nobody has material here.
#[test]
fn closing_is_confirmed_and_material_is_refused() {
    let mut scene = scene_of(things(), &[]);
    run(&mut scene, &enough(), |_| Alchemy7155Request::Close);
    assert_eq!(told(&mut scene), [(0xB155, vec![1, 1])]);
    run(&mut scene, &enough(), |_| Alchemy7155Request::Slots {
        alchemy_type: ALCHEMY_TYPE_DISJOIN,
        slots: vec![14],
    });
    assert_eq!(told(&mut scene), [(0xB155, vec![2, 0x06, 0x58])]);
}

#[test]
fn nothing_is_made_while_an_elixir_waits() {
    let bag = [enough(), vec![item(18, BLADE, 1), item(19, ELIXIR, 1)]].concat();
    let mut scene = scene_of(things(), &bag);
    scene.play(
        "
        A> 7150 02 03 02 12 13
        A> 7155 02 02 05 0D 0E 0F 10 11
        A< B155 02 14 58
        ",
    );
    assert_eq!(unnumbered(&scene.character(A).bag), bag);
}
