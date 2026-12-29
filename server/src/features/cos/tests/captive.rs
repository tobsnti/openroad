//! What a quest has a character catch. Here the test is the quest.

use packets::agent::ingame::MovementRequest;
use packets::agent::pet::{
    CosKind, MonsterCaught, StuckDistanceWarning, STUCK_REASON_QUEST_MONSTER,
};

use super::super::api::{catch, leads, part_with, Catch};
use crate::companion::Companion;
use crate::features::combat::api::kill;
use crate::features::testing::client::{drop_frames, select};
use crate::features::testing::fight::{lair, monster_row, MANGNYANG, MONSTERS};
use crate::features::testing::{
    character, frames, of, opcodes, row, send, shard, steps, teleport, wire,
};
use crate::registrar::{CaptiveLost, Registrar};
use crate::store::{Character, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// The model of [`MANGNYANG`], and one that nobody asks for.
const PREY: u32 = 1933;
const OTHER: u32 = 1954;
/// MOB_QT_01_DOWB_COS, a level 12 of the user's data, and how fast it runs.
const CAPTIVE: u32 = 14903;
const PACE: f32 = 55.0;

/// What the quests were told.
#[derive(Default)]
struct Lost(Vec<(u32, u32, CaptiveLost)>);

/// Hero, who is so far above his prey that he misses none, Ada, who looks on, and the monsters
/// that the rows `monsters` of `npcpos` put in the world.
fn scene(monsters: &str) -> (World, [(SessionId, u32); 2]) {
    let mut refdata = lair(monsters, "0");
    let model = [(1, "14903"), (2, "MOB_QT_01_DOWB_COS"), (9, "1"), (10, "2")];
    let kind = [(11, "3"), (12, "6"), (57, "12"), (59, "359"), (50, "20")];
    let speeds = [(46, "37"), (47, "55")];
    let captive = row(105, &[&model[..], &kind[..], &speeds[..]].concat());
    refdata.add_characters(&captive).unwrap();
    let hero = Character {
        level: 29,
        max_level: 29,
        ..character("Hero", 969.0, 1419.0)
    };
    let quest = |r: &mut Registrar| {
        r.state::<Lost>();
        r.on_captive_lost(|world, uid, model, why| {
            world.state_mut::<Lost>().0.push((uid, model, why));
        });
    };
    let cast = vec![hero, character("Ada", 989.0, 1419.0)];
    let (world, who) = shard(refdata, quest, cast);
    (world, [who[0], who[1]])
}

/// The unique id of the monster of the model `ref_id`.
fn monster(world: &World, ref_id: u32) -> u32 {
    let found = world.monsters().find(|(_, m)| m.ref_id == ref_id);
    found.expect("the monster is there").0
}

/// What the character `uid` leads.
fn captives(world: &World, uid: u32) -> Vec<(u32, &Companion)> {
    world.companions_of(uid).collect()
}

/// [`scene`] in which Hero has caught the Mangnyang, and the unique id of his captive.
fn caught() -> (World, [(SessionId, u32); 2], u32) {
    let (mut world, who) = scene(MANGNYANG);
    let (hero, uid) = who[0];
    let prey = monster(&world, PREY);
    select(&mut world, hero, prey);
    assert_eq!(catch(&mut world, uid, PREY, CAPTIVE), Catch::Caught);
    let captive = captives(&world, uid)[0].0;
    drop_frames(&mut world, &who);
    (world, who, captive)
}

/// It is gone without a death: nobody has EXP or loot of it, and its nest breeds another.
#[test]
fn a_caught_monster_goes_after_its_owner_from_where_it_stood() {
    let (mut world, who) = scene(MANGNYANG);
    let (hero, uid) = who[0];
    let prey = monster(&world, PREY);
    let there = world.monster(prey).unwrap().position;
    select(&mut world, hero, prey);
    drop_frames(&mut world, &who);
    assert_eq!(catch(&mut world, uid, PREY, CAPTIVE), Catch::Caught);
    let shown = wire(MonsterCaught {
        skill_object: 0,
        monster: prey,
    });
    for (session, _) in who {
        let told = frames(&mut world, session);
        assert_eq!(opcodes(&told), [0x330F, 0x3016, 0x3015]);
        assert_eq!(told[0], shown);
        assert_eq!(told[1].1, of(prey, &[]));
    }
    assert_eq!(world.monsters().count(), 0);
    let led = captives(&world, uid);
    let [(_, captive)] = led[..] else {
        panic!("Hero leads one");
    };
    assert_eq!((captive.kind, captive.ref_id), (CosKind::Captured, CAPTIVE));
    assert_eq!(captive.hp, 359);
    let at = captive.position;
    assert_eq!((at.region, at.x, at.z), (there.region, there.x, there.z));

    steps(&mut world, 120 * STEPS_PER_SECOND);
    assert_eq!(world.monsters().count(), 1);
}

/// Each stands before the next in the original's order.
#[test]
fn a_throw_that_cannot_hit_is_told_why() {
    let far = "1933\t25000\t1279.0\t0.0\t1419.0\r\n";
    let near = "1954\t25001\t979.0\t0.0\t1419.0\r\n";
    let (mut world, [(hero, uid), (_, ada)]) = scene(&[far, near].concat());
    let throw = |world: &mut World| catch(world, uid, PREY, CAPTIVE);
    assert_eq!(throw(&mut world), Catch::NoTarget);
    let prey = monster(&world, PREY);
    select(&mut world, hero, prey);
    assert_eq!(throw(&mut world), Catch::TooFar);
    for wrong in [monster(&world, OTHER), ada] {
        select(&mut world, hero, wrong);
        assert_eq!(throw(&mut world), Catch::OtherMonster);
    }
    assert_eq!(world.monsters().count(), 2);

    let hers = world.player_mut(uid).unwrap();
    hers.character.position.x += 100.0;
    select(&mut world, hero, prey);
    assert_eq!(throw(&mut world), Catch::Caught);
    assert_eq!(throw(&mut world), Catch::HasOne);
    assert_eq!(captives(&world, uid).len(), 1);
}

/// A throw that misses leaves the monster as it was, and the next may hit.
#[test]
fn a_monster_that_escapes_stays() {
    let (mut world, [(hero, uid), _]) = scene(MANGNYANG);
    world.player_mut(uid).unwrap().character.level = 1;
    let prey = monster(&world, PREY);
    select(&mut world, hero, prey);
    let throws = (0..100).map(|_| catch(&mut world, uid, PREY, CAPTIVE));
    let throws: Vec<Catch> = throws.take_while(|c| *c != Catch::HasOne).collect();
    let (last, missed) = throws.split_last().expect("Hero threw");
    assert_eq!(*last, Catch::Caught);
    assert!(missed.iter().all(|throw| *throw == Catch::Escaped));
}

/// It keeps to its own pace, however fast its owner is, who gets no further from it than 300
/// and may come back.
#[test]
fn an_owner_has_to_wait_for_its_captive() {
    let (mut world, [(hero, uid), _], captive) = caught();
    let walks = |world: &mut World, by: f32| {
        let Position { region, x, z, .. } = world.player(uid).unwrap().character.position;
        let (x, y, z) = ((x + by) as i32, 0, z as i32);
        send(world, hero, MovementRequest::ToLocation { region, x, y, z });
        steps(world, STEPS_PER_SECOND);
        let told = frames(world, hero).into_iter();
        let held = wire(StuckDistanceWarning {
            reason: STUCK_REASON_QUEST_MONSTER,
        });
        told.filter(|frame| *frame == held).count()
    };
    let caught_at = world.companion(captive).unwrap().position.x;
    assert_eq!(walks(&mut world, -90.0), 0);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    let follower = world.companion(captive).unwrap();
    assert!(follower.position.x < caught_at);
    assert_eq!(follower.speed, PACE);

    let owner = world.player(uid).unwrap().character.position;
    let follower = world.companion_mut(captive).unwrap();
    (follower.position, follower.walk) = (owner, None);
    follower.position.x -= 350.0;
    assert_eq!(walks(&mut world, 20.0), 1);
    assert_eq!(walks(&mut world, -20.0), 0);
}

/// No body stays of it, and its owner may catch another.
#[test]
fn a_captive_that_is_killed_is_lost() {
    let (mut world, [(hero, uid), (ada, _)], captive) = caught();
    world.companion_mut(captive).unwrap().hp = 0;
    steps(&mut world, 1);
    let told = frames(&mut world, hero);
    let of_it = told
        .iter()
        .filter(|(_, body)| body.starts_with(&of(captive, &[])));
    let of_it: Vec<_> = of_it.cloned().collect();
    assert_eq!(opcodes(&of_it), [0x30C9, 0x3016]);
    assert_eq!(of_it[0].1, of(captive, &[1]));
    let seen = frames(&mut world, ada);
    assert!(seen.contains(&(0x3016, of(captive, &[]))));
    assert!(!leads(&world, uid, CAPTIVE));
    let lost = &world.state::<Lost>().0;
    assert_eq!(lost[..], [(uid, CAPTIVE, CaptiveLost::Died)]);
}

#[test]
fn a_captive_goes_with_the_death_of_its_owner() {
    let (mut world, [(_, uid), _], captive) = caught();
    assert!(kill(&mut world, uid));
    assert!(world.companion(captive).is_none());
    let lost = &world.state::<Lost>().0;
    assert_eq!(lost[..], [(uid, CAPTIVE, CaptiveLost::OwnerDied)]);
}

/// The quest is not over by that, and is told of nothing.
#[test]
fn a_captive_stays_behind_for_good_when_its_owner_leaves_the_place() {
    let (mut world, [(hero, _), _], captive) = caught();
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    assert!(world.companion(captive).is_none());
    assert!(!leads(&world, uid, CAPTIVE));
    assert!(world.state::<Lost>().0.is_empty());
}

/// So the quest takes it when it is over.
#[test]
fn a_captive_that_is_let_go_is_gone_without_a_loss() {
    let (mut world, [(hero, uid), _], captive) = caught();
    part_with(&mut world, uid, CAPTIVE + 1);
    assert!(leads(&world, uid, CAPTIVE));
    part_with(&mut world, uid, CAPTIVE);
    assert_eq!(
        frames(&mut world, hero),
        [(0x30C9, of(captive, &[1])), (0x3016, of(captive, &[]))]
    );
    assert!(world.state::<Lost>().0.is_empty());
}
