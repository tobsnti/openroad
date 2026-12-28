//! A bleeding and a slowness: what they do to a monster, and beside other states.

use packets::agent::ingame::EntityHwanSpeedUpdate;
use packets::Packet;

use super::super::ailment::{bring, news};
use super::super::target::guard;
use super::ailment::FROSTBITE;
use super::kill::novice;
use super::TIGER;
use crate::features::testing::fight::{against, arena, learn, over};
use crate::features::testing::steps;
use crate::refdata::AttackSkill;
use crate::world::{SessionId, World};

/// The bleeding of SKILL_CH_SWORD_SMASH_D_01, a slowness as spears bring it and a stun, each
/// at every hit, as imbues.
pub(super) const BLEEDING: &str =
    "124 271 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 bl 30000 100 8 156 20";
const SLOW: &str = "125 272 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 sl 20000 100 10";
const STUNS: &str = "126 273 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 st 5000 100 9";

/// Hero and a tiger: the world, its session, both uids and the skills of `lines`.
fn before_a_tiger(lines: &[&str]) -> (World, SessionId, [u32; 2], Vec<u32>) {
    let mut refdata = arena(TIGER);
    let skills = learn(&mut refdata, &lines.join("\n"));
    let (world, session, hero, tiger) = against(refdata, novice());
    (world, session, [hero, tiger], skills)
}

/// What `uid` sets against a physical and a magical hit.
pub(super) fn defenses(world: &World, uid: u32) -> [f32; 2] {
    [false, true].map(|magical| {
        let skill = AttackSkill {
            magical,
            ..AttackSkill::default()
        };
        guard(world, uid, &skill).defense
    })
}

/// The numbers that a state takes (0x3058) among what `session` is sent in `steps` steps.
fn taken(world: &mut World, session: SessionId, steps: u64) -> Vec<u32> {
    let seen = over(world, session, steps).into_iter();
    let number = |(_, packet)| match packet {
        Packet::AilmentDamage(number) => Some(number.damage),
        _ => None,
    };
    seen.filter_map(number).collect()
}

/// For 30 s a bleeding takes its damage every 2.1 s, and as long both defenses are 20 percent
/// less [F OpenVSRO, e404152d5].
#[test]
fn a_bleeding_takes_hp_and_defense() {
    let (mut world, session, [hero, tiger], skills) = before_a_tiger(&[BLEEDING]);
    let monster = world.monster_mut(tiger).unwrap();
    monster.hp = 9999;
    monster.data.mag_defense = 51.0;
    assert_eq!(defenses(&world, tiger), [42.0, 51.0]);
    bring(&mut world, hero, tiger, skills[0], 1);
    assert_eq!(defenses(&world, tiger), [33.6, 40.8]);
    assert_eq!(taken(&mut world, session, 899), [156; 15]);
    steps(&mut world, 1);
    assert_eq!(defenses(&world, tiger), [42.0, 51.0]);
}

/// Unlike a poison it takes the last HP too [F OpenVSRO, e404152d5].
#[test]
fn a_monster_bleeds_to_death() {
    let (mut world, session, [hero, tiger], skills) = before_a_tiger(&[BLEEDING]);
    world.monster_mut(tiger).unwrap().hp = 200;
    bring(&mut world, hero, tiger, skills[0], 1);
    assert_eq!(taken(&mut world, session, 130), [156; 2]);
    assert!(world.monster(tiger).is_none_or(|monster| monster.hp == 0));
}

/// Who is slow goes at 75 percent of its speed and takes 125 percent of the time for what it
/// does, but a frostbite is slower and counts alone as long as it lasts [F OpenVSRO,
/// e404152d5].
#[test]
fn of_two_that_slow_a_monster_the_slower_one_counts() {
    let (mut world, session, [hero, tiger], skills) = before_a_tiger(&[SLOW, FROSTBITE]);
    let run = world.monster(tiger).unwrap().data.run_speed;
    let mut told = Vec::new();
    let mut look = |world: &mut World, steps| {
        for (_, packet) in over(world, session, steps) {
            if let Packet::EntityHwanSpeedUpdate(EntityHwanSpeedUpdate { hwan_speed, .. }) = packet
            {
                told.push(hwan_speed);
            }
        }
        world.monster(tiger).unwrap().speeds().1 / run
    };
    bring(&mut world, hero, tiger, skills[0], 1);
    let mut runs = vec![look(&mut world, 30)];
    bring(&mut world, hero, tiger, skills[1], 1);
    runs.push(look(&mut world, 224));
    runs.push(look(&mut world, 1));
    runs.push(look(&mut world, 600));
    assert_eq!(runs, [0.75, 0.5, 0.75, 1.0]);
    assert_eq!(told, [125.0, 200.0, 125.0, 100.0]);
}

/// The levels of states stand in the order of their bits in the mask of 0x3057, not in that
/// in which they came [V original server].
#[test]
fn the_levels_of_states_stand_in_the_order_of_their_bits() {
    let (mut world, _, [hero, tiger], skills) = before_a_tiger(&[STUNS, BLEEDING, SLOW]);
    for skill in skills {
        bring(&mut world, hero, tiger, skill, 1);
    }
    let (mask, levels, _) = news(&mut world, tiger);
    assert_eq!((mask, levels), (0x4900, vec![10, 8, 9]));
}
