//! What the passive skills of a character add to its values, and with which gear.

use crate::boosts::Value;
use crate::features::testing::fight::learn;
use crate::features::testing::{character, row, shard};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::values::{maxima, now};
use crate::world::World;

/// Hero, who learned `skills` ([`learn`]) and wears a piece of each kind of `gear`, by its slot,
/// TypeID3 and TypeID4. A wear of 1 breaks any of them. The world and his uid.
fn practised(skills: &str, gear: &[(u8, u8, u8)]) -> (World, u32) {
    let mut refdata = RefData::default();
    let mut equipment = Vec::new();
    for (slot, kind, of) in gear {
        let id = 100 + u32::from(*slot);
        let [own, kind, of] = [id, u32::from(*kind), u32::from(*of)].map(|n| n.to_string());
        let class = [(9, "3"), (10, "1"), (11, &*kind), (12, &*of)];
        let own = [(1, &*own), (63, "1")];
        refdata
            .add_items(&row(160, &[&own[..], &class[..]].concat()))
            .unwrap();
        equipment.push(Item::one(*slot, id));
    }
    let hero = Character {
        skills: learn(&mut refdata, skills),
        equipment,
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    (world, cast[0].1)
}

/// What is kept of the values is counted again after the character wears less, breaks a piece
/// or learns a skill, but not after it loses HP or MP. That it is right wherever else a
/// character changes is asserted each time it is asked for ([`World::boosts`]).
#[test]
fn the_values_follow_the_character() {
    let skills = "\
        39 194 1 0 0 0 0 0 0 br 15 2 reqi 4 1\n\
        89 236 1 0 0 0 0 0 0 hr 9 0";
    let (mut world, uid) = practised(skills, &[(7, 4, 1)]);
    let adds = |world: &World| {
        let values = [Value::PhyBlock, Value::Hit];
        values.map(|value| world.boosts(uid).on(value, 0.0))
    };
    let now = |world: &mut World, change: &dyn Fn(&mut Character)| {
        change(&mut world.player_mut(uid).unwrap().character);
        adds(world)
    };
    assert_eq!(adds(&world), [2.0, 9.0]);
    let (hp, mp) = world.vitals_mut(uid).unwrap();
    (*hp, *mp) = (1, 1);
    assert_eq!(adds(&world), [2.0, 9.0]);
    assert_eq!(now(&mut world, &|c| c.equipment[0].wear = 1), [0.0, 9.0]);
    assert_eq!(now(&mut world, &|c| c.equipment[0].wear = 0), [2.0, 9.0]);
    let forget = |c: &mut Character| c.skills.truncate(1);
    assert_eq!(now(&mut world, &forget), [2.0, 0.0]);
    assert_eq!(now(&mut world, &|c| c.equipment.clear()), [0.0, 0.0]);
}

/// The first levels of five Chinese passive skills: SKILL_CH_SPEAR_PASSIVE_A_01, _WATER_,
/// _BOW_, _LIGHTNING_ and _COLD_. A level 10 character has 239 HP and MP and an HR and an ER
/// of 20 without them.
#[test]
fn a_passive_skill_adds_to_the_values() {
    let skills = "\
        69 215 1 0 0 0 0 0 0 hpi 102 0\n\
        159 306 1 0 0 0 0 0 0 mpi 102 0\n\
        89 236 1 0 0 0 0 0 0 hr 9 0\n\
        123 270 1 0 0 0 0 0 0 er 9 0\n\
        106 253 1 0 0 0 0 0 0 defp 2 0 0";
    let (world, uid) = practised(skills, &[]);
    let c = &world.player(uid).unwrap().character;
    assert_eq!(maxima(c, &world.boosts(uid)), (341, 341));
    let v = now(&world, uid);
    let defenses = (v.phy_defense, v.mag_defense);
    assert_eq!((v.hit, v.parry, defenses), (29, 29, (2.0, 0.0)));
}

/// SKILL_CH_SWORD_PASSIVE_A_01 blocks 2 percent with a shield alone, and not with a broken
/// one; SKILL_EU_WARRIOR_TWOHANDP_CRITICALUP_A_01 and _SHIELDP_CRITICALDOWN_A_01 count with
/// their weapon in the hand.
#[test]
fn a_passive_skill_counts_with_its_gear() {
    let skills = "\
        39 194 1 0 0 0 0 0 0 br 15 2 reqi 4 1\n\
        8885 562 1 0 0 0 0 0 0 cr 2 0 reqi 6 8\n\
        8661 553 1 0 0 0 0 0 0 dcri 14 reqi 6 7";
    let of = |gear: &[(u8, u8, u8)]| {
        let (world, uid) = practised(skills, gear);
        let values = [Value::PhyBlock, Value::Critical, Value::IgnoreCritical];
        (
            values.map(|value| world.boosts(uid).on(value, 0.0)),
            world,
            uid,
        )
    };
    assert_eq!(of(&[]).0, [0.0, 0.0, 0.0]);
    assert_eq!(of(&[(6, 6, 8)]).0, [0.0, 2.0, 0.0]);
    let (adds, mut world, uid) = of(&[(6, 6, 7), (7, 4, 1)]);
    assert_eq!(adds, [2.0, 0.0, 14.0]);
    let equipment = &mut world.player_mut(uid).unwrap().character.equipment;
    let shield = equipment.iter_mut().find(|item| item.slot == 7);
    shield.unwrap().wear = 1;
    assert_eq!(world.boosts(uid).on(Value::PhyBlock, 0.0), 0.0);
}

/// SKILL_EU_CLERIC_GLORYP_PHYSICAL_A_01 asks for a set of light armour and the cleric's rod:
/// a set of robes, a piece less or another weapon will not do.
#[test]
fn a_passive_skill_may_ask_for_a_set_and_a_weapon() {
    let skill = "11852 795 1 0 0 0 0 0 0 defp 9 0 0 reqi 10 0 reqi 6 15 reqn";
    let adds = |kind, pieces, weapon| {
        let set = (0..pieces).map(|slot| (slot, kind, slot + 1));
        let gear: Vec<_> = set.chain([(6, 6, weapon)]).collect();
        let (world, uid) = practised(skill, &gear);
        world.boosts(uid).on(Value::PhyDefense, 0.0)
    };
    assert_eq!(adds(10, 6, 15), 9.0);
    assert_eq!([adds(9, 6, 15), adds(10, 5, 15), adds(10, 6, 14)], [0.0; 3]);
}
