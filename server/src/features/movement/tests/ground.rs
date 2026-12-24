//! Items on the ground in-process: how a character picks one up and when one
//! goes by itself.

use packets::agent::entity_spawn::parse_group_spawn;
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::PlayerPickupAnimation;
use packets::agent::prelude::MovementResponse;

use super::{entered, hero};
use crate::features::testing::gold::{add_piles, drop_pile, pickup, LIES};
use crate::features::testing::{enter, frames, send, steps, wire, REGION};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// Hero, without gold, and a pile of 47 gold at (`x`, `z`), which it was shown:
/// the world, Hero's session and uid and the pile's.
fn beside_gold(x: f32, z: f32) -> (World, SessionId, u32, u32) {
    let mut refdata = RefData::default();
    add_piles(&mut refdata);
    let (mut world, s, hero) = entered(refdata);
    let pile = drop_pile(&mut world, 47, x, z);
    frames(&mut world, s);
    (world, s, hero, pile)
}

/// The pickup's frames as the vSRO server sends them, for the 47 gold of
/// `pile` that `hero` picked up facing `rotation`.
fn picked_up(hero: u32, pile: u32, rotation: u8) -> [(u16, Vec<u8>); 5] {
    let total = CharacterPointsUpdate::Gold {
        amount: 47,
        display: 0,
    };
    let bend = PlayerPickupAnimation {
        unique_id: hero,
        rotation,
    };
    [
        wire(total),
        (0x3016, pile.to_le_bytes().to_vec()),
        wire(bend),
        (0xB034, vec![1, 6, 0xFE, 47, 0, 0, 0]),
        (0xB074, vec![2, 0]),
    ]
}

/// A pile 100 units east is answered `01 01`; Hero walks until it is 1.9 units
/// from it, 98.1 units at 50 a second, then picks it up facing it (0 is east),
/// and has its gold.
#[test]
fn a_pile_out_of_reach_is_walked_to_and_picked_up() {
    let (mut world, s, hero, pile) = beside_gold(1069.0, 1419.0);
    send(&mut world, s, pickup(pile));
    steps(&mut world, 1);
    let walk = MovementResponse {
        unique_id: hero,
        has_destination: true,
        region: REGION,
        x: 1067,
        y: 0,
        z: 1419,
        angle: 0,
    };
    assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 1]), wire(walk)]);
    steps(&mut world, 58);
    assert_eq!(frames(&mut world, s), []);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), picked_up(hero, pile, 0));
    assert_eq!(world.player(hero).unwrap().character.gold, 47);
    assert!(world.ground_item(pile).is_none());
}

/// A pile 5 units north of Hero is picked up in the step after the request,
/// facing it, a quarter turn from east.
#[test]
fn a_pile_in_reach_is_picked_up_at_once() {
    let (mut world, s, hero, pile) = beside_gold(969.0, 1424.0);
    send(&mut world, s, pickup(pile));
    assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 1])]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), picked_up(hero, pile, 64));
}

/// A client that comes into the game while the pile lies is shown it in its
/// group.
#[test]
fn who_comes_later_is_shown_the_pile() {
    let (mut world, s, _, pile) = beside_gold(974.0, 1419.0);
    world.disconnect(s);
    let (s, _) = enter(&mut world, Character { id: 2, ..hero() });
    let seen = frames(&mut world, s);
    let group = seen.iter().position(|f| f.0 == 0x3017);
    let group = group.expect("a group comes");
    assert_eq!(seen[group].1, [1, 1, 0]);
    let client = world.refdata().spawn_tables();
    let group = parse_group_spawn(&seen[group + 1].1, true, 1, &client);
    let shown: Vec<u32> = group.spawns.iter().map(|e| e.unique_id).collect();
    assert_eq!(shown, [pile]);
}

/// A pile goes when its time is up, and who knows it is told (0x3016). Hero,
/// on its way to it, is told the end of its request (`02 00`) when it gets
/// there, 59 steps after it set out.
#[test]
fn a_pile_goes_when_its_time_is_up() {
    let (mut world, s, _, pile) = beside_gold(1069.0, 1419.0);
    steps(&mut world, LIES - 10);
    send(&mut world, s, pickup(pile));
    steps(&mut world, 9);
    frames(&mut world, s);
    steps(&mut world, 1);
    let gone = (0x3016, pile.to_le_bytes().to_vec());
    assert_eq!(frames(&mut world, s), [gone]);
    assert_eq!(world.ground_items().count(), 0);
    steps(&mut world, 60 - 10);
    assert_eq!(frames(&mut world, s), [(0xB074, vec![2, 0])]);
}
