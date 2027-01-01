//! Who goes about as somebody else: as whom, what that changes and what ends it. Hero, who holds
//! the essence of a Mangnyang, and Foe stand near the monsters of [`arena`].

use packets::agent::cape::CapeRequest;
use packets::agent::disguise::{DisguiseStarted, Figure, Mask};
use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::{CharacterActionRequest, HwanActionRequest};
use packets::agent::prelude::ItemUseRequest;

use super::others::cast as cast_at;
use super::*;
use crate::features::buff::cast::running;
use crate::features::combat::api::{barred, stands};
use crate::features::movement::api::{motion, mount, Motion};
use crate::features::testing::fight::{learn_for, refused, until_dead};
use crate::features::testing::{empty_shard, enter, found_party, horse_row, wire, HORSE};
use crate::placed::Dropped;
use crate::refdata::RefData;
use crate::registrar::Disguise;

/// SKILL_ETC_TRANS_MONSTER_01, which an essence gives.
const AS_A_MONSTER: &str = "7127 406 1 1 0 0 1000 17722 0 dura 900000 msch 1 0";

/// SKILL_EU_ROG_TRANSFORMA_MASK_A_01, which takes the essence of a monster of level 20 at most, and
/// one that takes only that of a monster below level 1.
const MASK: &str = "9440 602 1 2 0 1166 600000 486539264 52 mcap 20 10371";
const WEAK_MASK: &str = "9441 602 2 2 0 1166 600000 486539264 52 mcap 0 10371";

/// SKILL_EU_ROG_TRANSFORMA_DUPLE_A_01 and SKILL_EU_WARLOCK_CONFUSIONA_ILLUSION_A_01, here
/// without their weapons.
const DOUBLE: &str = "9451 604 1 2 0 500 20000 503316538 116 msch 2 60 dura 900000 skc 0 2 0";
const ILLUSION: &str = "11008 703 1 2 0 500 300000 16186 230 msch 3 50 dura 180000 skc 0 2 0";

/// The Tiger Woman, a unique monster, where the Mangnyang of [`MANGNYANG`] stands.
const TIGER: &str = "1954\t25000\t979.0\t0.0\t1419.0\r\n";

/// ITEM_ETC_TRANS_MONSTER, an essence, and its slot in the bag of Hero.
const ESSENCE: u32 = 10371;
const SLOT: u8 = 13;

fn data(npcpos: &str) -> RefData {
    let mut refdata = lair(npcpos, "0");
    refdata.add_characters(&horse_row()).unwrap();
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    let dead = [(22, "1"), (23, "1"), (29, "1"), (33, "1"), (68, "0")];
    let other = [(22, "1"), (23, "1"), (27, "1"), (28, "1")];
    let skills = [
        (AS_A_MONSTER, &[][..]),
        (MASK, &dead),
        (WEAK_MASK, &dead),
        (DOUBLE, &other),
        (ILLUSION, &[]),
    ];
    for (line, target) in skills {
        learn_for(&mut refdata, line, target);
    }
    let named = [(0, "1"), (1, "10371"), (2, "ITEM_ETC_TRANS_MONSTER")];
    let kind = [(9, "3"), (10, "2"), (11, "2"), (12, "0"), (13, "180000")];
    let essence = [&named[..], &kind, &[(119, "SKILL_7127")]].concat();
    refdata.add_items(&row(161, &essence)).unwrap();
    refdata
}

fn heroes() -> Vec<Character> {
    let essence = Item {
        mask: 1933,
        ..Item::new(SLOT, ESSENCE, 1)
    };
    let hero = Character {
        skills: vec![9440, 9441, 9451, 11008],
        bag: vec![essence],
        ..armed(character("Hero", 969.0, 1419.0))
    };
    vec![hero, armed(character("Foe", 974.0, 1419.0))]
}

/// The two in the game, with the monsters of `npcpos`; their sessions and uids.
fn two(npcpos: &str) -> (World, [(SessionId, u32); 2]) {
    let (world, all) = shard(data(npcpos), |_| {}, heroes());
    (world, all.try_into().expect("two characters"))
}

