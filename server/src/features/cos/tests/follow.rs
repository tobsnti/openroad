//! A pet on its way after its owner.

use glam::Vec2;
use packets::agent::ingame::{CharacterActionRequest, EmoteUpdate, EntitySpeedUpdate};
use packets::agent::pet::{PetActionRequest, EMOTE_CHARM};
use packets::agent::prelude::MovementRequest;
use packets::region::{region_id, sector};

use super::pets::{call, refdata, scene, FLUTE};
use crate::features::testing::{
    character, frames, opcodes, send, shard, steps, wire, REGION, WOLF,
};
use crate::ground::Ground;
use crate::store::{Item, Position};
use crate::world::{SessionId, World};

/// Hero at x 969 with his wolf 20 units east of him, and Ada, who sees both. The
/// wolf stands 7.2 units off when it is at his side.
fn pair() -> (World, [(SessionId, u32); 2], u32) {
    let scene = scene();
    let (mut world, who) = (scene.world, [scene.who[0], scene.who[1]]);
    let wolf = called(&mut world, who);
    (world, who, wolf)
}

/// The wolf that the first of `who` calls.
fn called(world: &mut World, who: [(SessionId, u32); 2]) -> u32 {
    call(world, who[0].0, FLUTE);
    frames(world, who[1].0);
    let wolf = world.companions_of(who[0].1).next();
    wolf.expect("the flute calls one").0
}

fn goes(world: &mut World, session: SessionId, x: i32, z: i32) {
    let there = MovementRequest::ToLocation {
        region: REGION,
        x,
        y: 0,
        z,
    };
    send(world, session, there);
}

/// Where the companion `uid` is, and whether it stands.
fn at(world: &World, uid: u32) -> (f32, f32, bool) {
    let companion = world.companion(uid).unwrap();
    let Position { x, z, .. } = companion.position;
    let rounded = |of: f32| (of * 10.0).round() / 10.0;
    (rounded(x), rounded(z), companion.walk.is_none())
}

fn speeds(unique_id: u32, run_speed: f32) -> (u16, Vec<u8>) {
    wire(EntitySpeedUpdate {
        unique_id,
        walk_speed: 50.0,
        run_speed,
    })
}

/// It sets out when he is more than 66 units away, is told a new way each time the
/// last one is nearly done, and stops at his side.
#[test]
fn a_pet_runs_after_its_owner_at_his_pace() {
    let (mut world, [(hero, _), (ada, _)], wolf) = pair();
    goes(&mut world, hero, 769, 1419);
    steps(&mut world, 27);
    assert_eq!(at(&world, wolf), (989.0, 1419.0, true));
    assert_eq!(opcodes(&frames(&mut world, ada)), [0xB021]);
    steps(&mut world, 3);
    let told = frames(&mut world, ada);
    assert_eq!(opcodes(&told), [0x30D0, 0xB021]);
    assert_eq!(told[0], speeds(wolf, 50.0));
    steps(&mut world, 150);
    assert_eq!(at(&world, wolf), (776.2, 1419.0, true));
    assert_eq!(opcodes(&frames(&mut world, ada)), [0xB021; 3]);
}

#[test]
fn a_pet_goes_around_corners_after_its_owner() {
    let (mut world, [(hero, _), _], wolf) = pair();
    goes(&mut world, hero, 869, 1419);
    steps(&mut world, 60);
    goes(&mut world, hero, 869, 1619);
    steps(&mut world, 60);
    let (x, z, _) = at(&world, wolf);
    assert!(x < 910.0 && z > 1430.0, "it is at {x}, {z}");
    steps(&mut world, 150);
    let (x, z, stands) = at(&world, wolf);
    let away = (x - 869.0).hypot(z - 1619.0);
    assert!(stands && away <= 66.0, "it is at {x}, {z}");
}

/// The wolf comes through three rooms of 40 units each.
#[test]
fn a_pet_runs_after_its_owner_in_a_dungeon() {
    let inside = |name, x| {
        let mut character = character(name, x, 1419.0);
        character.position.region = 0x8001;
        character
    };
    let mut hero = inside("Hero", 100.0);
    hero.bag = vec![Item::one(FLUTE, 7488)];
    let mut refdata = refdata();
    for x in [100.0, 60.0, 20.0] {
        let room = Position { x, ..hero.position };
        refdata.ground = refdata.ground.with_floor(room, 0.0, 8);
    }
    let (mut world, who) = shard(refdata, |_| {}, vec![hero, inside("Ada", 90.0)]);
    let wolf = called(&mut world, [who[0], who[1]]);
    world.player_mut(who[0].1).unwrap().character.position.x = 20.0;
    steps(&mut world, 90);
    assert_eq!(at(&world, wolf), (27.2, 1419.0, true));
}

