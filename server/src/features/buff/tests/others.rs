//! Casts for another character: whom they go to, how their caster gets there and
//! what both are told.

use glam::Vec2;
use packets::agent::ingame::{ActionCommand, ActionTarget, ObjectActionRequest};

use super::{bars, encoded, instance_of, removals, told};
use crate::boosts::{Boosts, Value};
use crate::features::testing::fight::{armed, lair, learn_aid, MANGNYANG};
use crate::features::testing::{character, frames, row, send, shard, steps, REGION};
use crate::ground::Ground;
use crate::store::{Character, Item};
use crate::values::maxima;
use crate::world::{SessionId, World};

/// The heal SKILL_CH_WATER_HEAL_A_01, for its caster too, and the first two of
/// SKILL_EU_WARRIOR_GUARDA_INTERCEPT, for others alone, here with the sword of
/// [`arena`].
const HEAL: &str = "149 296 1 2 1000 1000 3000 0 74 heal 369 0 0 0";
const GUARDS: [&str; 2] = [
    "8575 547 1 2 0 500 180000 0 154 dura 60000 defp 541 0 0 reqi 6 2",
    "8576 547 2 2 0 500 180000 0 164 dura 60000 defp 573 0 0 reqi 6 2",
];

/// The heals SKILL_EU_CLERIC_HEALA_TARGET_A_01 and
/// SKILL_EU_CLERIC_RECOVERYA_TARGET_A_01, and the staff ITEM_EU_STAFF_01_A.
const CLERIC: [&str; 2] = [
    "11603 766 1 2 500 1166 1832 0 29 heal 73 0 0 0 mwhh 150 getv HLRU getv HLMD",
    "11769 782 1 2 0 1166 5000 0 365 heal 821 0 0 0 mwhh 300 getv HLRU getv HLMD",
];
const STAFF: u32 = 11185;

/// Hero, who learned [`HEAL`], [`GUARDS`] and [`CLERIC`], and Second, `away` units east of
/// him, with a wall across the region `wall` units east of him, if any, and the
/// Mangnyang: the world and the sessions and uids of the two.
fn pair(away: f32, wall: Option<f32>) -> (World, [SessionId; 2], [u32; 2]) {
    let mut refdata = lair(MANGNYANG, "0");
    let guards = GUARDS.map(|guard| learn_aid(&mut refdata, guard, false));
    let heals = [HEAL, CLERIC[0], CLERIC[1]].map(|heal| learn_aid(&mut refdata, heal, true));
    let skills = [&heals[..], &guards[..]].concat();
    let kind = [(1, "11185"), (9, "3"), (10, "1"), (11, "6"), (12, "15")];
    let attack = [
        (94, "6"),
        (100, "28"),
        (101, "37"),
        (102, "35"),
        (103, "45"),
    ];
    let staff = row(160, &[kind, attack].concat());
    refdata.add_items(&staff).unwrap();
    let wall = wall.map(|wall| [0.0, 1920.0].map(|z| Vec2::new(969.0 + wall, z)));
    let walls = wall.into_iter().map(Into::into).collect();
    refdata.ground = Ground::flat(REGION, 0.0, walls);
    let hero = Character {
        skills,
        mp: 239,
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let second = character("Second", 969.0 + away, 1419.0);
    let (world, cast) = shard(refdata, |_| {}, vec![hero, second]);
    let [(a, hero), (b, second)] = cast[..] else {
        panic!("two characters");
    };
    (world, [a, b], [hero, second])
}

/// The cast of `skill` on `target`.
fn cast(skill: u32, target: u32) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: skill,
        target: ActionTarget::Entity { unique_id: target },
    })
}

