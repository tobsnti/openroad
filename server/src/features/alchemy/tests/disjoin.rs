//! What alchemy material becomes, when, and what keeps it as it is. No capture has it, so
//! all of this is the original's [F OpenVSRO, e404152d5].

use packets::agent::alchemy::{Alchemy7155Request, ALCHEMY_TYPE_DISJOIN};

use super::*;

const RONDO: u32 = 7465;
/// One rondo takes a piece apart, into two of earth and fire and one of water and wind.
const RHINESTONE: u32 = 7102;
/// That takes five, and gives elements of the eighth degree.
const BONE: u32 = 7393;
const EARTH: u32 = 6247;
const WATER: u32 = 6259;
const FIRE: u32 = 6271;
const WIND: u32 = 6283;

/// Rows of the user's itemdata: the ref, the code name, `TypeID3` and `TypeID4`, the price,
/// the most in one slot, and `Param1` to `Param4` with the text by each.
const THINGS: &str = "
    4    ITEM_ETC_HP_POTION_01                     1  1 60   50
    7465 ITEM_ETC_ARCHEMY_RONDO_01                 11 6 20   5000
    6247 ITEM_ETC_ARCHEMY_ELEMENT_EARTH_01         11 5 75   5000
    6259 ITEM_ETC_ARCHEMY_ELEMENT_WATER_01         11 5 75   5000
    6271 ITEM_ETC_ARCHEMY_ELEMENT_FIRE_01          11 5 75   5000
    6283 ITEM_ETC_ARCHEMY_ELEMENT_WIND_01          11 5 75   5000
    6254 ITEM_ETC_ARCHEMY_ELEMENT_EARTH_08         11 5 660  5000
    6266 ITEM_ETC_ARCHEMY_ELEMENT_WATER_08         11 5 660  5000
    6278 ITEM_ETC_ARCHEMY_ELEMENT_FIRE_08          11 5 660  5000
    6290 ITEM_ETC_ARCHEMY_ELEMENT_WIND_08          11 5 660  5000
    7102 ITEM_ETC_ARCHEMY_MATERIAL_CH_MANGNYANG2   11 4 450  250  2 ITEM_ETC_ARCHEMY_ELEMENT_EARTH_01 1 ITEM_ETC_ARCHEMY_ELEMENT_WATER_01 2 ITEM_ETC_ARCHEMY_ELEMENT_FIRE_01 1 ITEM_ETC_ARCHEMY_ELEMENT_WIND_01
    7393 ITEM_ETC_ARCHEMY_MATERIAL_TK_BONESOLDIER2 11 4 4620 250  3 ITEM_ETC_ARCHEMY_ELEMENT_EARTH_08 1 ITEM_ETC_ARCHEMY_ELEMENT_WATER_08 1 ITEM_ETC_ARCHEMY_ELEMENT_FIRE_08 2 ITEM_ETC_ARCHEMY_ELEMENT_WIND_08
";

fn things() -> RefData {
    let columns = [1, 2, 11, 12, 26, 57, 118, 119, 120, 121, 122, 123, 124, 125];
    let all = [(9, "3"), (10, "3")];
    with_items(refdata(), THINGS, &columns, &all)
}

/// Three stacks, and rondo for them and more.
fn enough() -> Vec<Item> {
    vec![
        item(13, RHINESTONE, 1),
        item(14, BONE, 2),
        item(15, RHINESTONE, 3),
        item(16, RONDO, 100),
    ]
}

fn disjoin(slots: &[u8]) -> Alchemy7155Request {
    Alchemy7155Request::Slots {
        alchemy_type: ALCHEMY_TYPE_DISJOIN,
        slots: slots.to_vec(),
    }
}

/// Ada, who has `bag`, asked for its first three slots.
fn at_work(bag: &[Item]) -> Scene {
    let mut scene = scene_of(things(), bag);
    let session = scene.who[A].0;
    send(&mut scene.world, session, disjoin(&[13, 14, 15]));
    assert_eq!(gone(&mut scene), [13]);
    scene
}

/// The slots of the stacks that came apart since the last look.
fn gone(scene: &mut Scene) -> Vec<u8> {
    let told = told(scene).into_iter();
    let answers = told.filter(|(opcode, _)| *opcode == 0xB155);
    let slot = |(_, body): (u16, Vec<u8>)| {
        assert_eq!(body[..2], [1, 2]);
        body[2]
    };
    answers.map(slot).collect()
}

