//! Items on the ground in-process: how a character picks one up, whom one is
//! kept for and when it goes by itself.

use glam::Vec2;
use packets::agent::entity_spawn::{parse_group_spawn, SpawnKind};
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::PlayerPickupAnimation;
use packets::agent::prelude::{MovementPositionUpdate, MovementRequest, MovementResponse};

use super::{golden, hero};
use crate::features::testing::fight::{armed, until_dead};
use crate::features::testing::gold::{add_piles, drop_pile, pickup, LIES};
use crate::features::testing::{character, enter, frames, send, shard, steps, wire, REGION};
use crate::ground::Ground;
use crate::placed::Dropped;
use crate::refdata::RefData;
use crate::world::{SessionId, World};

/// Hero, without gold, and a pile of 47 gold at (`x`, `z`), which it was shown:
/// the world, Hero's session and uid and the pile's.
fn beside_gold(x: f32, z: f32) -> (World, SessionId, u32, u32) {
    let mut refdata = RefData::default();
    add_piles(&mut refdata);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (s, hero) = cast[0];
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

/// Hero's client is told where it goes and where it stopped.
fn walks(hero: u32, x: i32) -> (u16, Vec<u8>) {
    wire(MovementResponse {
        unique_id: hero,
        has_destination: true,
        region: REGION,
        x,
        y: 0,
        z: 1419,
        ..Default::default()
    })
}

fn stopped(world: &World, hero: u32) -> (u16, Vec<u8>) {
    let at = world.player(hero).unwrap().character.position;
    wire(MovementPositionUpdate {
        unique_id: hero,
        region: at.region,
        x: at.x,
        y: at.y,
        z: at.z,
        heading: at.heading,
    })
}

/// A pile 101 units east is answered `01 01`, and Hero, on her way west, turns to
/// a point 2 units from it. At 50 units a second she is within 10 units of it 55
/// steps later. There she stops, picks it up facing it (0 is east) and has its
/// gold.
#[test]
fn a_pile_out_of_reach_is_walked_to_and_picked_up() {
    let (mut world, s, hero, pile) = beside_gold(1070.0, 1419.0);
    let west = MovementRequest::ToLocation {
        region: REGION,
        x: 869,
        y: 0,
        z: 1419,
    };
    send(&mut world, s, west);
    send(&mut world, s, pickup(pile));
    steps(&mut world, 1);
    let mut told = frames(&mut world, s);
    assert_eq!(told.remove(0), walks(hero, 869));
    assert_eq!(told, [(0xB074, vec![1, 1]), walks(hero, 1068)]);
    let here = world.player(hero).unwrap().character.position.x;
    assert!(here < 969.0);
    steps(&mut world, 55);
    assert_eq!(frames(&mut world, s), []);
    steps(&mut world, 1);
    let mut told = frames(&mut world, s);
    assert_eq!(told.remove(0), stopped(&world, hero));
    assert_eq!(told, picked_up(hero, pile, 0));
    let here = world.player(hero).unwrap().character.position.x;
    assert!((1060.0..1062.0).contains(&here), "{here}");
    assert_eq!(world.player(hero).unwrap().character.gold, 47);
    assert!(world.ground_item(pile).is_none());
}

/// Hero runs for a pile that lies behind a wall. She is told so once, and where
/// she stands when she is at the wall.
#[test]
fn a_wall_stops_who_runs_for_a_pile() {
    let mut refdata = RefData::default();
    add_piles(&mut refdata);
    let wall = (Vec2::new(1019.0, 0.0), Vec2::new(1019.0, 1920.0));
    refdata.ground = Ground::flat(REGION, 0.0, vec![wall]);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (s, hero) = cast[0];
    let pile = drop_pile(&mut world, 47, 1070.0, 1419.0);
    frames(&mut world, s);
    send(&mut world, s, pickup(pile));
    steps(&mut world, 60);
    let told = [
        (0xB074, vec![1, 1]),
        walks(hero, 1068),
        stopped(&world, hero),
    ];
    assert_eq!(frames(&mut world, s), told);
}

/// A pile 5 units north of Hero is picked up in the step after the request,
/// facing it: 90 degrees from east, 63.75 255ths of a turn.
#[test]
fn a_pile_in_reach_is_picked_up_at_once() {
    let (mut world, s, hero, pile) = beside_gold(969.0, 1424.0);
    send(&mut world, s, pickup(pile));
    assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 1])]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), picked_up(hero, pile, 63));
}

/// Hero leaves and comes back while the pile lies: it is shown the pile in its
/// group, without an owner.
#[test]
fn who_comes_later_is_shown_the_pile() {
    let (mut world, s, _, pile) = beside_gold(974.0, 1419.0);
    world.disconnect(s);
    let (s, _) = enter(&mut world, "Hero");
    let seen = frames(&mut world, s);
    let group = seen.iter().position(|f| f.0 == 0x3017);
    let group = group.expect("a group comes");
    assert_eq!(seen[group].1, [1, 1, 0]);
    let client = world.refdata().spawn_tables();
    let group = parse_group_spawn(&seen[group + 1].1, true, 1, &client);
    let [shown] = &group.spawns[..] else {
        panic!("{group:?}");
    };
    assert_eq!(shown.unique_id, pile);
    assert!(matches!(shown.kind, SpawnKind::Item { owner: None, .. }));
}