fn of(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// Whoever is asked for gets the HP, the hero too: the cast (0xB070) and its end
/// 1000 ms later (0xB071) name them, and the buff of the instance 0 is theirs. The
/// hero alone is told of the 74 MP [F OpenVSRO, e404152d5].
#[test]
fn a_heal_goes_to_whom_it_is_cast_on() {
    for on in [0, 1] {
        let (mut world, [a, b], uids) = pair(20.0, None);
        let (hero, on) = (uids[0], uids[on]);
        let full = maxima(of(&mut world, on), &Boosts::default()).0;
        of(&mut world, on).hp = full - 100;
        send(&mut world, a, cast(149, on));
        steps(&mut world, 32);
        let sent = frames(&mut world, a);
        let instances = [instance_of(&sent), 0];
        let mut seen = told(hero, 149, 0x3002, instances, [on; 3]).to_vec();
        seen.push(bars(on, 0x40, Some(full), None));
        assert_eq!(frames(&mut world, b), encoded(&seen));
        let paid = bars(hero, 4, None, Some(239 - 74));
        assert_eq!(sent[1..], encoded(&[&seen[..], &[paid]].concat()));
    }
}

/// The buff runs on Second: its end (0xB071) names nobody. It adds to the values of
/// Second alone and goes on without the sword it names. A lower one of its group is
/// lost on Second, though the hero pays for it [F OpenVSRO, e404152d5].
#[test]
fn a_buff_for_another_runs_on_them() {
    let (mut world, [a, b], [hero, second]) = pair(20.0, None);
    send(&mut world, a, cast(8576, second));
    steps(&mut world, 3);
    let instance = instance_of(&frames(&mut world, a));
    let on = [second, 0, second];
    let seen = told(hero, 8576, 0x3000, [instance, instance + 1], on);
    assert_eq!(frames(&mut world, b)[..3], encoded(&seen));
    of(&mut world, hero).equipment.clear();
    assert_eq!(removals(&mut world, b, 30), []);
    let adds = |world: &World, uid| world.boosts(uid).on(Value::PhyDefense, 0.0);
    assert_eq!([hero, second].map(|uid| adds(&world, uid)), [0.0, 573.0]);
    let c = of(&mut world, hero);
    *c = armed(Character {
        mp: 239,
        ..c.clone()
    });
    send(&mut world, a, cast(8575, second));
    steps(&mut world, 3);
    assert_eq!(adds(&world, second), 573.0);
    assert_eq!(of(&mut world, hero).mp, 239 - 154);
}

/// Nobody dead, no monster, nobody the client does not know, and with a buff for
/// others not its caster: the cast is refused as it starts (0x3006).
#[test]
fn a_cast_for_another_wants_a_living_character() {
    let (mut world, [a, _], [hero, second]) = pair(20.0, None);
    let monster = world.monsters().next().unwrap().0;
    of(&mut world, second).hp = 0;
    for (skill, target) in [(149, second), (149, monster), (149, 1), (8575, hero)] {
        send(&mut world, a, cast(skill, target));
        steps(&mut world, 2);
        let refused = [
            (0xB074, vec![1, 1]),
            (0xB070, vec![2, 0x06, 0x30]),
            (0xB074, vec![2, 0]),
        ];
        assert_eq!(frames(&mut world, a), refused, "{skill} on {target}");
    }
}

/// The heal reaches 150 units past the two bodies of 4: its caster runs there, and
/// one unit further, first.
#[test]
fn its_caster_walks_into_reach_first() {
    let (mut world, [a, _], [hero, second]) = pair(400.0, None);
    of(&mut world, second).hp = 1;
    send(&mut world, a, cast(149, second));
    steps(&mut world, 400);
    let there = 969.0 + 400.0 - 157.0;
    assert!((of(&mut world, hero).position.x - there).abs() < 0.1);
    assert!(of(&mut world, second).hp > 100);
}

/// Second dies in the middle of the cast, which then fails (0xB071 `02`) and costs
/// nothing.
#[test]
fn a_cast_for_who_is_gone_fails() {
    let (mut world, [a, _], [hero, second]) = pair(20.0, None);
    send(&mut world, a, cast(149, second));
    steps(&mut world, 10);
    let instance = instance_of(&frames(&mut world, a)).to_le_bytes();
    of(&mut world, second).hp = 0;
    steps(&mut world, 22);
    let failed = [&[2, 0, 0][..], &instance].concat();
    assert_eq!(frames(&mut world, a), [(0xB071, failed)]);
    assert_eq!(of(&mut world, hero).mp, 239);
}

/// A wall between the two bars the heal (0x3010), but not the buff
/// [F OpenVSRO, e404152d5].
#[test]
fn a_heal_wants_to_see_whom_it_is_for() {
    let (mut world, [a, _], [_, second]) = pair(20.0, Some(5.0));
    send(&mut world, a, cast(149, second));
    steps(&mut world, 2);
    let barred = (0xB070, vec![2, 0x10, 0x30]);
    assert_eq!(frames(&mut world, a)[1], barred);
    send(&mut world, a, cast(8575, second));
    steps(&mut world, 3);
    assert_eq!(world.boosts(second).on(Value::PhyDefense, 0.0), 541.0);
}

/// A Cleric's heal adds a part of the weapon: 150 % of the middle of its 28 and 35,
/// at an INT balance of 1. The sword, which has no magical attack, adds nothing
/// [F OpenVSRO, e404152d5].
#[test]
fn a_clerics_heal_counts_the_weapon() {
    for (staff, heals) in [(true, 73 + 47), (false, 73)] {
        let (mut world, [a, _], [hero, second]) = pair(20.0, None);
        let c = of(&mut world, hero);
        c.intellect = 68;
        if staff {
            c.equipment = vec![Item::one(6, STAFF)];
        }
        of(&mut world, second).hp = 50;
        send(&mut world, a, cast(11603, second));
        steps(&mut world, 17);
        assert_eq!(of(&mut world, second).hp, 50 + heals);
    }
}

/// A heal without a casting time has no end (0xB071) [F OpenVSRO, e404152d5].
#[test]
fn a_heal_without_a_casting_time_has_no_end() {
    let (mut world, [a, b], [hero, second]) = pair(20.0, None);
    let c = of(&mut world, hero);
    (c.intellect, c.mp) = (68, 365);
    let full = maxima(of(&mut world, second), &Boosts::default()).0;
    of(&mut world, second).hp = 1;
    send(&mut world, a, cast(11769, second));
    steps(&mut world, 4);
    let instances = [instance_of(&frames(&mut world, a)), 0];
    let [begun, _, added] = told(hero, 11769, 0x3002, instances, [second; 3]);
    let healed = bars(second, 0x40, Some(full), None);
    assert_eq!(frames(&mut world, b), encoded(&[begun, added, healed]));
}

/// The monster that hunts Second goes for the hero who heals them, for half of a
/// Cleric's heal threatens it more than the hit before. It does not mind [`HEAL`]
/// [F OpenVSRO, e404152d5].
#[test]
fn a_clerics_heal_draws_the_monster() {
    for (skill, struck) in [(11603, [true, false]), (149, [false, true])] {
        let (mut world, [a, _], uids) = pair(20.0, None);
        let monster = world.monsters().next().unwrap().0;
        world.hurt(uids[1], monster, 10);
        send(&mut world, a, cast(skill, uids[1]));
        steps(&mut world, 32);
        let before = uids.map(|uid| of(&mut world, uid).hp);
        steps(&mut world, 150);
        let after = uids.map(|uid| of(&mut world, uid).hp);
        assert_eq!([0, 1].map(|n| after[n] < before[n]), struck, "{skill}");
    }
}
