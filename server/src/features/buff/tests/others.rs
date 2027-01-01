//! Casts for another character: whom they go to, how their caster gets there and
//! what both are told.

use std::collections::BTreeMap;

use bytes::Bytes;
use glam::Vec2;
use packets::agent::ingame::{
    ActionCommand, ActionTarget, LinkAdd, ObjectActionRequest, PartyInviteRequest,
};
use packets::Packet;

use super::{bars, encoded, instance_of, removals, told};
use crate::boosts::{Boosts, Value};
use crate::features::buff::cast::{barred, finish, running};
use crate::features::combat::api::kill;
use crate::features::jobs::goes_by;
use crate::features::testing::fight::{
    self, arena, armed, cancel, lair, learn, learn_aid, learn_one, over, DIVIDE, MANGNYANG,
};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{
    character, found_party, frames, record, row, send, shard, steps, teleport, REGION,
};
use crate::ground::Ground;
use crate::outfit::SUIT_SLOT;
use crate::refdata::RefData;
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

/// SKILL_EU_WARRIOR_GUARDA_AGGRO_A_01 and _12, here with the sword and for 39 MP.
const DRAWING: [&str; 2] = [
    "8561 546 1 2 0 1166 2000 42 39 lnks 3 1500 2 1 dura 1800000 lkag 36 0 reqi 6 2",
    "8572 546 12 2 0 1166 2000 42 39 lnks 3 1500 2 1 dura 1800000 lkag 69 0 reqi 6 2",
];

/// SKILL_EU_CLERIC_BLESSA_PHYSICAL_A_01.
const BLESSING: &str = "11971 807 1 2 0 500 500 1728053250 146 dura 1800000 defp 23 0 100 \
    getv HLBP reqi 6 15";

/// The highest passive skills of a cleric and a bard, and what they are for:
/// SKILL_EU_CLERIC_HEALA_TARGET_B_01, the last _BLESSA_STR_B, _INT_B, _PHYSICAL_B and _MAGICAL_B,
/// SKILL_EU_BARD_BATTLAA_GUARD_B_01 and _DANCEA_WARRIOR_B_01.
const TRAINED: &str = "11666 787 17 0 0 0 0 0 0 setv HLRU 20 0 setv HLMD 16 0
11849 799 17 0 0 0 0 0 0 setv HLFS 15 0 setv HLMI 15 0 setv HLBP 106 0 setv HLSM 169 0
11199 722 7 0 0 0 0 0 0 setv MUER 175 0
11217 723 6 0 0 0 0 0 0 setv MUCR 16 0
11480 751 6 0 0 0 0 0 0 setv DSER 175 0
11486 752 5 0 0 0 0 0 0 setv DSCR 16 0
11612 767 1 2 0 1000 1000 0 9 heal 1347 0 0 0 mwhh 150 getv HLRU getv HLMD
11952 804 1 2 0 1000 1000 0 9 lnks 5 1500 4 1 dura 1800000 stri 48 50 getv HLFS
11968 806 1 2 0 1000 1000 0 9 lnks 6 1500 4 1 dura 1800000 inti 47 50 getv HLMI
11984 808 1 2 0 1000 1000 0 9 dura 1800000 defp 356 0 100 getv HLBP
11997 810 1 2 0 1000 1000 0 9 dura 1800000 defp 0 538 100 getv HLSM
11313 731 1 2 0 1000 1000 0 9 efta scls 1 onff 5000 109 efr 2 1 700 8 0 5 ovl2 31 odar 8 23 \
    getv BDMD getv MUER getv MUCR skc 15 0 80
11493 755 1 2 0 1000 1000 0 9 efta onff 5000 527 efr 2 1 700 8 0 5 ovl2 56 dru 30 0 \
    getv BDMD getv DSER getv DSCR skc 15 0 80";

/// SKILL_EU_BARD_SPEEDUPA_MSPEED_A_01, for 0 MP.
const SPEED: &str = "11290 728 1 2 0 2000 10000 1073741830 0 dura 600000 efr 1 1 300 8 0 5 \
    hste 20 getv BDMD getv MUER";

