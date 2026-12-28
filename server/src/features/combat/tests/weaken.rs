//! The curses that take from a defense or from what hits deal: SKILL_CH_WATER_CANCEL_C to _F.

use super::super::ailment::bring;
use super::super::damage::hitter;
use super::super::target::guard;
use super::bleed::defenses;
use super::blow::bite;
use super::curse::versed;
use super::foes::hp;
use super::kill::novice;
use super::skill::cast;
use super::TIGER;
use crate::features::testing::fight::{against, arena, lair, learn, MANGNYANG};
use crate::features::testing::{send, steps};
use crate::refdata::AttackSkill;
use crate::values;
use crate::world::World;

/// The first rows of _C and _D, for 0 MP and with their state at every cast instead of 80 in
/// 100. That of _C takes 10 points here instead of 152.
const LOWERS: &str = "8394 528 1 2 0 1000 20000 0 0 cspd 30000 100 6 10 tant 1078
8401 529 1 2 0 1000 20000 0 0 csmd 30000 100 7 318 tant 1510";

/// The first rows of _E and _F, in the same way.
const SHARES: &str = "8407 530 1 2 0 1000 20000 0 0 cssr 30000 100 8 35 tant 2079
8412 531 1 2 0 1000 20000 0 0 csit 30000 100 9 35 tant 2826";

/// For 30 s each takes its points off one defense of a monster, but at most 70 percent of
/// what it has [F OpenVSRO, e404152d5].
#[test]
fn a_curse_lowers_one_defense() {
    let (mut world, a, _, tiger) = versed(LOWERS, arena(TIGER));
    world.monster_mut(tiger).unwrap().data.mag_defense = 51.0;
    let mut seen = vec![defenses(&world, tiger)];
    for skill in [8394, 8401] {
        send(&mut world, a, cast(skill, tiger));
        steps(&mut world, 60);
        seen.push(defenses(&world, tiger));
    }
    steps(&mut world, 900);
    seen.push(defenses(&world, tiger));
    let usual = [42.0, 51.0];
    assert_eq!(seen, [usual, [32.0, 51.0], [32.0, 16.0], usual]);
}

/// Who has the one deals 35 percent less with each hit, and who has the other loses 35 percent
/// more by each [F OpenVSRO, e404152d5].
#[test]
fn a_curse_changes_what_each_hit_deals() {
    let mut refdata = lair(MANGNYANG, "0");
    let skills = learn(&mut refdata, SHARES);
    let [dulls, bares] = skills[..] else {
        panic!("two curses")
    };
    let (mut world, _, hero, mob) = against(refdata, novice());
    // Two hits of 10.5 each.
    let attack = 10.5 + values::now(&world, hero).phy_defense;
    let lost = |world: &mut World| {
        let had = hp(world, hero);
        bite(world, hero, attack, false);
        had - hp(world, hero)
    };
    let mut seen = vec![lost(&mut world)];
    for (curse, on) in [(dulls, mob), (bares, hero)] {
        bring(&mut world, hero, on, curse, 1);
        seen.push(lost(&mut world));
    }
    assert_eq!(seen, [2 * 10, 2 * 6, 2 * 9]);

    let blow = AttackSkill::default();
    bring(&mut world, hero, mob, bares, 1);
    assert_eq!(guard(&world, mob, &blow).suffers, 1.35);
    bring(&mut world, hero, hero, dulls, 1);
    let (boosts, player) = (world.boosts(hero), world.player(hero).unwrap());
    let hitter = hitter(&player.character, &boosts, false, &blow, world.refdata());
    assert_eq!(hitter.deals, 0.65);
}
