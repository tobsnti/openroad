use packets::agent::prelude::ItemUseRequest;

use super::*;
use crate::blue::tests::{blue, with_rows};

/// Hero uses the hammer in slot 15; what she is sent.
fn hammer(s: &mut Scene) -> Vec<(u16, Vec<u8>)> {
    let request = ItemUseRequest::Simple {
        slot: 15,
        type_id: 0x3EEC,
    };
    send(&mut s.world, s.hero, request);
    frames(&mut s.world, s.hero)
}

/// The sword in her hand is broken and the one in the bag is worn: both have
/// their 42 again, and her values are told anew for the first. A shield, which
/// this data has nobody repair, and a sword, of which a blue value says so, stay
/// worn, and are no reason to use up another hammer.
#[test]
fn a_hammer_repairs_what_is_worn_and_carried() {
    let worn = |slot, ref_id, wear| Item {
        wear,
        ..Item::one(slot, ref_id)
    };
    let equipment = vec![worn(6, SWORD, 42), worn(7, SHIELD, 5)];
    let lasting = Item {
        wear: 10,
        ..blue(14, SWORD, &[(65, 0)])
    };
    let bag = vec![worn(13, SWORD, 10), lasting, item(15, HAMMER, 2)];
    let refdata = with_rows(RefData::default());
    let mut s = Scene::within(refdata, |_| {}, 45, equipment, bag);

    let sent = hammer(&mut s);
    let opcodes: Vec<u16> = sent.iter().map(|f| f.0).collect();
    assert_eq!(opcodes, [0xB04C, 0x305C, 0x303D, 0x3052, 0x3052]);
    assert_eq!(sent[3].1, [6, 42, 0, 0, 0]);
    assert_eq!(sent[4].1, [13, 42, 0, 0, 0]);

    let refused = vec![(0xB04C, vec![2, 0x88, 0x18])];
    assert_eq!(hammer(&mut s), refused);
    let left: Vec<(u8, u16, u32)> = s
        .inventory()
        .iter()
        .map(|item| (item.slot, item.count, item.wear))
        .collect();
    let expected = [(6, 1, 0), (7, 1, 5), (13, 1, 0), (14, 1, 10), (15, 1, 0)];
    assert_eq!(left, expected);
}