/// SKILL_CH_WATER_HARMONY_A_01.
const HARMONY: &str = "155 302 1 2 0 2000 300000 1224736788 193 dura 300000 \
    efr 3 1 60 0 0 7 pola 1 33 irgc 20 20 0 0 0 0";

/// SKILL_EU_CLERIC_HEALA_CYCLE_A_01, for 0 MP.
const CYCLE: &str = "11729 779 1 2 0 1166 2000 36 0 dura 16000 puls 2000 heal 287 0 0 0 \
    mwhh 105 getv HLRU getv HLMD";

/// SKILL_EU_CLERIC_RECOVERYA_GROUP_A_01, for 0 MP and of 100 HP.
const AURA: &str = "11784 784 1 2 0 1166 20000 1493172284 0 efta dura 300000 puls 5000 \
    efr 2 1 250 1 0 5 eshp heal 100 0 0 0 mwhh 105 getv HLRU getv HLMD";

/// Heals for several without a target, each for 0 MP and of 100 HP or MP: in a circle
/// SKILL_EU_CLERIC_HEALA_GROUP_A_01, SKILL_EU_BARD_RECOVERA_MANATRANS_B_01 and
/// SKILL_EU_BARD_RECOVERA_MPHEAL_B_01, in a chain SKILL_EU_CLERIC_HEALA_DIVIDE_A_01.
const AROUND: [&str; 4] = [
    "30246 855 1 2 0 1500 10000 37 0 efr 1 1 300 8 0 5 dura 16000 puls 2000 heal 0 0 100 0 mwmh 90",
    "11695 775 1 2 500 1166 5000 0 0 efr 1 1 250 8 0 5 heal 100 0 0 0 mwhh 150",
    "11466 751 1 2 0 2000 7000 0 0 efr 1 1 300 8 0 4 heal 0 0 100 0 mwmh 150",
    "11712 777 1 2 0 1166 3000 0 0 efr 1 6 300 2 50 5 eshp heal 100 0 0 0 mwhh 150",
];

/// The same of chains from a target, SKILL_CH_WATER_HEAL_D_01 and
/// SKILL_EU_BARD_RECOVERA_MANATRANS_A_01.
const FROM_TARGET: [&str; 2] = [
    "8353 521 1 2 1000 1000 3000 0 0 efr 1 6 300 2 50 7 eshp heal 100 0 0 0",
    "11449 750 1 2 0 2000 2000 0 0 efr 1 6 100 3 50 4 heal 0 0 100 0 mwmh 150",
];

/// SKILL_EU_CLERIC_BLESSA_STR_B_09 and SKILL_EU_CLERIC_BLESSA_INT_A_01, here with the
/// sword and for 1 MP.
const STATS: [&str; 2] = [
    "11952 804 9 2 0 500 500 1694498854 1 lnks 5 1500 4 1 dura 1800000 stri 48 50 reqi 6 2",
    "11954 805 1 2 0 500 500 1711276071 1 lnks 6 1500 4 1 dura 1800000 inti 9 50 reqi 6 2",
];

/// Hero, who learned [`HEAL`], [`GUARDS`], [`CLERIC`], [`CYCLE`], [`BLESSING`], [`AURA`],
/// [`DRAWING`] and [`STATS`], and Second, `away` units east of him, with a wall across the
/// region `wall` units east of him, if any, and the Mangnyang: the world and the sessions
/// and uids of the two.
fn pair(away: f32, wall: Option<f32>) -> (World, [SessionId; 2], [u32; 2]) {
    let mut refdata = lair(MANGNYANG, "0");
    let guards = [GUARDS, DRAWING, STATS].concat();
    let guards = guards.into_iter();
    let guards = Vec::from_iter(guards.map(|guard| learn_aid(&mut refdata, guard, false)));
    let others = [HEAL, CLERIC[0], CLERIC[1], CYCLE, BLESSING];
    let others = others.map(|skill| learn_aid(&mut refdata, skill, true));
    let aura = learn_one(&mut refdata, AURA, false);
    let skills = [&others[..], &guards[..], &[aura]].concat();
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
pub(super) fn cast(skill: u32, target: u32) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: skill,
        target: ActionTarget::Entity { unique_id: target },
    })
}

