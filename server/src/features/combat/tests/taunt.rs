//! What threatens a monster more than it hurts, and what hurts more who has a state, in-process.

use packets::agent::ingame::ObjectActionUpdate;
use packets::Packet;

use super::super::attack::resolve;
use super::kill::novice;
use super::skill;
use crate::features::testing::fight::{arena, armed, attack, lair, learn, over, MANGNYANG};
use crate::features::testing::{character, frames, of, send, shard, steps};
use crate::refdata::Taunt;
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_EU_WARRIOR_FRENZYA_TOUNT_A_01, for 0 MP and any weapon.
const TAUNT: &str = "8422 536 1 2 0 1000 4000 0 0 tnt2 1016 0 pwtt 2000";

/// Each hit raises again what those before threatened with [F OpenVSRO, e404152d5].
#[test]
fn a_taunt_grows_with_each_hit() {
    let taunt = Taunt {
        percent: 150,
        adds: 100,
        ..Taunt::default()
    };
    assert_eq!(taunt.threat([40]), 200);
    assert_eq!(taunt.threat([40, 40, 40]), 1950);
    assert_eq!(taunt.threat([0]), 102);
    assert_eq!(Taunt::default().threat([7, 8]), 15);
}

/// Whom `mob` strikes in the next 5 s.
fn struck(world: &mut World, session: SessionId, mob: u32) -> Vec<u32> {
    let target = |(_, packet): &(u64, Packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, target, .. }) => {
            (*source == mob).then_some(*target)
        }
        _ => None,
    };
    let seen = over(world, session, 150);
    seen.iter().filter_map(target).collect()
}

/// A Mangnyang fights Second, who strikes it, until Hero taunts it: his hit says of no damage
/// and of no state, and the monster fights him, though Second strikes on.
#[test]
fn a_monster_turns_to_who_taunts_it() {
    let mut refdata = lair(MANGNYANG, "0");
    let hero = Character {
        skills: learn(&mut refdata, TAUNT),
        ..armed(novice())
    };
    let second = armed(character("Second", 989.0, 1419.0));
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero, second]);
    let [(a, hero), (b, second)] = cast[..] else {
        panic!("two characters")
    };
    let (mob, _) = world.monsters().next().expect("it is placed");
    world.monster_mut(mob).unwrap().hp = 9999;
    send(&mut world, b, attack(mob));
    let before = struck(&mut world, b, mob);
    assert!(!before.is_empty() && before.iter().all(|uid| *uid == second));

    send(&mut world, a, skill::cast(8422, mob));
    steps(&mut world, 2);
    let nothing = [&[1, 1][..], &of(mob, &[0, 1, 0, 0, 0, 0, 0, 0, 0])].concat();
    let taunt = |(opcode, body): &(u16, Vec<u8>)| *opcode == 0xB070 && body.ends_with(&nothing);
    assert!(frames(&mut world, b).iter().any(taunt));
    let after = struck(&mut world, b, mob);
    assert!(!after.is_empty() && after.iter().all(|uid| *uid == hero));
}

/// The weapon in the hand adds its share to a taunt, bare hands add nothing.
#[test]
fn a_taunt_has_a_share_of_the_weapon() {
    let adds = |hold: fn(Character) -> Character| {
        let mut refdata = arena(MANGNYANG);
        let hero = Character {
            skills: learn(&mut refdata, TAUNT),
            ..novice()
        };
        let (world, cast) = shard(refdata, |_| {}, vec![hold(hero)]);
        resolve(&world, cast[0].1, Some(8422)).unwrap().taunt.adds
    };
    assert_eq!(adds(|bare| bare), 1016);
    assert!(adds(armed) > 1016);
}

/// SKILL_EU_WARRIOR_TWOHANDA_CHARGE_A_01, weaker, takes half as much again off who has a state of the
/// mask in its `'atca'`, here the frostbite (2) of a touch.
#[test]
fn a_hit_takes_more_off_who_has_a_state_of_its_mask() {
    let taken = |mask: u32| {
        let mut refdata = arena(MANGNYANG);
        let skills = format!(
            "96 243 1 2 0 1000 4000 822083584 0 fb 44 100 tant 118 0
8963 566 1 2 0 1000 0 0 0 att 5 150 66 81 0 atca {mask} 50"
        );
        let hero = Character {
            skills: learn(&mut refdata, &skills),
            ..armed(novice())
        };
        let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
        let session = cast[0].0;
        let (mob, _) = world.monsters().next().expect("it is placed");
        world.monster_mut(mob).unwrap().hp = 9999;
        send(&mut world, session, skill::cast(96, mob));
        steps(&mut world, 60);
        let hp = |world: &World| world.monster(mob).unwrap().hp;
        let before = hp(&world);
        send(&mut world, session, skill::cast(8963, mob));
        for _ in 0..90 {
            world.step();
            if hp(&world) < before {
                return before - hp(&world);
            }
        }
        panic!("it does not hit");
    };
    let (named, other) = (taken(2), taken(4));
    assert!(named.abs_diff(other * 3 / 2) <= 1, "{named} and {other}");
}
