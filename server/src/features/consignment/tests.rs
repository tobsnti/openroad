use bytes::Bytes;

use crate::features::testing::{character, empty_shard, frames, loading};
use crate::refdata::RefData;

/// The consignment listing (0x750E), which the original client asks for
/// after the entry: success with no rows, as the vSRO server answered. Before
/// the game it is not handled.
#[test]
fn the_consignment_listing_is_empty() {
    let hero = character("Hero", 969.0, 1419.0);
    let mut world = empty_shard(RefData::default(), |_| {}, vec![hero]);
    let s = loading(&mut world, "Hero");
    frames(&mut world, s);
    world.receive(s, 0x750E, Bytes::new());
    assert!(frames(&mut world, s).is_empty());
    world.receive(s, 0x3012, Bytes::new());
    frames(&mut world, s);
    world.receive(s, 0x750E, Bytes::new());
    assert_eq!(frames(&mut world, s), [(0xB50E, vec![0x01, 0x00])]);
}
