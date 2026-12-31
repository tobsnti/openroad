//! A wolf in a fight.

use packets::agent::cape::CapeRequest;
use packets::agent::ingame::{LIFE_STATE_DEAD, STATE_KIND_LIFE};
use packets::agent::pet::PetActionRequest;

use super::pets::{call, stored, with_pets, FLUTE};
use crate::companion::Task;
use crate::features::testing::fight::{
    add_robbers, armed, attack, lair, lair_with, MANGNYANG, THIEF,
};
use crate::features::testing::transport::add_transport;
use crate::features::testing::{character, frames, opcodes, row, send, shard, steps, REGION};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// For how many steps a pet that came up is spared.
pub(super) const SPARED: u64 = 180;

/// Hero at x `x` with his wolf, which came up 20 units east of him, Ada, who sees both,
/// and the Mangnyang at x 979. There are the suits of the jobs.
pub(super) fn scene(x: f32) -> (World, [(SessionId, u32); 2], u32, u32) {
    scene_in(lair(MANGNYANG, "0"), x)
}

fn scene_in(lair: RefData, x: f32) -> (World, [(SessionId, u32); 2], u32, u32) {
    let mut refdata = with_pets(lair);
    add_robbers(&mut refdata);
    add_transport(&mut refdata, "99");
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    let kind = [(1, "3824"), (7, "1"), (8, "2"), (14, "1566")];
    let reach = [(21, "10"), (22, "1"), (66, "100"), (67, "80")];
    let hit = ["6386804", "5", "104", "23", "25", "104", "28003", "2", "1"];
    let hit: Vec<_> = (69..).zip(hit).collect();
    let bite = row(119, &[&kind[..], &reach[..], &hit[..]].concat());
    refdata.add_skills(&bite).unwrap();
    let hero = Character {
        bag: vec![Item::one(FLUTE, 7488)],
        ..character("Hero", x, 1419.0)
    };
    let cast = vec![hero, character("Ada", 969.0, 1449.0)];
    let (mut world, who) = shard(refdata, |_| {}, cast);
    call(&mut world, who[0].0, FLUTE);
    let wolf = world.companions_of(who[0].1).next();
    let wolf = wolf.expect("the flute calls one").0;
    let mob = world.monsters().next().unwrap().0;
    for (session, _) in &who {
        frames(&mut world, *session);
    }
    (world, [who[0], who[1]], wolf, mob)
}

/// Hero sends `pet` at `target`.
pub(super) fn sends(world: &mut World, hero: SessionId, pet: u32, target: u32) {
    let attack = PetActionRequest::Attack {
        pet_unique_id: pet,
        target_unique_id: target,
    };
    send(world, hero, attack);
}

/// Until `mob` is dead.
pub(super) fn kills(world: &mut World, mob: u32) {
    while world.monster(mob).is_some_and(|monster| monster.hp > 0) {
        steps(world, 1);
        assert!(world.steps() < SPARED + 1000, "it kills it");
    }
}

/// What `session` was sent with the opcode `opcode`.
pub(super) fn told(world: &mut World, session: SessionId, opcode: u16) -> Vec<Vec<u8>> {
    let told = frames(world, session).into_iter();
    told.filter(|frame| frame.0 == opcode)
        .map(|frame| frame.1)
        .collect()
}

/// It goes for Ada once she wears another cape than Hero, and not before.
#[test]
fn a_wolf_is_sent_at_a_foe() {
    let (mut world, [(hero, _), (ada, foe)], wolf, _) = scene(969.0);
    steps(&mut world, SPARED);
    let hp = |world: &World| world.player(foe).unwrap().character.hp;
    let full = hp(&world);
    for foes in [false, true] {
        sends(&mut world, hero, wolf, foe);
        assert_eq!(told(&mut world, hero, 0xB0C5).is_empty(), foes);
        steps(&mut world, 300);
        assert_eq!(hp(&world) < full, foes);
        for (session, cape) in [(hero, 1), (ada, 2)] {
            send(&mut world, session, CapeRequest { cape });
        }
        steps(&mut world, 300);
    }
}

/// In its first 6 s a pet neither fights nor is fought; after them it goes for the
/// Mangnyang until that is dead, and the EXP is Hero's.
#[test]
fn a_wolf_fights_what_it_is_sent_at_until_that_is_dead() {
    let (mut world, [(hero, uid), _], wolf, mob) = scene(969.0);
    sends(&mut world, hero, wolf, mob);
    let too_new = [&[2, 2, 0x09, 0x30][..], &wolf.to_le_bytes()].concat();
    assert_eq!(told(&mut world, hero, 0xB0C5), [too_new]);

    steps(&mut world, SPARED);
    sends(&mut world, hero, wolf, mob);
    assert_eq!(world.companion(wolf).unwrap().task, Task::Fights(mob));
    let exp = world.player(uid).unwrap().character.exp;
    kills(&mut world, mob);
    assert!(world.player(uid).unwrap().character.exp > exp);
    steps(&mut world, 60);
    assert_eq!(world.companion(wolf).unwrap().task, Task::Follows);
}

