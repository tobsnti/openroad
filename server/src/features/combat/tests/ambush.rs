//! What adds to the hits of who strikes out of stealth, in-process.

use super::kill::novice;
use super::skill;
use crate::features::testing::fight::{against, arena, attack, cast, learn, HIDING, MANGNYANG};
use crate::features::testing::{row, send, steps};
use crate::store::Character;

/// SKILL_EU_ROG_STEALTHP_DAMAGE_A_14 and SKILL_EU_WIZARD_COLDA_INVISIBLE_A_01, and as who has
/// the sword casts them SKILL_EU_ROG_DAGGERA_CHAIN_A_01 and SKILL_EU_ROG_STEALTHA_ATTACK_A_01,
/// whose hits land after its casting time. Here they all cost 0 MP, and each of the last two
/// is one hit with the whole attack, 3 s after the one before.
const SKILLS: &str = "9736 623 14 0 0 0 0 0 0 setv DGAA 897
10193 662 1 2 425 1075 10000 637534208 0 dura 60000 hide 2 3 50 skc 12 10 0
9744 625 1 2 0 1600 3000 0 0 att 5 100 0 0 1 mc 2 1 getv DGAA
9923 632 1 2 1442 1124 3000 436207616 0 att 5 100 0 0 1 mc 2 1 getv DGAA";

/// Whether 897 are added to the attack of the first and of the second blow of Hero, who hides
/// by the skill `veil`, if any, and then asks twice for `strike` or, without one, to attack.
fn ambushes(veil: Option<u32>, strike: Option<u32>) -> [bool; 2] {
    let mut refdata = arena(MANGNYANG);
    // The basic attack of the sword, which names what a dagger's does.
    let base = [(1, "2"), (3, "SKILL_CH_SWORD_BASE_01"), (7, "1"), (8, "2")];
    let times = [
        (13, "1200"),
        (14, "1200"),
        (50, "2"),
        (51, "3"),
        (57, "255"),
    ];
    let params = "6386804 5 60 0 0 60 28003 2 2 1734702198 1145520449";
    let params: Vec<_> = (69..).zip(params.split(' ')).collect();
    let base = [&base[..], &times[..], &params[..]].concat();
    refdata.add_skills(&row(119, &base)).unwrap();
    let hero = Character {
        skills: learn(&mut refdata, &[HIDING, SKILLS].join("\n")),
        ..novice()
    };
    let (mut world, session, _, mob) = against(refdata, hero);
    let monster = world.monster_mut(mob).unwrap();
    (monster.hp, monster.data.max_hp) = (9999, 9999);
    if let Some(veil) = veil {
        send(&mut world, session, cast(veil));
        steps(&mut world, 50);
    }
    let mut blows = Vec::new();
    for _ in 0..2 {
        let strike = strike.map_or_else(|| attack(mob), |id| skill::cast(id, mob));
        send(&mut world, session, strike);
        for _ in 0..100 {
            let had = world.monster(mob).unwrap().hp;
            world.step();
            let lost = had.saturating_sub(world.monster(mob).unwrap().hp);
            blows.extend((lost > 0).then_some(lost > 300));
        }
    }
    [blows[0], blows[1]]
}

/// A skill has it, also if its hits land once stealth is over, and the first swing of an
/// attack, but none that is asked for later. A wizard's invisibility gives nobody that
/// [F OpenVSRO, e404152d5].
#[test]
fn only_what_is_asked_for_in_stealth_hits_harder() {
    let (stealth, invisible) = (Some(9374), Some(10193));
    let [chain, stab] = [Some(9744), Some(9923)];
    for (veil, strike, expected) in [
        (None, None, [false, false]),
        (stealth, None, [true, false]),
        (invisible, None, [false, false]),
        (None, chain, [false, false]),
        (stealth, chain, [true, false]),
        (stealth, stab, [true, false]),
        (invisible, stab, [false, false]),
    ] {
        assert_eq!(ambushes(veil, strike), expected, "{veil:?} {strike:?}");
    }
}
