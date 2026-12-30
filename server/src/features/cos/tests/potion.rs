//! A wolf with the potion of growth.

use packets::agent::character_data::{ActiveBuff, CosExtra, ItemTypeData};
use packets::agent::item_param::param_code;

use super::super::potion::Potion;
use super::battle;
use super::pets::{call, called, refdata, scene_with, stored, told, FLUTE, SCROLL};
use super::*;
use crate::clock::unix_now;
use crate::features::testing::fight::learn_one;
use crate::features::testing::scene::{item, BLADE};
use crate::features::testing::{on_store, record};
use crate::world::World;

/// ITEM_MALL_PET_GROWTH_POTION and its skill, which works for half an hour, and
/// ITEM_EVENT_30EXP, which gives a character 30 % more EXP.
const POTION: u32 = 22712;
pub(super) const GROWTH: u32 = 29726;
pub(super) const EVENT_EXP: u32 = 24488;

pub(super) fn add_potion(refdata: &mut RefData) {
    let exp = param_code::EXP.to_string();
    let potion = [
        (1, "22712"),
        (11, "13"),
        (12, "15"),
        (33, "5"),
        (120, "1"),
        (121, "[PSU1:SKILL_29726,0]"),
    ];
    let event = [
        (1, "24488"),
        (11, "3"),
        (12, "10"),
        (118, "1200"),
        (120, &*exp),
        (122, "30"),
        (124, "1"),
    ];
    for rest in [&potion[..], &event] {
        let one = [&[(9, "3"), (10, "3"), (57, "10")][..], rest].concat();
        refdata.add_items(&row(161, &one)).unwrap();
    }
    let skill = "29726 848 1 1 0 0 1000 0 0 dura 1800000 expi 0 100";
    learn_one(refdata, skill, false);
}

fn on_the_wolf(ends: u64) -> Option<Potion> {
    Some(Potion {
        skill: GROWTH,
        ends,
        instance: 1,
    })
}

/// In turn: a worn slot, what calls no pet, a flute that has not called, the scroll of a
/// rabbit, a level that is too low.
#[test]
fn a_potion_is_for_a_wolf_that_is_out() {
    let mut scene = scene_with(&[item(13, POTION, 1), item(14, BLADE, 1)]);
    called(&mut scene, SCROLL);
    let script = "
        A> 704C 0D EC7E 0C
        A< B04C 02 0300
        A> 704C 0D EC7E 0E
        A< B04C 02 B818
        A> 704C 0D EC7E 17
        A< B04C 02 B818
        A> 704C 0D EC7E 18
        A< B04C 02 0300
    ";
    scene.play(script);
    let uid = scene.who[0].1;
    scene.world.player_mut(uid).unwrap().character.level = 4;
    scene.play("A> 704C 0D EC7E 17\nA< B04C 02 6C18");
}

/// Built from what the original writes [F OpenVSRO, e404152d5]; no capture shows it [U].
#[test]
fn a_potion_works_for_half_an_hour() {
    let mut scene = scene_with(&[item(13, POTION, 2)]);
    let wolf = called(&mut scene, FLUTE);
    let ((hero, uid), (ada, _)) = (scene.who[0], scene.who[1]);
    let world = &mut scene.world;
    let drink = |world: &mut World| {
        world.receive(hero, 0x704C, vec![13, 0xEC, 0x7E, FLUTE].into());
        frames(world, hero)
    };
    let told = drink(world);
    let instance = stored(world, uid, FLUTE).potion.unwrap().instance;
    let [pet, on_it] = [wolf, instance].map(u32::to_le_bytes);
    let added = [&pet[..], &[0x1E, 0x74, 0, 0], &on_it].concat();
    assert_eq!(opcodes(&told), [0xB04C, 0x305C, 0xB0BD, 0x3206]);
    assert_eq!(told[2].1, added);
    let (whose, ms) = told[3].1.split_at(9);
    assert_eq!(whose, [&[8][..], &pet, &on_it].concat());
    let ms = u32::from_le_bytes(ms.try_into().unwrap());
    assert!((1_795_000..=1_800_000).contains(&ms), "{ms}");
    assert_eq!(battle::told(world, ada, 0xB0BD), [added]);
    assert_eq!(drink(world), [(0xB04C, vec![2, 0x94, 0x18])]);

    stored(world, uid, FLUTE).potion.as_mut().unwrap().ends = unix_now();
    steps(world, STEPS_PER_SECOND);
    let ended = [&[1][..], &on_it].concat();
    for session in [hero, ada] {
        assert_eq!(battle::told(world, session, 0xB072), [&ended[..]]);
    }
    assert!(stored(world, uid, FLUTE).potion.is_none());
}

/// Its time runs on while the wolf is in its flute, which tells of it.
#[test]
fn a_potion_works_yet_on_a_wolf_that_comes_back() {
    let mut scene = scene_with(&[]);
    let wolf = called(&mut scene, FLUTE);
    let ((hero, uid), (ada, _)) = (scene.who[0], scene.who[1]);
    let world = &mut scene.world;
    let ends = unix_now() + 600;
    stored(world, uid, FLUTE).potion = on_the_wolf(ends);
    world.receive(hero, 0x7116, wolf.to_le_bytes().to_vec().into());
    let sent = call(world, hero, FLUTE);
    let shown = [0xB04C, 0x305C, 0x3040, 0x3015, 0x30C8, 0x3206];
    assert_eq!(opcodes(&sent), shown);
    let wolf = world.companions_of(uid).next().unwrap().0;
    let on_it = ActiveBuff {
        ref_skill_id: GROWTH,
        buff_instance_id: stored(world, uid, FLUTE).potion.unwrap().instance,
        holder: None,
    };
    assert_eq!(sent[5].1[5..9], on_it.buff_instance_id.to_le_bytes());
    assert_eq!(record(world, ada, wolf).state.unwrap().buffs, [on_it]);

    teleport(world, hero, 1000.0, 1419.0);
    let sent = frames(world, hero);
    let ItemTypeData::CosPet { extras, .. } = told(world, &sent, FLUTE) else {
        panic!("the flute calls a pet");
    };
    let extras = extras.unwrap();
    let [CosExtra {
        kind, id, seconds, ..
    }] = extras[..]
    else {
        panic!("the wolf had one potion: {extras:?}");
    };
    assert_eq!((kind, id), (CosExtra::SKILL, GROWTH));
    assert!((595..=600).contains(&seconds), "{seconds}");

    world.disconnect(hero);
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (hero, uid) = enter(&mut world, "Hero");
    let potion = stored(&mut world, uid, FLUTE).potion.unwrap();
    assert_eq!((potion.skill, potion.ends), (GROWTH, ends));
    stored(&mut world, uid, FLUTE).potion = on_the_wolf(unix_now());
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    assert!(stored(&mut world, uid, FLUTE).potion.is_none());
}