fn drink(world: &mut World, session: SessionId) {
    let essence = ItemUseRequest::Simple {
        slot: SLOT,
        type_id: 0x014C,
    };
    send(world, session, essence);
}

/// What lies there is Hero's at first and says which monster it was. That one has to be dead
/// [F OpenVSRO, e404152d5].
#[test]
fn the_essence_of_a_dead_monster_says_which_it_was() {
    let (mut world, [(a, _), _]) = two(MANGNYANG);
    let mob = world.monsters().next().unwrap().0;
    let why = refused(&mut world, a, cast_at(9440, mob));
    assert_eq!(why, Some(0x3006));
    until_dead(&mut world, a, mob);
    send(&mut world, a, cast_at(9440, mob));
    steps(&mut world, 90);
    let lying = world.ground_items().filter_map(|(_, lying)| {
        let Dropped::Item(item) = &lying.what else {
            return None;
        };
        Some((item.ref_id, item.mask, lying.owner.is_some()))
    });
    assert_eq!(lying.collect::<Vec<_>>(), [(ESSENCE, 1933, true)]);
}

/// Neither a unique monster nor one above the level of the skill has any for it
/// [F OpenVSRO, e404152d5].
#[test]
fn a_monster_that_is_too_strong_keeps_its_essence() {
    for (npcpos, skill, why) in [(TIGER, 9440, 0x3033), (MANGNYANG, 9441, 0x3035)] {
        let (mut world, [(a, _), _]) = two(npcpos);
        let mob = world.monsters().next().unwrap().0;
        world.monster_mut(mob).unwrap().hp = 0;
        assert_eq!(refused(&mut world, a, cast_at(skill, mob)), Some(why));
    }
}

/// Who sees Hero is told, and who comes later finds it in his record. Hero goes at the speed of
/// the monster.
#[test]
fn who_drinks_an_essence_goes_about_as_the_monster() {
    let mut world = empty_shard(data(""), |_| {}, heroes());
    let (a, hero) = enter(&mut world, "Hero");
    drink(&mut world, a);
    let mask = Mask {
        ref_id: 1933,
        figure: None,
    };
    let told = DisguiseStarted {
        unique_id: hero,
        mask: mask.clone(),
    };
    assert!(frames(&mut world, a).contains(&wire(told)));
    let player = world.player(hero).unwrap();
    assert_eq!((player.walk_speed, player.run_speed), (8.0, 22.0));
    assert!(player.character.bag.is_empty());
    let (b, _) = enter(&mut world, "Foe");
    let SpawnKind::Player { mask: shown, .. } = record(&mut world, b, hero).kind else {
        panic!("Hero is a player");
    };
    assert_eq!(shown, Some(mask));
}

/// It is the first attack of the Mangnyang and deals 5 to 10 times the level of Hero, whatever
/// he holds. Of his own skills he has none [F OpenVSRO, e404152d5].
#[test]
fn as_a_monster_he_has_its_blow() {
    let (mut world, [(a, hero), _]) = two(TIGER);
    drink(&mut world, a);
    assert_eq!(refused(&mut world, a, cast(11008)), Some(0x3030));
    let mob = world.monsters().next().unwrap().0;
    send(&mut world, a, attack(mob));
    let mut amounts = Vec::new();
    for (_, packet) in over(&mut world, a, 300) {
        let Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            skill_id,
            source,
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        }) = packet
        else {
            continue;
        };
        assert_eq!((skill_id, source), (160, hero));
        let hits = damage.entities.into_iter().flat_map(|struck| struck.hits);
        amounts.extend(hits.filter_map(|hit| match hit.effect {
            HitEffect::Damage { value, .. } => Some(value.amount),
            _ => None,
        }));
    }
    let as_it_should = amounts.iter().all(|amount| (50..100).contains(amount));
    assert!(!amounts.is_empty() && as_it_should, "{amounts:?}");
}

