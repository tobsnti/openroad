//! Silk, in-process.

use packets::agent::prelude::SilkUpdate;

use super::api::grant;
use super::silk::Silk;
use crate::features::testing::{character, enter, frames, on_store, shard, wire};
use crate::refdata::RefData;

fn balance(own: u32, gift: u32, point: u32) -> (u16, Vec<u8>) {
    wire(SilkUpdate { own, gift, point })
}

/// Of each kind of silk that comes the client is told how much, and then what the
/// account has. A server that starts later on the same store knows all of it.
#[test]
fn granted_silk_outlives_the_server() {
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    world.act(|world| {
        assert!(!grant(world, 0, [1, 1, 1]));
        assert!(grant(world, uid, [500, 0, 0]));
        assert!(grant(world, uid, [30, 0, 4]));
    });
    let notice = |body: [u8; 6]| (0x3154, body.to_vec());
    let told = [
        notice([2, 0, 244, 1, 0, 0]),
        balance(500, 0, 0),
        notice([2, 0, 30, 0, 0, 0]),
        notice([4, 2, 4, 0, 0, 0]),
        balance(530, 0, 4),
    ];
    assert_eq!(frames(&mut world, session), told);

    let mut world = on_store(world.take_store(), RefData::default(), |_| {});
    let (session, _) = enter(&mut world, "Hero");
    assert!(frames(&mut world, session).contains(&balance(530, 0, 4)));
    assert_eq!(world.state::<Silk>().grants.iter().count(), 3);
}