/// It is not sent at whom Hero may not strike: a robber, while he wears no suit.
#[test]
fn a_wolf_leaves_a_robber_alone_as_hero_must() {
    let (mut world, [(hero, _), _], wolf, _) = scene(969.0);
    let at = world.companion(wolf).unwrap().position;
    let robber = world.place_monster(THIEF, at).unwrap();
    steps(&mut world, SPARED);
    sends(&mut world, hero, wolf, robber);
    let refused = [&[2, 2, 0x06, 0x30][..], &wolf.to_le_bytes()].concat();
    assert_eq!(told(&mut world, hero, 0xB0C5), [refused]);
    assert_eq!(world.companion(wolf).unwrap().task, Task::Follows);
}

/// From 179 units away it runs up to 0.8 of its reach, 15.2 units from the Mangnyang,
/// and strikes there.
#[test]
fn a_wolf_runs_to_what_it_fights() {
    let (mut world, [(hero, _), (ada, _)], wolf, mob) = scene(780.0);
    steps(&mut world, SPARED);
    sends(&mut world, hero, wolf, mob);
    frames(&mut world, ada);
    steps(&mut world, 60);
    assert_eq!(opcodes(&frames(&mut world, ada)), [0xB021]);
    steps(&mut world, 15);
    let there = world.companion(wolf).unwrap();
    assert!((there.position.x - (979.0 - 15.2)).abs() < 0.5);
    assert!(there.walk.is_none());
    assert!(!told(&mut world, ada, 0xB070).is_empty());
}

/// The Mangnyang turns on the wolf, not on Hero, and only Hero is told of its HP.
/// Without a hit it regains 5 of its 360 HP in 4 s.
#[test]
fn a_monster_strikes_the_wolf_that_struck_it() {
    let (mut world, [(hero, uid), (ada, _)], wolf, mob) = scene(969.0);
    world.monster_mut(mob).unwrap().hp = 10_000;
    steps(&mut world, SPARED);
    sends(&mut world, hero, wolf, mob);
    let full = world.player(uid).unwrap().character.hp;
    frames(&mut world, ada);
    steps(&mut world, 60);
    assert!(world.companion(wolf).unwrap().hp < 360);
    assert_eq!(world.player(uid).unwrap().character.hp, full);
    assert!(!told(&mut world, hero, 0x3057).is_empty());
    assert_eq!(told(&mut world, ada, 0x3057), Vec::<Vec<u8>>::new());

    world.monster_mut(mob).unwrap().hp = 1;
    kills(&mut world, mob);
    world.companion_mut(wolf).unwrap().hp = 100;
    steps(&mut world, 120);
    assert_eq!(world.companion(wolf).unwrap().hp, 105);
}

/// The area of a blow at Hero takes in his wolf, and Ada, who is out of it, stays whole.
#[test]
fn an_area_takes_in_the_wolf_with_its_owner() {
    let circle = lair_with(MANGNYANG, "0", "6645362 1 2 15 8 0 24");
    let (mut world, [(hero, uid), (_, ada)], wolf, mob) = scene_in(circle, 969.0);
    let his = &mut world.player_mut(uid).unwrap().character;
    *his = armed(his.clone());
    world.monster_mut(mob).unwrap().hp = 10_000;
    steps(&mut world, SPARED);
    let hp = |world: &World| [uid, ada].map(|uid| world.player(uid).unwrap().character.hp);
    let full = hp(&world);
    send(&mut world, hero, attack(mob));
    while hp(&world) == full {
        assert_eq!(world.companion(wolf).unwrap().hp, 360);
        assert!(world.steps() < SPARED + 300, "it strikes back");
        world.step();
    }
    assert!(world.companion(wolf).unwrap().hp < 360);
    assert_eq!(hp(&world)[1], full[1]);
}

/// Its body lies there for 5 s, and until something wakes it, it cannot be called.
#[test]
fn a_wolf_dies_and_its_flute_calls_it_no_more() {
    let (mut world, [(hero, uid), (ada, _)], wolf, mob) = scene(969.0);
    world.monster_mut(mob).unwrap().hp = 10_000;
    steps(&mut world, SPARED);
    sends(&mut world, hero, wolf, mob);
    world.companion_mut(wolf).unwrap().hp = 1;
    let mut hers = Vec::new();
    while stored(&mut world, uid, FLUTE).hp > 0 {
        frames(&mut world, hero);
        steps(&mut world, 1);
        hers.extend(frames(&mut world, ada));
        assert!(world.steps() < SPARED + 300, "one hit kills it");
    }
    let dead = [&wolf.to_le_bytes()[..], &[STATE_KIND_LIFE, LIFE_STATE_DEAD]].concat();
    assert!(hers.contains(&(0x30BF, dead)));
    let his = frames(&mut world, hero);
    let his: Vec<_> = his.iter().map(|frame| frame.0).collect();
    assert!(his.ends_with(&[0x3040, 0x30C9]), "{his:04X?}");
    assert_eq!(
        call(&mut world, hero, FLUTE),
        [(0xB04C, vec![2, 0xA4, 0x18])]
    );

    steps(&mut world, 150);
    assert_eq!(told(&mut world, ada, 0x3016), [wolf.to_le_bytes()]);
}