/// From 80 units on it is faster than an owner who runs, and runs after one who
/// walks.
#[test]
fn a_pet_that_was_left_behind_makes_haste() {
    for (walks, fast) in [(false, 62.5), (true, 50.0)] {
        let (mut world, [(hero, uid), (ada, _)], wolf) = pair();
        send(&mut world, hero, CharacterActionRequest::gait(walks));
        world.companion_mut(wolf).unwrap().position.x = 1069.0;
        frames(&mut world, ada);
        steps(&mut world, 3);
        assert_eq!(frames(&mut world, ada)[0], speeds(wolf, fast));
        steps(&mut world, 30);
        let told = frames(&mut world, ada);
        let owner = world.player(uid).unwrap();
        let pace = if walks {
            owner.walk_speed
        } else {
            owner.run_speed
        };
        assert_eq!(told[0], speeds(wolf, pace));
        assert_eq!(opcodes(&told), [0x30D0, 0xB021]);
        steps(&mut world, 300);
        assert_eq!(at(&world, wolf), (976.2, 1419.0, true));
    }
}

/// Clients are told once where it runs and once where it stopped.
#[test]
fn a_pet_stands_at_a_wall_until_there_is_a_way() {
    let mut refdata = refdata();
    let wall = (Vec2::new(0.0, 1469.0), Vec2::new(1920.0, 1469.0));
    refdata.ground = Ground::ridges(REGION, |_| 0.0, vec![wall]);
    let mut hero = character("Hero", 969.0, 1419.0);
    hero.bag = vec![Item::one(FLUTE, 7488)];
    let cast = vec![hero, character("Ada", 979.0, 1419.0)];
    let (mut world, who) = shard(refdata, |_| {}, cast);
    let who = [who[0], who[1]];
    let wolf = called(&mut world, who);
    world.player_mut(who[0].1).unwrap().character.position.z = 1569.0;
    steps(&mut world, 60);
    let told = frames(&mut world, who[1].0);
    assert_eq!(opcodes(&told), [0x30D0, 0xB021, 0xB023]);
    let (_, z, stands) = at(&world, wolf);
    assert!(stands && (1468.0..1469.0).contains(&z), "it is at {z}");
}

/// From the next region it runs, though its owner does not see it there. From farther off it
/// comes into his sight (4), where one that he calls is put into the world (1).
#[test]
fn a_pet_two_regions_off_is_with_its_owner_at_once() {
    let (mut world, [(hero, uid), _], wolf) = pair();
    let place = world.player(uid).unwrap().character.position;
    let (x, z) = sector(REGION);
    let mut from = |off| {
        let region = region_id(x + off, z);
        world.bring_companion(wolf, Position { region, ..place });
        assert_eq!(opcodes(&frames(&mut world, hero)), [0x3016]);
        steps(&mut world, 3);
        let told = frames(&mut world, hero);
        let shown = told.iter().find(|(opcode, _)| *opcode == 0x3015);
        let how = shown.map(|(_, record)| record[record.len() - 1]);
        let is_there = world.companion(wolf).unwrap().position == place;
        (opcodes(&told), how, is_there)
    };
    assert_eq!(from(2), (vec![0x3015, 0xB023], Some(4), true));
    assert_eq!(from(1), (vec![], None, false));
}

/// It comes from beyond 60 units, and for its owner alone.
#[test]
fn a_pet_comes_when_it_is_called_back() {
    let (mut world, [(hero, _), (ada, _)], wolf) = pair();
    let back = PetActionRequest::Follow {
        pet_unique_id: wolf,
    };
    for (x, caller, comes) in [
        (1032.0, ada, false),
        (1029.0, hero, false),
        (1032.0, hero, true),
    ] {
        world.companion_mut(wolf).unwrap().position.x = x;
        steps(&mut world, 3);
        frames(&mut world, ada);
        send(&mut world, caller, back.clone());
        assert_eq!(at(&world, wolf).2, !comes, "from {x}");
        assert_eq!(frames(&mut world, ada).is_empty(), !comes);
    }
    steps(&mut world, 60);
    assert_eq!(at(&world, wolf), (976.2, 1419.0, true));
    assert_eq!(world.companion(wolf).unwrap().ref_id, WOLF);
}

/// Everybody around sees the trick, and only its owner can ask for it. The wolf
/// runs on meanwhile.
#[test]
fn a_pet_does_its_trick_for_its_owner() {
    let (mut world, [(hero, _), (ada, _)], wolf) = pair();
    world.companion_mut(wolf).unwrap().position.x = 1040.0;
    steps(&mut world, 3);
    frames(&mut world, ada);
    let trick = PetActionRequest::Charm {
        pet_unique_id: wolf,
    };
    send(&mut world, ada, trick.clone());
    assert_eq!(frames(&mut world, ada), []);
    frames(&mut world, hero);
    send(&mut world, hero, trick);
    let shown = wire(EmoteUpdate {
        unique_id: wolf,
        emote: EMOTE_CHARM,
    });
    for who in [hero, ada] {
        assert_eq!(frames(&mut world, who), [shown.clone()]);
    }
    assert!(!at(&world, wolf).2);
}
