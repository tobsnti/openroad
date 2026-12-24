use bytes::Bytes;

use crate::features::testing::{character, frames, loading, shard};
use crate::refdata::RefData;
use crate::store::Character;

/// The consignment listing (0x750E), which the original client asks for
/// after the entry: success with no rows, as the vSRO server answered. Before
/// the game it is not handled.
#[test]
fn the_consignment_listing_is_empty() {
    let (mut world, _) = shard(RefData::default(), |_| {}, Vec::new());
    let hero = Character {
        id: 1,
        ..character("Hero", 969.0, 1419.0)
    };
    let s = loading(&mut world, hero);
    frames(&mut world, s);
    world.receive(s, 0x750E, Bytes::new());
    assert!(frames(&mut world, s).is_empty());
    world.receive(s, 0x3012, Bytes::new());
    frames(&mut world, s);
    world.receive(s, 0x750E, Bytes::new());
    assert_eq!(frames(&mut world, s), [(0xB50E, vec![0x01, 0x00])]);
}
