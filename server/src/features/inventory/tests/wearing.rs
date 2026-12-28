use super::*;
use crate::features::inventory::api::finish_move;
use crate::features::testing::fight::{arena, armed, attack};

/// The physical defence that the 0x303D among `frames` tell, in order.
fn defences(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    let values = frames.iter().filter(|f| f.0 == 0x303D);
    values
        .map(|(_, body)| u16::from_le_bytes([body[16], body[17]]))
        .collect()
}

fn opcodes(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

/// A helmet is put on, another takes its place, and it is taken off. The
/// frames, their order and their number are those of the vSRO server in nine
/// changes (2026-08-25 12:11:04 to 45); the first 0x303D of the second and of
/// the third change tells the values without the old helmet. What is taken off
/// goes to the first free slot and not to the one asked for. The other helmet is
/// seen with its plus, and keeps it.
#[test]
fn a_change_of_armour_is_told_as_the_vsro_server_told_it() {
    let other = |slot| Item {
        plus: 3,
        ..item(slot, OTHER_HELMET, 1)
    };
    let mut s = Scene::new(45, vec![], vec![item(13, HELMET, 1), other(14)]);
    let told = |s: &mut Scene, source, target| {
        let own = s.ask(source, target, 1);
        let seen = frames(&mut s.world, s.kiro);
        assert_eq!(seen[0], own[0], "Kiro sees the same");
        let answer = own.last().unwrap().1.clone();
        (opcodes(&own), defences(&own), answer, own[0].1.clone())
    };
    let seen = |s: &Scene, slot: u8, ref_id: u32| {
        [&s.uid.to_le_bytes()[..], &[slot], &ref_id.to_le_bytes()].concat()
    };

    let (order, defence, answer, equip) = told(&mut s, 13, 0);
    assert_eq!(order, [0x3038, 0x30D0, 0x303D, 0xB034]);
    let [with_helmet] = defence[..] else { panic!() };
    assert_eq!(answer, [1, 0, 13, 0, 1, 0, 0]);
    assert_eq!(equip, [seen(&s, 0, HELMET), vec![0]].concat());

    let (order, defence, answer, equip) = told(&mut s, 14, 0);
    let swap = [0x3038, 0x303D, 0x30D0, 0x30D0, 0x303D, 0xB034];
    assert_eq!(order, swap);
    let without = with_helmet - 100;
    assert_eq!(defence, [without, without + 200]);
    assert_eq!(answer, [1, 0, 14, 0, 1, 0, 0]);
    assert_eq!(equip, [seen(&s, 0, OTHER_HELMET), vec![3]].concat());

    let (order, defence, answer, unequip) = told(&mut s, 0, 40);
    assert_eq!(order, [0x3039, 0x303D, 0x30D0, 0x303D, 0xB034]);
    assert_eq!(defence, [without, without]);
    assert_eq!(answer, [1, 0, 0, 13, 1, 0, 0]);
    assert_eq!(unequip, seen(&s, 0, OTHER_HELMET));
    assert_eq!(s.inventory(), [other(13), item(14, HELMET, 1)]);
}

/// What the other hand cannot hold beside the item put on goes to the bag, and
/// the answer names it behind the move asked for, with amount 0. A bow brings
/// the arrows from the bag, and takes them off again.
#[test]
fn the_other_hand_follows() {
    let (sword, shield) = (Item::one(6, SWORD), Item::one(7, SHIELD));
    let (bow, arrows) = (Item::one(6, BOW), item(7, ARROWS, 200));
    let in_bag = Item::one;
    // Worn, in the bag, the move, the one behind it, and what she has then.
    let cases = [
        (
            vec![sword, shield],
            vec![in_bag(13, SPEAR)],
            ((13, 6), Some((7, 14))),
            vec![Item::one(6, SPEAR), in_bag(13, SWORD), in_bag(14, SHIELD)],
        ),
        (
            vec![Item::one(6, SPEAR)],
            vec![in_bag(13, SHIELD)],
            ((13, 7), Some((6, 14))),
            vec![shield, in_bag(14, SPEAR)],
        ),
        (
            vec![sword, shield],
            vec![in_bag(13, OTHER_SWORD)],
            ((13, 6), None),
            vec![Item::one(6, OTHER_SWORD), shield, in_bag(13, SWORD)],
        ),
        (
            vec![sword, shield],
            vec![in_bag(13, BOW), item(20, ARROWS, 200)],
            ((13, 6), Some((20, 7))),
            vec![bow, arrows, in_bag(13, SWORD), in_bag(20, SHIELD)],
        ),
        (
            vec![bow, arrows],
            vec![in_bag(13, SWORD)],
            ((13, 6), Some((7, 14))),
            vec![sword, in_bag(13, BOW), item(14, ARROWS, 200)],
        ),
        (
            vec![bow, arrows],
            vec![],
            ((6, 13), Some((7, 14))),
            vec![in_bag(13, BOW), item(14, ARROWS, 200)],
        ),
    ];
    for (worn, bag, ((source, target), behind), then) in cases {
        let mut s = Scene::new(45, worn, bag);
        let mut answer = vec![1, 0, source, target, 1, 0];
        match behind {
            Some((source, target)) => answer.extend([1, 0, source, target, 0, 0]),
            None => answer.push(0),
        }
        assert_eq!(s.moved(source, target, 1), answer);
        assert_eq!(s.inventory(), then);
    }
}

/// In a full bag, what comes off may take the slot of what is put on. If that
/// is taken again already, the change is refused and nothing moves.
#[test]
fn a_full_bag_has_only_the_slot_that_becomes_free() {
    let (sword, shield) = (Item::one(6, SWORD), Item::one(7, SHIELD));
    let mut s = Scene::new(14, vec![shield], vec![Item::one(13, SPEAR)]);
    let answer = [1, 0, 13, 6, 1, 0, 1, 0, 7, 13, 0, 0];
    assert_eq!(s.moved(13, 6, 1), answer);
    let then = [Item::one(6, SPEAR), Item::one(13, SHIELD)];
    assert_eq!(s.inventory(), then);

    let full = [sword, shield, Item::one(13, SPEAR)];
    let mut s = Scene::new(14, vec![sword, shield], vec![Item::one(13, SPEAR)]);
    for (source, target) in [(13, 6), (6, 13)] {
        assert_eq!(s.ask(source, target, 1), [(0xB034, vec![2, 0x07, 0x18])]);
        assert_eq!(s.inventory(), full);
    }
}

/// What Hero may not wear, with the original's code: the wrong slot, no item to
/// wear, a garment beside a helmet, arrows without a bow, what is for others by
/// sex, level, race or mastery, and what is broken. A ring goes on either hand.
#[test]
fn what_she_may_not_wear_is_refused_with_its_code() {
    let refused = [
        (SWORD, 7, 0x180E),
        (POTION, 0, 0x180E),
        (GARMENT, 1, 0x1832),
        (ARROWS, 7, 0x180E),
        (FOR_MEN, 0, 0x1816),
        (FOR_LEVEL_11, 6, 0x186C),
        (FOR_EUROPEANS, 6, 0x182F),
        (FOR_ROGUES_OR_CLERICS, 6, 0x186C),
    ];
    let helmet = Item::one(0, HELMET);
    for (ref_id, slot, code) in refused {
        let mut s = Scene::new(45, vec![helmet], vec![Item::one(13, ref_id)]);
        let [low, high] = u16::to_le_bytes(code);
        assert_eq!(s.moved(13, slot, 1), [2, low, high], "item {ref_id}");
        assert_eq!(s.inventory(), [helmet, Item::one(13, ref_id)]);
    }
    let mut s = Scene::new(45, vec![], vec![Item::one(13, RING), Item::one(14, RING)]);
    assert_eq!(s.moved(13, 11, 1)[0], 1);
    assert_eq!(s.moved(14, 12, 1)[0], 1);

    let broken = |ref_id| Item {
        wear: 1,
        ..Item::one(13, ref_id)
    };
    for (item, code) in [(FOR_MEN, 0x1816), (FOR_LEVEL_11, 0x1837)] {
        let mut s = Scene::new(45, vec![], vec![broken(item)]);
        let [low, high] = u16::to_le_bytes(code);
        assert_eq!(s.moved(13, 6, 1), [2, low, high], "sex, broken, level");
    }

    let rogue = vec![Item::one(13, FOR_ROGUES_OR_CLERICS)];
    let mut s = Scene::new(45, vec![], rogue);
    let c = &mut s.world.player_mut(s.uid).unwrap().character;
    c.masteries = vec![(0x203, 5)];
    assert_eq!(s.moved(13, 6, 1)[0], 1, "one of the masteries is enough");
}

/// While she attacks, weapon and shield stay where they are; a helmet comes
/// off. The Tiger Woman beside her outlasts the test.
#[test]
fn an_attack_holds_the_weapon_and_the_shield() {
    let refdata = arena("1954\t25000\t975.0\t0.0\t1369.0\r\n");
    let worn = [Item::one(0, HELMET), Item::one(7, SHIELD)];
    let hero = armed(character("Hero", 969.0, 1369.0));
    let worn = [&hero.equipment[..], &worn[..]].concat();
    let mut s = Scene::within(refdata, |_| {}, 45, worn, vec![Item::one(13, SPEAR)]);
    let tiger = s.world.monsters().next().expect("it is placed").0;
    send(&mut s.world, s.hero, attack(tiger));
    for (source, target) in [(13, 6), (6, 14), (7, 14)] {
        assert_eq!(s.moved(source, target, 1), [2, 0x34, 0x18]);
    }
    assert_eq!(s.moved(0, 14, 1)[0], 1);
}

/// The moves that the module of this test has in hand.
#[derive(Default)]
struct InHand(Vec<InventoryMoveRequest>);

/// A module has the slot of the helmet. What it has in hand is neither done nor
/// answered until the module ends it, and then told as any other change. What it
/// refuses is answered at once.
#[test]
fn a_module_decides_over_its_slot() {
    const REFUSED: u16 = 7;
    let register = |r: &mut Registrar| {
        r.state::<InHand>();
        r.worn_slot(0, |world, _, request| {
            if request.source == 0 {
                return Err(REFUSED);
            }
            world.state_mut::<InHand>().0.push(request);
            Ok(())
        });
    };
    let refdata = RefData::default();
    let mut s = Scene::within(refdata, register, 45, vec![], vec![Item::one(13, HELMET)]);
    let refusal = [(0xB034, vec![2, 7, 0])];

    assert_eq!(s.ask(13, 0, 1), []);
    assert_eq!(s.inventory(), [Item::one(13, HELMET)]);
    let request = s.world.state_mut::<InHand>().0.pop().expect("the move");
    finish_move(&mut s.world, s.uid, Ok(request));
    let told = frames(&mut s.world, s.hero);
    assert_eq!(opcodes(&told), [0x3038, 0x30D0, 0x303D, 0xB034]);
    assert_eq!(told[3].1, [1, 0, 13, 0, 1, 0, 0]);
    assert_eq!(frames(&mut s.world, s.kiro)[0], told[0]);
    assert_eq!(s.inventory(), [Item::one(0, HELMET)]);

    assert_eq!(s.ask(0, 13, 1), refusal);
    finish_move(&mut s.world, s.uid, Err(REFUSED));
    assert_eq!(frames(&mut s.world, s.hero), refusal);
    assert_eq!(s.inventory(), [Item::one(0, HELMET)]);
}