/// [F OpenVSRO, e404152d5].
#[test]
fn a_monster_neither_rages_nor_sits() {
    let (mut world, [(a, hero), _]) = two("");
    drink(&mut world, a);
    frames(&mut world, a);
    send(&mut world, a, HwanActionRequest::berserk());
    assert_eq!(frames(&mut world, a), [(0xB0A7, vec![2, 5, 0])]);
    send(&mut world, a, CharacterActionRequest { action: 4 });
    steps(&mut world, 60);
    assert!(motion(&world, hero) == Motion::Stands);
}

/// The buff ends with the looks [F OpenVSRO, e404152d5].
#[test]
fn who_mounts_is_itself_again() {
    let (mut world, [(a, hero), _]) = two("");
    drink(&mut world, a);
    assert_eq!(world.disguise(hero), Some(Disguise::Monster(1933)));
    mount(&mut world, hero, HORSE, 983);
    assert_eq!(world.disguise(hero), None);
    assert!(running(&world, hero).is_empty());
}

/// Who may strike whom and whom a monster goes for does not go by the looks.
#[test]
fn he_only_looks_like_a_monster() {
    let (mut world, [(a, hero), (_, foe)]) = two(MANGNYANG);
    let mob = world.monsters().next().unwrap().0;
    let minded = |world: &World| {
        let by_the_monster = stands(world, mob, hero).is_some();
        (by_the_monster, barred(world, foe, Some(hero)))
    };
    let before = minded(&world);
    drink(&mut world, a);
    assert!(before.0);
    assert_eq!(minded(&world), before);
}

/// The model, the build and what the other wears, until Hero strikes [F OpenVSRO, e404152d5].
#[test]
fn a_rogue_goes_about_as_another_until_he_strikes() {
    let (mut world, [(a, hero), (b, foe)]) = two(MANGNYANG);
    send(&mut world, a, cast_at(9451, foe));
    steps(&mut world, 60);
    let other = &world.player(foe).unwrap().character;
    let figure = Figure {
        scale: other.scale,
        worn: other.equipment.iter().map(|item| item.ref_id).collect(),
    };
    let mask = Mask {
        ref_id: other.ref_id,
        figure: Some(figure),
    };
    let told = DisguiseStarted {
        unique_id: hero,
        mask,
    };
    assert!(frames(&mut world, b).contains(&wire(told)));
    assert_eq!(world.disguise(hero), Some(Disguise::Character));
    let mob = world.monsters().next().unwrap().0;
    send(&mut world, a, attack(mob));
    steps(&mut world, 60);
    assert_eq!(world.disguise(hero), None);
}

/// Nor does who is above the level of the skill. Both are in one party, for outside of it nobody
/// without a cape can do anything for who wears one [F OpenVSRO, e404152d5].
#[test]
fn who_wears_a_cape_lends_nobody_his_looks() {
    let (mut world, [(a, hero), (b, foe)]) = two("");
    found_party(&mut world, &[(a, hero), (b, foe)], 0);
    let level = |world: &mut World, level| {
        world.player_mut(foe).unwrap().character.level = level;
    };
    level(&mut world, 61);
    assert_eq!(refused(&mut world, a, cast_at(9451, foe)), Some(0x3035));
    level(&mut world, 10);
    send(&mut world, b, CapeRequest { cape: 1 });
    steps(&mut world, 301);
    assert_eq!(refused(&mut world, a, cast_at(9451, foe)), Some(0x3039));
}

/// Nobody is told as whom, only of the buff.
#[test]
fn every_client_makes_up_by_itself_whom_a_warlock_looks_like() {
    let (mut world, [(a, hero), (b, _)]) = two("");
    send(&mut world, a, cast(11008));
    steps(&mut world, 60);
    assert_eq!(world.disguise(hero), Some(Disguise::Character));
    let seen = opcodes(&frames(&mut world, b));
    assert!(seen.contains(&0xB0BD) && !seen.contains(&0x3207));
}
