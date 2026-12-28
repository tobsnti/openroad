use packets::agent::inventory::{CostumeOffRequest, CostumeOnRequest};

use super::*;
use crate::blue::tests::{blue, with_rows};

const ON: u8 = 36;
const OFF: u8 = 35;

/// Hero in the clothes of her model, with `bag` in her bag, whose slots end before `size`.
fn scene(size: u8, bag: Vec<Item>) -> Scene {
    Scene::within(with_rows(RefData::default()), |_| {}, size, vec![], bag)
}

/// What Hero is sent when her client asks to put on or take off a costume.
fn ask(s: &mut Scene, op: u8, source: u8, target: u8) -> Vec<(u16, Vec<u8>)> {
    let request = match op {
        ON => InventoryOperationRequest::InventoryToAvatar(CostumeOnRequest { source, target }),
        _ => InventoryOperationRequest::AvatarToInventory(CostumeOffRequest { source, target }),
    };
    send(&mut s.world, s.hero, request);
    frames(&mut s.world, s.hero)
}

/// Puts it on and expects it to be done.
fn put_on(s: &mut Scene, source: u8, target: u8) {
    let answer = ask(s, ON, source, target).pop().expect("an answer");
    assert_eq!(answer, (0xB034, vec![1, ON, source, target, 0, 0, 0]));
}

fn avatar(s: &Scene) -> Vec<Item> {
    unnumbered(&s.world.player(s.uid).unwrap().character.avatar)
}

/// The strength that a 0x303D tells.
fn strength(body: &[u8]) -> u16 {
    u16::from_le_bytes([body[32], body[33]])
}

/// Kiro sees her put on a dress and wings, and take off the dress, which takes the wings
/// along. A blue value of the dress counts while she wears it. A costume goes to the
/// first free slot when the one asked for is taken, and back to the first of the bag.
#[test]
fn a_costume_is_worn_and_taken_off() {
    let dress = Item {
        plus: 2,
        ..blue(13, DRESS, &[(11, 3)])
    };
    let bag = vec![dress, Item::one(14, WINGS), Item::one(15, FLAG)];
    let mut s = scene(45, bag);
    let hero = s.uid.to_le_bytes();
    let seen = |slot: u8, ref_id: u32, plus: &[u8]| {
        [&hero[..], &[slot], &ref_id.to_le_bytes(), plus].concat()
    };

    let sent = ask(&mut s, ON, 13, 0);
    let [equip, values, answer] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!(*equip, (0x3038, seen(0, DRESS, &[2])));
    assert_eq!(frames(&mut s.world, s.kiro), [equip.clone()]);
    assert_eq!(*answer, (0xB034, vec![1, ON, 13, 0, 0, 0, 0]));
    let in_the_dress = strength(&values.1);

    let answer = ask(&mut s, ON, 14, 0).pop();
    assert_eq!(answer, Some((0xB034, vec![1, ON, 14, 1, 0, 0, 0])));
    put_on(&mut s, 15, 2);
    frames(&mut s.world, s.kiro);
    let worn = [(0, DRESS), (1, WINGS), (2, FLAG)];
    let slots = |items: Vec<Item>| items.iter().map(|i| (i.slot, i.ref_id)).collect::<Vec<_>>();
    assert_eq!(slots(avatar(&s)), worn);
    assert_eq!(s.inventory(), []);

    let sent = ask(&mut s, OFF, 0, 40);
    let [wings, gone, values, answer] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!(*wings, (0x3039, seen(1, WINGS, &[])));
    assert_eq!(*gone, (0x3039, seen(0, DRESS, &[])));
    assert_eq!(frames(&mut s.world, s.kiro), [wings.clone(), gone.clone()]);
    assert_eq!(strength(&values.1), in_the_dress - 3);
    let along = [1, OFF, 1, 14, 0, 0];
    assert_eq!(answer.1, [&[1, OFF, 0, 13, 0, 0][..], &along].concat());
    assert_eq!(slots(avatar(&s)), [(2, FLAG)]);
    assert_eq!(s.inventory(), [dress, Item::one(14, WINGS)]);
}

/// What is refused, with the original's code: nothing there, a slot that is none of the
/// bag or of the avatar, no costume, one for men, a second dress, and wings with no dress
/// or with one that takes none. Nothing moves.
#[test]
fn what_she_may_not_put_on_is_refused_with_its_code() {
    let cases: [(&[u32], (u8, u8), u16); 9] = [
        (&[], (13, 0), 0x1809),
        (&[DRESS], (12, 0), 3),
        (&[DRESS], (13, 5), 3),
        (&[DRESS], (13, 13), 0x1806),
        (&[SWORD], (13, 0), 0x180E),
        (&[HAT_FOR_MEN], (13, 0), 0x1816),
        (&[DRESS, PLAIN_DRESS], (14, 1), 0x180E),
        (&[WINGS], (13, 0), 0x180E),
        (&[PLAIN_DRESS, WINGS], (14, 1), 0x180E),
    ];
    for (bag, (source, target), code) in cases {
        let items = (13..)
            .zip(bag)
            .map(|(slot, ref_id)| Item::one(slot, *ref_id));
        let mut s = scene(45, items.collect());
        if bag.len() > 1 {
            put_on(&mut s, 13, 0);
        }
        let before = (s.inventory(), avatar(&s));
        let refusal = vec![2, code as u8, (code >> 8) as u8];
        assert_eq!(ask(&mut s, ON, source, target), [(0xB034, refusal)]);
        assert_eq!((s.inventory(), avatar(&s)), before);
    }
}

/// A dress with wings needs two free slots, the wings alone need one, and in a full bag
/// there is none for the dress either.
#[test]
fn what_is_taken_off_needs_room() {
    let mut s = scene(15, vec![Item::one(13, DRESS), Item::one(14, WINGS)]);
    let no_room = [(0xB034, vec![2, 0x07, 0x18])];
    assert_eq!(ask(&mut s, OFF, 0, 13), [(0xB034, vec![2, 0x09, 0x18])]);
    put_on(&mut s, 13, 0);
    put_on(&mut s, 14, 1);
    let bag = &mut s.world.player_mut(s.uid).unwrap().character.bag;
    bag.push(Item::one(14, SWORD));

    assert_eq!(ask(&mut s, OFF, 0, 13), no_room);
    let wings = ask(&mut s, OFF, 1, 14).pop();
    assert_eq!(wings, Some((0xB034, vec![1, OFF, 1, 13, 0, 0, 0])));
    assert_eq!(ask(&mut s, OFF, 0, 13), no_room);
    assert_eq!(avatar(&s), [Item::one(0, DRESS)]);
    assert_eq!(s.inventory(), [Item::one(13, WINGS), Item::one(14, SWORD)]);
}