/// A pile goes when its time is up, and who knows it is told (0x3016). Hero, on
/// her way to it, stops and is told that it is not there.
#[test]
fn a_pile_goes_when_its_time_is_up() {
    let (mut world, s, hero, pile) = beside_gold(1069.0, 1419.0);
    steps(&mut world, LIES - 10);
    send(&mut world, s, pickup(pile));
    steps(&mut world, 9);
    frames(&mut world, s);
    steps(&mut world, 1);
    let gone = [
        (0x3016, pile.to_le_bytes().to_vec()),
        stopped(&world, hero),
        (0xB034, vec![2, 3, 0]),
        (0xB074, vec![2, 0]),
    ];
    assert_eq!(frames(&mut world, s), gone);
    assert_eq!(world.ground_items().count(), 0);
}

/// A pickup of what is not there is accepted and then refused with 3, as by the
/// vSRO server where its client asked for the unique id 0x756E0007 (115
/// refusals) [V capture, peer vSRO].
#[test]
fn a_pickup_of_nothing_is_refused() {
    let (mut world, s, _, _) = beside_gold(974.0, 1419.0);
    send(&mut world, s, pickup(0x756E_0007));
    steps(&mut world, 1);
    let refused = [
        (0xB074, vec![1, 1]),
        (0xB034, vec![2, 3, 0]),
        (0xB074, vec![2, 0]),
    ];
    assert_eq!(frames(&mut world, s), refused);
}

/// In a dungeon neither is a pile on the floor below.
#[test]
fn a_pile_on_another_floor_is_not_there() {
    for (below, taken) in [(0.0, true), (140.0, false)] {
        let (mut world, s, hero, pile) = beside_gold(974.0, 1419.0);
        let here = &mut world.player_mut(hero).unwrap().character.position;
        (here.region, here.y) = (0x8001, below);
        world.ground_item_mut(pile).unwrap().position.region = 0x8001;
        send(&mut world, s, pickup(pile));
        steps(&mut world, 1);
        assert_eq!(world.ground_item(pile).is_none(), taken, "{below}");
    }
}

/// Hero has just killed the Mangnyang, next to which Second stands too: the
/// world, the session and uid of both, and the uid of its gold.
fn spoils() -> (World, [(SessionId, u32); 2], u32) {
    let cast = vec![armed(hero()), character("Second", 989.0, 1419.0)];
    let (mut world, cast) = shard(golden(), |_| {}, cast);
    let mob = world.monsters().next().expect("it is placed").0;
    world.fix_gold_drop(1000);
    until_dead(&mut world, cast[0].0, mob);
    frames(&mut world, cast[1].0);
    let pile = world.ground_items().next().expect("a pile falls").0;
    (world, [cast[0], cast[1]], pile)
}

fn gold_in(world: &World, pile: u32) -> u64 {
    match world.ground_item(pile).unwrap().what {
        Dropped::Gold { amount, .. } => amount.into(),
        Dropped::Item(item) => panic!("{item:?}"),
    }
}

/// For 30 s the gold is kept for Hero, who killed the monster: Second is
/// refused when he gets there. Then the clients that know it are told that
/// anybody may have it (0x304D), and Second picks it up.
#[test]
fn gold_is_kept_30_s_for_who_killed_the_monster() {
    let (mut world, [(hero, _), (second, uid)], pile) = spoils();
    let until = world.steps() + 900;
    send(&mut world, second, pickup(pile));
    steps(&mut world, 60);
    let mut answers = frames(&mut world, second);
    answers.retain(|f| [0xB034, 0xB074].contains(&f.0));
    let refused = [
        (0xB074, vec![1, 1]),
        (0xB034, vec![2, 0x12, 0x18]),
        (0xB074, vec![2, 0]),
    ];
    assert_eq!(answers, refused);
    let unlocked = (0x304D, pile.to_le_bytes().to_vec());
    let left = until - world.steps();
    steps(&mut world, left - 1);
    for session in [hero, second] {
        assert!(!frames(&mut world, session).contains(&unlocked));
    }
    steps(&mut world, 1);
    for session in [hero, second] {
        assert!(frames(&mut world, session).contains(&unlocked));
    }
    let amount = gold_in(&world, pile);
    send(&mut world, second, pickup(pile));
    steps(&mut world, 60);
    assert_eq!(world.player(uid).unwrap().character.gold, amount);
}

/// Gold is kept for nobody who is not in the game [F OpenVSRO, 3fd41c714].
#[test]
fn the_gold_of_who_left_is_anybodys() {
    let (mut world, [(hero, _), (second, uid)], pile) = spoils();
    let amount = gold_in(&world, pile);
    world.disconnect(hero);
    send(&mut world, second, pickup(pile));
    steps(&mut world, 60);
    assert_eq!(world.player(uid).unwrap().character.gold, amount);
}