pub(super) fn of(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// A heal that is asked for without a target is taken and ends without a code, and costs
/// nothing [F OpenVSRO, e404152d5].
#[test]
fn a_heal_for_nobody_only_begins_and_ends() {
    let (mut world, [a, _], [hero, _]) = pair(20.0, None);
    assert!(fight::fizzles(&mut world, a, fight::cast(149)));
    assert_eq!(of(&mut world, hero).mp, 239);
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
/// refused then (0x300C), and costs nothing [F OpenVSRO, e404152d5].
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
    frames(&mut world, a);
    send(&mut world, a, cast(8575, second));
    steps(&mut world, 3);
    let refused = [
        (0xB074, vec![1, 1]),
        (0xB070, vec![2, 0x0C, 0x30]),
        (0xB074, vec![2, 0]),
    ];
    assert_eq!(frames(&mut world, a), refused);
    assert_eq!(adds(&world, second), 573.0);
    assert_eq!(of(&mut world, hero).mp, 239);
}

/// A higher one comes to Second while the hero casts: his is lost, though he pays
/// for it [F OpenVSRO, e404152d5].
#[test]
fn a_buff_is_lost_where_a_higher_one_came_first() {
    let (mut world, [a, _], [hero, second]) = pair(20.0, None);
    of(&mut world, hero).mp = 1000;
    send(&mut world, a, cast(8575, second));
    steps(&mut world, 1);
    let higher = world.refdata().buff(8576).unwrap();
    finish(&mut world, hero, &higher, 0, Some(second));
    let left = of(&mut world, hero).mp;
    steps(&mut world, 1);
    assert_eq!(world.boosts(second).on(Value::PhyDefense, 0.0), 573.0);
    assert_eq!(of(&mut world, hero).mp, left - 154);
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

/// Second dies in the middle of the cast, which then fails at once (0xB071 `02`) and
/// costs nothing.
#[test]
fn a_cast_for_who_is_gone_fails() {
    let (mut world, [a, _], [hero, second]) = pair(20.0, None);
    send(&mut world, a, cast(149, second));
    steps(&mut world, 10);
    let instance = instance_of(&frames(&mut world, a)).to_le_bytes();
    of(&mut world, second).hp = 0;
    world.step();
    let failed = [&[2, 0, 0][..], &instance].concat();
    assert_eq!(frames(&mut world, a), [(0xB071, failed)]);
    steps(&mut world, 21);
    assert_eq!(frames(&mut world, a), []);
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

/// Whom heals give HP over `steps` steps, and how much, as `session` is told, with the
/// step it came in ([`over`]). `hp` is what they had before, and then what they have.
fn healed(
    world: &mut World,
    session: SessionId,
    hp: &mut BTreeMap<u32, u32>,
    steps: u64,
) -> Vec<(u64, u32, u32)> {
    let mut given = vec![];
    for (step, packet) in over(world, session, steps) {
        let Packet::EntityBarsUpdate(told) = packet else {
            continue;
        };
        let Some(now) = told.hp else {
            continue;
        };
        let before = hp.insert(told.unique_id, now);
        if told.source == 0x40 {
            given.push((step, told.unique_id, now - before.unwrap()));
        }
    }
    given
}

/// A heal over 16 s gives HP at once and then every 2 s, 8 times, always as much as
/// the staff made it when it was cast [F OpenVSRO, e404152d5].
#[test]
fn a_heal_goes_on_over_its_time() {
    let (mut world, [a, b], [hero, second]) = pair(20.0, None);
    let c = of(&mut world, hero);
    (c.intellect, c.equipment) = (68, vec![Item::one(6, STAFF)]);
    let mut hp = BTreeMap::from([(second, 1)]);
    let c = of(&mut world, second);
    (c.strength, c.hp) = (300, 1);
    send(&mut world, a, cast(11729, second));
    steps(&mut world, 2);
    of(&mut world, hero).equipment.clear();
    let given = healed(&mut world, b, &mut hp, 600);
    let first = given[0].0;
    let every = |n| (first + 60 * n, second, 287 + 33);
    assert_eq!(given, (0..8_u64).map(every).collect::<Vec<_>>());
}

/// An aura heals its caster, on whom it starts, and then every 5 s who of those it is on
/// has the least of their HP left, with what the staff makes of it then [F OpenVSRO,
/// e404152d5].
#[test]
fn an_aura_heals_who_has_the_least_left() {
    let (mut world, [a, b], [hero, second]) = pair(20.0, None);
    found_party(&mut world, &[(a, hero), (b, second)], 0);
    let mut hp = BTreeMap::from([(hero, 40), (second, 30)]);
    let c = of(&mut world, hero);
    (c.intellect, c.equipment, c.hp) = (68, vec![Item::one(6, STAFF)], 40);
    of(&mut world, second).hp = 30;
    send(&mut world, a, fight::cast(11784));
    let mut given = healed(&mut world, b, &mut hp, 100);
    of(&mut world, hero).equipment.clear();
    given.extend(healed(&mut world, b, &mut hp, 150));
    of(&mut world, hero).hp = 10;
    hp.insert(hero, 10);
    given.extend(healed(&mut world, b, &mut hp, 150));
    let at = given[0].0;
    let then = [(at + 50, second, 100), (at + 50, hero, 100)];
    assert_eq!(given, [&[(at, hero, 133)], &then[..]].concat());
}

/// The monster that hunts Second goes for the hero who heals them, for half of a
/// Cleric's heal threatens it more than the hit before, that of [`AURA`] too once it
/// comes to Second. It does not mind [`HEAL`] nor [`CYCLE`] [F OpenVSRO, e404152d5].
#[test]
fn a_clerics_heal_draws_the_monster() {
    let [draws, not] = [[true, false], [false, true]];
    let aids = [(11603, draws), (149, not), (11729, not), (11784, [true; 2])];
    for (skill, struck) in aids {
        let (mut world, [a, b], uids) = pair(20.0, None);
        found_party(&mut world, &[(a, uids[0]), (b, uids[1])], 0);
        let monster = world.monsters().next().unwrap().0;
        world.hurt(uids[1], monster, 10);
        send(&mut world, a, cast(skill, uids[1]));
        steps(&mut world, 32);
        assert_eq!(hit(&mut world, uids), struck, "{skill}");
    }
}

/// Which of `uids` something hits within ten seconds.
fn hit(world: &mut World, uids: [u32; 2]) -> [bool; 2] {
    let mut hp = uids.map(|uid| of(world, uid).hp);
    let mut hit = [false; 2];
    for _ in 0..300 {
        steps(world, 1);
        for n in [0, 1] {
            let now = of(world, uids[n]).hp;
            hit[n] |= now < hp[n];
            hp[n] = now;
        }
    }
    hit
}

/// Whoever tied a character to itself draws a part of its threat, of its hits as of its
/// heals: the monster goes for them if that is 69 %, for who hits it if 36.
#[test]
fn a_link_draws_the_monster() {
    let monster = |world: &World| world.monsters().next().unwrap().0;
    let both_armed = || {
        let (mut world, sessions, uids) = pair(20.0, None);
        let second = of(&mut world, uids[1]);
        *second = armed(second.clone());
        (world, sessions, uids)
    };
    for (link, struck) in [(8561, [false, true]), (8572, [true, false])] {
        let (mut world, [a, b], uids) = both_armed();
        send(&mut world, a, cast(link, uids[1]));
        steps(&mut world, 1);
        let monster = monster(&world);
        // Until it has chosen its first blow, it goes for the last who hit it.
        world.hurt(uids[0], monster, 0);
        steps(&mut world, 9);
        send(&mut world, b, fight::attack(monster));
        assert_eq!(hit(&mut world, uids), struck, "{link}");
    }

    let (mut world, [a, _], uids) = both_armed();
    let link = world.refdata().buff(8572).unwrap();
    finish(&mut world, uids[1], &link, 0, Some(uids[0]));
    let monster = monster(&world);
    world.hurt(uids[1], monster, 10);
    send(&mut world, a, cast(11603, uids[1]));
    assert_eq!(hit(&mut world, uids), [false, true]);
}

/// Hero, who learned [`AROUND`], [`FROM_TARGET`], [`SPEED`], [`AURA`] and [`DIVIDE`], Near,
/// Far and Stranger: the world and their sessions and uids. The first three are in one party
/// if `party`, which shares nothing. Near stands 20 units from Hero, Stranger 30 and Far 255.
pub(super) fn four(party: bool) -> (World, [(SessionId, u32); 4]) {
    let mut refdata = arena(MANGNYANG);
    add_suits(&mut refdata);
    let around = AROUND.iter().chain([&SPEED, &AURA, &HARMONY]);
    let around = Vec::from_iter(around.map(|line| learn_one(&mut refdata, line, false)));
    let from = FROM_TARGET.map(|line| learn_aid(&mut refdata, line, true));
    let divide = learn_aid(&mut refdata, DIVIDE, false);
    let hero = Character {
        skills: [&around[..], &from[..], &[divide]].concat(),
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let others = [("Near", 989.0), ("Far", 1019.0), ("Stranger", 999.0)];
    let others = others.map(|(name, x)| character(name, x, 1419.0));
    let all = [hero].into_iter().chain(others).collect();
    let (mut world, all) = shard(refdata, |_| {}, all);
    if party {
        found_party(&mut world, &all[..3], 0);
    }
    of(&mut world, all[2].1).position.x = 1224.0;
    (world, all.try_into().expect("four characters"))
}

/// How many characters `session` was told a buff is on (0xB0BD).
fn told_on(world: &mut World, session: SessionId) -> usize {
    let sent = frames(world, session).into_iter();
    sent.filter(|(opcode, _)| *opcode == 0xB0BD).count()
}

/// What Hero's cast of `skill`, on the one of `target` if there is one, gives [`four`]
/// of the HP or MP they have 40, 30, 20 and 10 of, and how many it is said to be on.
fn helped(skill: u32, target: Option<usize>, party: bool) -> ([u32; 4], usize) {
    let (mut world, all) = four(party);
    let had = [40, 30, 20, 10];
    for ((_, uid), had) in all.iter().zip(had) {
        let c = of(&mut world, *uid);
        (c.hp, c.mp) = (had, had);
    }
    let request = match target {
        Some(target) => cast(skill, all[target].1),
        None => fight::cast(skill),
    };
    send(&mut world, all[0].0, request);
    steps(&mut world, 40);
    let told = told_on(&mut world, all[0].0);
    let given = [0, 1, 2, 3].map(|n| {
        let c = of(&mut world, all[n].1);
        c.hp + c.mp - 2 * had[n]
    });
    (given, told)
}

/// A heal for the party is on its caster and who of it is near, one that leaves its
/// caster out is on him if nobody else is there. A chain starts from the target, or
/// from who has the least left, and gives half to the nearest to that one: of the
/// party, or of all. Nobody is told whom a chain is on [F OpenVSRO, e404152d5].
#[test]
fn a_heal_is_on_several() {
    for (skill, target, party, gives, told) in [
        (11695, None, true, [100, 100, 0, 0], 2),
        (11695, None, false, [100, 0, 0, 0], 1),
        (30246, None, true, [100, 100, 100, 0], 3),
        (11466, None, true, [0, 100, 100, 0], 2),
        (11466, None, false, [100, 0, 0, 0], 1),
        (11712, None, true, [0, 50, 100, 0], 0),
        (11712, None, false, [100, 0, 0, 0], 0),
        (8353, Some(1), true, [0, 100, 0, 50], 0),
        (11449, Some(1), true, [0, 100, 0, 0], 0),
    ] {
        let helps = helped(skill, target, party);
        assert_eq!(helps, (gives, told), "{skill} {party}");
    }
}

/// A buff for the party runs on its caster and who of it is near, and is said to be on
/// each of them [F OpenVSRO, e404152d5].
#[test]
fn a_buff_is_on_the_party() {
    let (mut world, all) = four(true);
    send(&mut world, all[0].0, fight::cast(11290));
    steps(&mut world, 3);
    let pace = all.map(|(_, uid)| world.boosts(uid).on(Value::Speed, 100.0));
    assert_eq!(pace, [120.0, 120.0, 120.0, 100.0]);
    assert_eq!(told_on(&mut world, all[0].0), 3);
}

/// [`BLESSING`] adds 23 to the physical defense, but no more than there is: nothing
/// without armor, and all of it to the 573 of [`GUARDS`] [F OpenVSRO, e404152d5].
#[test]
fn a_blessing_adds_no_more_than_the_defense() {
    for (guarded, defense) in [(false, 0.0), (true, 573.0 + 23.0)] {
        let (mut world, [a, _], [hero, second]) = pair(20.0, None);
        if guarded {
            send(&mut world, a, cast(8576, second));
            steps(&mut world, 60);
            frames(&mut world, a);
        }
        let c = of(&mut world, hero);
        (c.mp, c.equipment) = (239, vec![Item::one(6, STAFF)]);
        send(&mut world, a, cast(11971, second));
        steps(&mut world, 3);
        assert_eq!(told_on(&mut world, a), 1);
        let boosts = world.boosts(second);
        assert_eq!(boosts.on(Value::PhyDefense, 0.0), defense);
    }
}

/// [`STATS`] add 48 STR, but no more than half of the 20 there are, and 9 INT. Who gets
/// them is told, with the HP and MP that come of them, and again when one ends
/// [F OpenVSRO, e404152d5].
#[test]
fn a_blessing_adds_str_or_int() {
    let (mut world, [a, b], [hero, second]) = pair(20.0, None);
    let had = of(&mut world, second).clone();
    let with = |strength, intellect| {
        let c = Character {
            strength,
            intellect,
            ..had.clone()
        };
        let (max_hp, max_mp) = maxima(&c, &Boosts::default());
        (strength, intellect, max_hp, max_mp)
    };
    let mut told = vec![];
    for (session, request) in [
        (a, cast(11952, second)),
        (a, cast(11954, second)),
        (b, cancel(11952, None)),
    ] {
        send(&mut world, session, request);
        let sent = over(&mut world, b, 20).into_iter();
        let stats = sent.filter_map(|(_, packet)| match packet {
            Packet::CharacterStatsUpdate(v) => {
                Some((v.strength, v.intelligence, v.max_hp, v.max_mp))
            }
            _ => None,
        });
        told.extend(stats.last());
    }
    assert_eq!(told, [with(30, 20), with(30, 29), with(20, 29)]);
    assert!(!world.boosts(hero).changes_any());
}

/// What `session` is told of auras over `steps` steps: whom they are on, and the byte
/// that says how.
fn auras(world: &mut World, session: SessionId, steps: u64) -> Vec<(u32, Vec<u8>)> {
    let sent = over(world, session, steps).into_iter();
    let on = |(_, packet)| match packet {
        Packet::BuffAdd(on) => Some((on.unique_id, on.skill_fields.to_vec())),
        _ => None,
    };
    sent.filter_map(on).collect()
}

/// An aura is on its caster, and from the next step on who of the party is in its
/// radius, for as long as they are; it ends for all when it does for its caster
/// [F OpenVSRO, e404152d5].
#[test]
fn an_aura_is_on_who_is_near() {
    let (mut world, all) = four(true);
    let [(a, hero), (_, near), (_, far), _] = all;
    let on = |world: &World| all.map(|(_, uid)| running(world, uid).len());
    send(&mut world, a, fight::cast(11784));
    let mut told = auras(&mut world, a, 4);
    assert_eq!(on(&world), [1, 1, 0, 0]);
    of(&mut world, near).position.x = 1224.0;
    of(&mut world, far).position.x = 1019.0;
    told.extend(auras(&mut world, a, 4));
    assert_eq!(on(&world), [1, 0, 1, 0]);
    assert_eq!(told, [(hero, vec![1]), (near, vec![2]), (far, vec![2])]);
    send(&mut world, a, cancel(11784, None));
    steps(&mut world, 1);
    assert_eq!(on(&world), [0; 4]);
}

/// Who comes into sight of an aura is shown on whom it runs by itself
/// [F OpenVSRO, e404152d5].
#[test]
fn who_comes_later_is_shown_whose_the_aura_is() {
    let (mut world, all) = four(true);
    let [(a, hero), (_, near), _, (stranger, _)] = all;
    send(&mut world, a, fight::cast(11784));
    steps(&mut world, 4);
    let shown = [hero, near].map(|uid| {
        teleport(&mut world, stranger, 999.0, 1419.0);
        let buffs = record(&mut world, stranger, uid).state.unwrap().buffs;
        buffs.iter().map(|b| b.holder).collect::<Vec<_>>()
    });
    assert_eq!(shown, [[Some(1)], [Some(2)]]);
}

/// The aura of who casts it later is on all it reaches, and the one before is over, so the
/// two do not take turns [F OpenVSRO, e404152d5].
#[test]
fn an_aura_gives_way_to_a_later_one() {
    let (mut world, all) = four(true);
    let [(a, hero), (b, near), (_, far), _] = all;
    of(&mut world, near).skills = vec![11784];
    send(&mut world, a, fight::cast(11784));
    steps(&mut world, 4);
    frames(&mut world, a);
    send(&mut world, b, fight::cast(11784));
    let told = auras(&mut world, a, 300);
    assert_eq!(told, [(near, vec![1]), (hero, vec![2]), (far, vec![2])]);
}

/// A link is on whom it is cast on, like any buff for another. Its caster alone is told of
/// their end of it (0xB0BE), which leaves its place free and is shown to nobody who comes
/// later [F OpenVSRO, e404152d5].
#[test]
fn a_link_is_told_to_its_caster_too() {
    let (mut world, all) = four(true);
    let [(a, hero), (b, near), _, (stranger, _)] = all;
    send(&mut world, a, cast(8527, near));
    steps(&mut world, 3);
    let sent = frames(&mut world, a);
    let instance = instance_of(&sent);
    let seen = told(
        hero,
        8527,
        0x3000,
        [instance, instance + 1],
        [near, 0, near],
    );
    let end = Packet::LinkAdd(LinkAdd {
        ref_skill_id: 8527,
        buff_instance_id: instance + 2,
        partner: near,
        partner_name: "Near".into(),
    });
    let of_it = |(opcode, _): &(u16, _)| [0xB070, 0xB071, 0xB0BD, 0xB0BE].contains(opcode);
    let of_it = |sent: Vec<_>| sent.into_iter().filter(of_it).collect::<Vec<_>>();
    assert_eq!(of_it(sent), encoded(&[&seen[..], &[end]].concat()));
    assert_eq!(of_it(frames(&mut world, b)), encoded(&seen));

    let divide = world.refdata().buff(8527).unwrap();
    assert_eq!(barred(&world, near, &divide, hero), None);
    let shown = [hero, near].map(|uid| {
        teleport(&mut world, stranger, 999.0, 1419.0);
        record(&mut world, stranger, uid).state.unwrap().buffs.len()
    });
    assert_eq!(shown, [0, 1]);
}

/// The partner in a suit is named by its alias, as over its head [F OpenVSRO, e404152d5].
#[test]
fn a_link_names_its_partner_by_the_alias() {
    let (mut world, [(a, _), (_, near), ..]) = four(true);
    goes_by(&mut world, near, "Fox");
    let worn = &mut of(&mut world, near).equipment;
    worn.push(Item::one(SUIT_SLOT, SUITS[0]));
    send(&mut world, a, cast(8527, near));
    let sent = over(&mut world, a, 4).into_iter();
    let named = sent.filter_map(|(_, packet)| match packet {
        Packet::LinkAdd(link) => Some(link.partner_name),
        _ => None,
    });
    assert_eq!(named.collect::<Vec<_>>(), ["Fox"]);
}

/// This link is for others of the party (0x3006), for each once (0x300C) and for two at a
/// time (0x3029) [F OpenVSRO, e404152d5].
#[test]
fn a_link_is_for_two_of_the_party() {
    let (mut world, all) = four(true);
    let [(a, hero), (_, near), (_, far), (d, stranger)] = all;
    of(&mut world, far).position.x = 1019.0;
    let cast = |world: &mut World, target| {
        send(world, a, cast(8527, target));
        steps(world, 70);
        let sent = frames(world, a).into_iter();
        let answer = sent.filter(|(opcode, _)| *opcode == 0xB070).last();
        let answer = answer.expect("it is answered").1;
        (answer[0] == 2).then(|| u16::from_le_bytes([answer[1], answer[2]]))
    };
    for (target, refused) in [
        (stranger, Some(0x3006)),
        (hero, Some(0x3006)),
        (near, None),
        (near, Some(0x300C)),
        (far, None),
    ] {
        assert_eq!(cast(&mut world, target), refused, "{target}");
    }
    let unique_id = stranger;
    send(&mut world, a, PartyInviteRequest { unique_id });
    world.receive(d, 0x3080, Bytes::from_static(&[1, 1]));
    assert_eq!(cast(&mut world, stranger), Some(0x3029));
}

/// Who holds an end of a link may end it for both, by the instance that end has
/// [F OpenVSRO, e404152d5].
#[test]
fn either_may_end_a_link() {
    for (ender, own, other) in [(0, 2, 1), (1, 1, 2)] {
        let (mut world, all) = four(true);
        let [(a, hero), (_, near), ..] = all;
        send(&mut world, a, cast(8527, near));
        steps(&mut world, 3);
        let instance = instance_of(&frames(&mut world, a));
        for (asked, left) in [(other, 1), (own, 0)] {
            let end = cancel(8527, Some(instance + asked));
            send(&mut world, all[ender].0, end);
            steps(&mut world, 2);
            let run = [hero, near].map(|uid| running(&world, uid).len());
            assert_eq!(run, [left; 2]);
        }
    }
}

/// A link is over for both of its ends once they are further apart than 1500 units, or its
/// caster lost the weapon for it, or one of them is dead or gone [F OpenVSRO, e404152d5].
#[test]
fn a_link_ends_for_both() {
    let ways: [fn(&mut World, [(SessionId, u32); 2]); 6] = [
        |world, [_, (_, near)]| of(world, near).position.y = 1501.0,
        |world, [(_, hero), _]| of(world, hero).equipment.clear(),
        |world, [(_, hero), _]| assert!(kill(world, hero)),
        |world, [_, (_, near)]| assert!(kill(world, near)),
        |world, [(a, _), _]| world.disconnect(a),
        |world, [_, (b, _)]| world.disconnect(b),
    ];
    for (n, end) in ways.into_iter().enumerate() {
        let (mut world, [hero, near, ..]) = four(true);
        let run = |world: &World| [hero, near].map(|(_, uid)| running(world, uid).len());
        send(&mut world, hero.0, cast(8527, near.1));
        steps(&mut world, 3);
        of(&mut world, near.1).position.y = 1499.0;
        steps(&mut world, 2);
        assert_eq!(run(&world), [1, 1], "{n}");
        end(&mut world, [hero, near]);
        steps(&mut world, 2);
        assert_eq!(run(&world), [0, 0], "{n}");
    }
}

/// A heal gives a fifth more, a blessing adds more, and a song and a dance reach further and
/// are ended by fewer hits, by the passive skills of who casts them, and by nobody else's.
#[test]
fn passive_skills_add_to_what_a_buff_gives() {
    let mut refdata = RefData::default();
    let learned = learn(&mut refdata, TRAINED);
    let gives = |passives: &[u32]| {
        let all = [passives, &learned[6..]].concat();
        let buff = |id| refdata.learned_buff(&all, id).unwrap();
        let adds = |id, value| buff(id).boosts.on(value, 0.0);
        let played = |id| (buff(id).area.unwrap().radius, buff(id).breaks);
        let blessings = [
            adds(11952, Value::Strength),
            adds(11968, Value::Intellect),
            adds(11984, Value::PhyDefense),
            adds(11997, Value::MagDefense),
        ];
        let heal = buff(11612).heal.unwrap().fixed;
        (heal, blessings, [11313, 11493].map(played))
    };
    let plain = ([1347, 0], [48.0, 47.0, 356.0, 538.0], [(700.0, 20); 2]);
    assert_eq!(gives(&[]), plain);
    let more = ([1616, 0], [63.0, 62.0, 462.0, 707.0], [(875.0, 4); 2]);
    assert_eq!(gives(&learned[..6]), more);
}
