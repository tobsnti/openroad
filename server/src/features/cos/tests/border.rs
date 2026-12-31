//! Thieves and traders with their transports at the edge of a town.

use bytes::Bytes;
use packets::agent::ingame::{MovementRequest, NoticeUpdate};
use packets::agent::pet::PetActionRequest;

use crate::features::testing::scene::{itemdata, Scene};
use crate::features::testing::transport::{add_transport, call_transport, transport_is_out, SUITS};
use crate::features::testing::{arrive, character, frames, send, shard, steps, wire, REGION};
use crate::features::travel::api::start_teleport;
use crate::outfit::SUIT_SLOT;
use crate::store::{Character, Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::walk::in_world;

/// The region east of [`REGION`], which is a battlefield here.
const TOWN: u16 = REGION + 1;

/// Hero in `suit`, 20 units away from the town.
fn scene(suit: u32) -> Scene {
    let mut refdata = itemdata();
    add_transport(&mut refdata, "99");
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    let hero = Character {
        equipment: vec![Item::one(SUIT_SLOT, suit)],
        ..character("Hero", 1900.0, 1419.0)
    };
    let (world, who) = shard(refdata, |_| {}, vec![hero]);
    Scene { world, who }
}

/// 40 units beyond the edge of the town.
fn town() -> Position {
    Position {
        region: TOWN,
        ..character("", 40.0, 1419.0).position
    }
}

/// How often Hero is told within two seconds that he has to stay outside.
fn refused(scene: &mut Scene) -> usize {
    steps(&mut scene.world, 2 * STEPS_PER_SECOND);
    let (code, tail) = (0x0C01, Bytes::new());
    let notice = wire(NoticeUpdate::Raw { code, tail });
    let told = frames(&mut scene.world, scene.who[0].0);
    told.into_iter().filter(|frame| *frame == notice).count()
}

/// Hero sets out for the town, with the transport that he `rides`, if any.
fn sets_out(scene: &mut Scene, rides: Option<u32>) {
    let at = town();
    let (region, x, y, z) = (at.region, at.x as i32, at.y as i32, at.z as i32);
    let hero = scene.who[0].0;
    match rides {
        Some(pet_unique_id) => {
            let goes = PetActionRequest::Movement {
                pet_unique_id,
                region,
                x,
                y,
                z,
            };
            send(&mut scene.world, hero, goes);
        }
        None => {
            let goes = MovementRequest::ToLocation { region, x, y, z };
            send(&mut scene.world, hero, goes);
        }
    }
}

/// On foot and in the saddle, and also from right before the edge.
#[test]
fn a_thief_with_a_transport_stays_out_of_a_town() {
    for rides in [false, true] {
        let mut scene = scene(SUITS[1]);
        let who = scene.who[0];
        let cow = match rides {
            true => call_transport(&mut scene.world, who),
            false => transport_is_out(&mut scene.world, who, vec![]),
        };
        for _ in 0..2 {
            sets_out(&mut scene, rides.then_some(cow));
            assert_eq!(refused(&mut scene), 1);
            let at = scene.character(0).position;
            assert_eq!(at.region, REGION);
            assert!((1917.0..1920.0).contains(&at.x), "{at:?}");
        }
    }
}

#[test]
fn a_transport_does_not_go_there_alone_either() {
    let mut scene = scene(SUITS[1]);
    let cow = transport_is_out(&mut scene.world, scene.who[0], vec![]);
    scene.world.send_companion(cow, in_world(town()), 50.0);
    assert_eq!(refused(&mut scene), 1);
    let cow = scene.world.companion(cow).unwrap();
    assert_eq!((cow.position.region, cow.walk.is_none()), (REGION, true));
}

#[test]
fn a_trader_and_a_thief_without_a_transport_go_in() {
    for (suit, with_transport) in [(SUITS[0], true), (SUITS[1], false)] {
        let mut scene = scene(suit);
        if with_transport {
            transport_is_out(&mut scene.world, scene.who[0], vec![]);
        }
        sets_out(&mut scene, None);
        assert_eq!(refused(&mut scene), 0);
        assert_eq!(scene.character(0).position.region, TOWN);
    }
}

#[test]
fn who_travels_to_a_town_may_stay() {
    let mut scene = scene(SUITS[1]);
    let (hero, uid) = scene.who[0];
    transport_is_out(&mut scene.world, scene.who[0], vec![]);
    steps(&mut scene.world, 1);
    assert!(start_teleport(&mut scene.world, uid, town()));
    scene.who[0].1 = arrive(&mut scene.world, hero);
    assert_eq!(refused(&mut scene), 0);
    assert_eq!(scene.character(0).position.region, TOWN);
}