/// The client is told of the elements in the order of the row, of the stack, of the rondo,
/// and the answer comes last. The store has it all too.
#[test]
fn a_stack_becomes_the_elements_of_its_row() {
    let mut scene = scene_of(things(), &[]);
    let bag = [item(13, RHINESTONE, 10), item(14, RONDO, 12)];
    run(&mut scene, &bag, |_| disjoin(&[13]));
    let mut told = told(&mut scene);
    let after = told.split_off(4);
    for (nth, (opcode, given)) in told.iter().enumerate() {
        let slot = 15 + nth as u8;
        assert_eq!((*opcode, &given[..3]), (0xB034, &[1, 14, slot][..]));
    }
    let expected = [
        (0xB034, vec![1, 15, 13, 4]),
        (0x3040, vec![14, 8, 2, 0]),
        (0xB155, vec![1, 2, 13, 10, 0, 0, 0]),
    ];
    assert_eq!(after, expected);

    let left = scene.held();
    let expected = [
        item(14, RONDO, 2),
        item(15, EARTH, 20),
        item(16, WATER, 10),
        item(17, FIRE, 20),
        item(18, WIND, 10),
    ];
    assert_eq!(unnumbered(&left[A].0), expected);
    let mut world = on_store(scene.world.take_store(), things(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

/// The second stack comes apart on the fourth beat after the first, each other one three
/// beats after the one before it. Until the last did, the bag stays as it is and what else is
/// asked for is refused.
#[test]
fn each_other_stack_waits_for_its_beat() {
    let mut scene = at_work(&enough());
    scene.play("A> 7155 02 01 01 0F\nA< B155 02 1458");
    assert!(!moves(&mut scene));
    let beats = [(119, vec![]), (1, vec![14]), (89, vec![]), (1, vec![15])];
    for (some, slots) in beats {
        steps(&mut scene.world, some);
        assert_eq!(gone(&mut scene), slots);
    }
    assert!(moves(&mut scene));
    let rondo = |item: &&Item| item.ref_id == RONDO;
    let rondo = scene.character(A).bag.iter().find(rondo);
    assert_eq!(rondo.unwrap().count, 100 - 1 - 2 * 5 - 3);
}

#[test]
fn what_waits_can_be_stopped() {
    let mut scene = at_work(&enough());
    steps(&mut scene.world, 100);
    told(&mut scene);
    scene.play("A> 7155 01\nA< B155 01 01");
    assert!(moves(&mut scene));
    steps(&mut scene.world, 300);
    assert!(gone(&mut scene).is_empty());
}

/// Those behind a stack that there is too little rondo for stay too.
#[test]
fn a_stack_that_cannot_come_apart_ends_it() {
    let mut bag = enough();
    bag[3] = item(16, RONDO, 10);
    let mut scene = at_work(&bag);
    steps(&mut scene.world, 120);
    assert_eq!(told(&mut scene), [(0x3156, vec![2, 0x07, 0x58])]);
    steps(&mut scene.world, 120);
    assert!(told(&mut scene).is_empty());
    let left = unnumbered(&scene.character(A).bag);
    assert!(left.contains(&bag[1]) && left.contains(&bag[2]));
}

#[test]
fn who_dies_keeps_what_waits() {
    let mut scene = at_work(&enough());
    let uid = scene.who[A].1;
    scene.world.act(|world| assert!(kill(world, uid)));
    assert!(told(&mut scene).contains(&(0x3156, vec![])));
    steps(&mut scene.world, 300);
    assert!(gone(&mut scene).is_empty());
}

/// Whoever is refused keeps everything. The slots of the stack and the rondo do not count
/// as free, for they are used up last.
#[test]
fn what_keeps_material_as_it_is() {
    let mut scene = scene_of(things(), &[]);
    let size = scene.character(A).inventory_size;
    let full: Vec<Item> = (17..size).map(|slot| item(slot, POTION, 1)).collect();
    let without = |slot: u8| {
        let mut bag = enough();
        bag.retain(|item| item.slot != slot);
        bag
    };
    let with = |items: &[Item]| [enough(), items.to_vec()].concat();
    let cases: [(Vec<Item>, &[u8], u16); 10] = [
        (without(16), &[], 0x5810),
        (without(16), &[12], 0x5806),
        (enough(), &[12], 0x5811),
        (enough(), &[13, 112], 0x5811),
        (enough(), &[13, 30], 3),
        (enough(), &[13, 16], 0x5806),
        (enough(), &[13, 13], 0x5806),
        (with(&[item(17, POTION, 1)]), &[17], 0x5806),
        (with(&[item(17, BONE, 21)]), &[17], 0x5807),
        (with(&full), &[13], 0x5808),
    ];
    for (bag, slots, code) in cases {
        let [low, high] = u16::to_le_bytes(code);
        run(&mut scene, &bag, |_| disjoin(slots));
        let told = told(&mut scene);
        assert_eq!(told, [(0xB155, vec![2, low, high])], "{slots:?} {bag:?}");
        assert_eq!(unnumbered(&scene.character(A).bag), bag);
    }
}
