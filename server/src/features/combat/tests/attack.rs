//! The basic attack in-process: what a request for it is answered, and what its
//! swings do to a monster.

use packets::agent::ingame::{
    ActionKind, CharacterActionRequest, EntityBarsUpdate, HitEffect, ObjectActionRequest,
    ObjectActionResponse, ObjectActionUpdate, STATE_KIND_COMBAT,
};
use packets::agent::prelude::{MovementResponse, SelectEntityRequest};
use packets::Packet;

use super::{against, hero, until_dead, MANGNYANG, TIGER};
use crate::features::testing::fight::{arena, attack, over};
use crate::features::testing::gold::{add_piles, drop_pile, pickup};
use crate::features::testing::{frames, opcodes, row, send, shard, steps, wire, REGION};
use crate::monster::Monster;
use crate::store::Item;
use crate::world::{SessionId, World};

/// What Hero's client is sent, with the step it came in, from an attack on the
/// Mangnyang, selected or not, until the attack ends; and the uids of both.
fn fight(select: bool) -> (Vec<(u64, Packet)>, u32, u32) {
    let (mut world, s, hero, mob) = against(arena(MANGNYANG), hero());
    if select {
        send(&mut world, s, SelectEntityRequest { unique_id: mob });
        frames(&mut world, s);
    }
    send(&mut world, s, attack(mob));
    // Its 54 HP last nine swings of two hits of 3 at most.
    let mut seen = over(&mut world, s, 10 * 39);
    let ended = ObjectActionResponse::Ended { queue_len: 0 };
    let end = seen
        .iter()
        .position(|(_, p)| matches!(p, Packet::ObjectActionResponse(r) if *r == ended));
    seen.truncate(end.expect("the attack ends") + 1);
    (seen, hero, mob)
}

/// Hero selects the Mangnyang and attacks it. It is answered `01 01`; a swing
/// every 39 steps (1200 ms and the pause) lands two hits of 3 each, or 6 to 7
/// for a critical one, which the sword's CHR makes happen (the damage rules
/// for level 10 with an attack of 15 to 16 and HR 20 on the level 1
/// Mangnyang), and the client is told the HP left after each, and with the
/// first that Hero is in a fight (0x30BF `08 01`). The hit that
/// kills carries 0x80 and one after it lands on nothing (arm 8); the death
/// follows (0x30BF `00 02`) with the Mangnyang's EXP (0x3056), and the end of
/// that swing ends the attack.
#[test]
fn a_monster_in_reach_is_hit_until_it_dies() {
    let (seen, hero, mob) = fight(true);
    let started = ObjectActionResponse::Started { queue_len: 1 };
    assert!(matches!(&seen[0], (0, Packet::ObjectActionResponse(r)) if *r == started));
    let (mut hp, mut swings, mut criticals) = (54u32, Vec::new(), 0);
    let (mut died, mut gained) = (None, 0);
    for (step, packet) in &seen[1..] {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                skill_id,
                source,
                instance,
                target,
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => {
                assert_eq!((*skill_id, *source, *target), (2, hero, mob));
                assert_eq!((d.instance_count, d.entities.len()), (2, 1));
                for hit in &d.entities[0].hits {
                    match hit.effect {
                        HitEffect::Damage { value, .. } => {
                            let span = if value.is_critical() { 6..=7 } else { 3..=3 };
                            assert!(hp > 0 && span.contains(&value.amount), "{value:?}");
                            criticals += usize::from(value.is_critical());
                            hp = hp.saturating_sub(value.amount);
                            assert_eq!(hit.killing_blow, hp == 0);
                        }
                        HitEffect::NoPayload { arm: 8 } => assert_eq!(hp, 0),
                        other => panic!("{other:?}"),
                    }
                }
                swings.push((*step, *instance));
            }
            Packet::EntityBarsUpdate(EntityBarsUpdate {
                unique_id,
                hp: told,
                ..
            }) => {
                assert_eq!((*unique_id, *told), (mob, Some(hp)));
            }
            Packet::EntityStateUpdate(fight) if fight.unique_id == hero => {
                assert_eq!((fight.kind, fight.value), (STATE_KIND_COMBAT, 1));
                assert_eq!(*step, swings[0].0);
            }
            Packet::EntityStateUpdate(dead) => {
                assert_eq!((dead.unique_id, dead.is_death(), hp), (mob, true, 0));
                died = Some(*step);
            }
            Packet::ReceiveExperience(exp) => {
                // Level 10 against the level 1 Mangnyang gives the least, 1
                // EXP; without leveldata there is no SP-EXP.
                let read = (exp.exp_origin, exp.experience, exp.sp_exp, exp.flags);
                assert_eq!((read, exp.stat_points), ((mob, 1, 0, 0), None));
                assert_eq!(Some(*step), died);
                gained += 1;
            }
            Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len: 0 }) => {
                assert_eq!(*step, swings.last().unwrap().0 + 39);
            }
            other => panic!("unexpected {:#06x}", other.clone().into_serialize().0),
        }
    }
    assert_eq!((hp, gained), (0, 1));
    assert!(criticals > 0);
    let numbered: Vec<u32> = swings.iter().map(|s| s.1).collect();
    assert_eq!(numbered, (1..=swings.len() as u32).collect::<Vec<_>>());
    let every_39 = swings.windows(2).all(|w| w[1].0 - w[0].0 == 39);
    assert!(every_39, "{swings:?}");
}

/// A staff gathers for 934 ms, which are 29 steps, before it hits and strikes for 732 more
/// (SKILL_EU_STAFF_BASE_01 of the user's data): one swing begins 53 steps after the other, the
/// 1666 ms and the pause.
#[test]
fn a_staff_gathers_before_each_of_its_swings() {
    const STAFF: u32 = 10889;
    let kind = [(1, "10889"), (9, "3"), (10, "1"), (11, "6"), (12, "11")];
    let white = [(94, "6"), (95, "15"), (96, "16"), (97, "16"), (98, "18")];
    let base = [(1, "9944"), (3, "SKILL_EU_STAFF_BASE_01"), (7, "1")];
    let with = [
        (8, "2"),
        (12, "934"),
        (13, "732"),
        (50, "11"),
        (51, "255"),
        (57, "255"),
    ];
    let att = [(69, "6386804"), (70, "5"), (71, "60"), (74, "60")];
    let mut refdata = arena(TIGER);
    let staff = row(160, &[&kind[..], &white[..]].concat());
    refdata.add_items(&staff).unwrap();
    let base = row(119, &[&base[..], &with[..], &att[..]].concat());
    refdata.add_skills(&base).unwrap();
    let mut hero = hero();
    hero.equipment = vec![Item::one(6, STAFF)];
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, tiger) = (cast[0].0, world.monsters().next().unwrap().0);
    send(&mut world, s, attack(tiger));
    let (mut swings, mut hits) = (Vec::new(), Vec::new());
    for (step, packet) in over(&mut world, s, 120) {
        match packet {
            Packet::ObjectActionUpdate(_) => swings.push(step),
            Packet::SkillEnd(_) => hits.push(step),
            _ => {}
        }
    }
    let first = swings[0];
    assert_eq!(swings, [first, first + 53, first + 106]);
    assert_eq!(hits, [first + 29, first + 82]);
}

/// Hero, who selected MOB_TK_BONEGENERAL, attacks it. The monster has the
/// values of the user's data (`characterdata_5000.txt:1640`: level 80, 14614
/// HP, PD 838, PAR 80, ER 157) but its BR, which is `br`. The world, the
/// session and the monster's uid.
fn blocker(br: &str) -> (World, SessionId, u32) {
    let model = [(1, "3809"), (9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let values = [
        (50, "10"),
        (57, "80"),
        (59, "14614"),
        (71, "838"),
        (73, "80"),
        (75, "157"),
        (76, br),
    ];
    let mut refdata = arena("3809\t25000\t979.0\t0.0\t1419.0\r\n");
    refdata
        .add_characters(&row(105, &[&model[..], &values[..]].concat()))
        .unwrap();
    let (mut world, s, _, mob) = against(refdata, hero());
    send(&mut world, s, SelectEntityRequest { unique_id: mob });
    frames(&mut world, s);
    send(&mut world, s, attack(mob));
    (world, s, mob)
}

/// MOB_TK_BONEGENERAL with its BR of 20 blocks Hero's hits by its BR: one in
/// five, drawn from a counter as a critical is, so 40 of the first 200 give or
/// take one. A blocked hit is arm 2 alone, and the HP the client is told, after
/// each swing that took some off, drops by the other hits only.
#[test]
fn a_monster_blocks_one_hit_in_a_hundred_over_its_br() {
    let (mut world, s, _) = blocker("20");
    let (mut hp, mut hits, mut blocked) = (14614u32, 0, 0);
    let (mut hurt, mut told) = (0, 0);
    for (_, packet) in over(&mut world, s, 100 * 39) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => {
                let before = hp;
                for hit in &d.entities[0].hits {
                    match hit.effect {
                        HitEffect::Damage { value, .. } => hp -= value.amount,
                        HitEffect::NoPayload { arm: 2 } => blocked += 1,
                        other => panic!("{other:?}"),
                    }
                    assert!(!hit.killing_blow);
                    hits += 1;
                }
                hurt += usize::from(hp != before);
            }
            Packet::EntityBarsUpdate(bars) => {
                assert_eq!(bars.hp, Some(hp));
                told += 1;
            }
            _ => {}
        }
    }
    assert_eq!(hits, 200);
    assert!((39..=41).contains(&blocked), "{blocked}");
    assert_eq!(told, hurt);
}

/// A swing whose hits the monster all blocks leaves its HP as it was, and the
/// selecting client is not told it again (no 0x3057) [V original server].
/// With a BR of 100 every hit is blocked.
#[test]
fn a_swing_blocked_whole_tells_no_hp() {
    let (mut world, s, mob) = blocker("100");
    let mut swings = 0;
    for (_, packet) in over(&mut world, s, 5 * 39) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Attack { damage: Some(_) },
                ..
            }) => swings += 1,
            Packet::EntityBarsUpdate(bars) if bars.unique_id == mob => panic!("{bars:?}"),
            _ => {}
        }
    }
    assert_eq!(swings, 5);
}

/// A client that has not selected the monster is not told its HP.
#[test]
fn only_a_selecting_client_is_told_the_hp() {
    let (seen, _, _) = fight(false);
    let told = |packet: &Packet| matches!(packet, Packet::EntityBarsUpdate(_));
    assert!(!seen.iter().any(|(_, packet)| told(packet)));
    let dies = |packet: &Packet| matches!(packet, Packet::EntityStateUpdate(_));
    assert!(seen.iter().any(|(_, packet)| dies(packet)));
}

/// The Tiger Woman stands while Hero attacks it (decision 0020, E4). A cancel
/// during a swing ends the attack with two `02 00`, and no swing follows.
#[test]
fn a_cancel_during_a_swing_ends_the_attack() {
    let (mut world, s, _, tiger) = against(arena(TIGER), hero());
    send(&mut world, s, attack(tiger));
    steps(&mut world, 30 * 30);
    let seen = opcodes(&frames(&mut world, s));
    assert!(
        seen.contains(&0xB070) && !seen.contains(&0xB021),
        "{seen:x?}"
    );
    send(&mut world, s, ObjectActionRequest::Cancel);
    let ended = (0xB074, vec![2, 0]);
    assert_eq!(frames(&mut world, s), [ended.clone(), ended]);
    steps(&mut world, 3 * 30);
    let seen = opcodes(&frames(&mut world, s));
    assert!(!seen.contains(&0xB070), "{seen:x?}");
}

/// A monster 200 units south: Hero is answered `01 01`, told where it walks, a
/// unit inside reach of it, and swings when it gets there, at its run speed (50
/// units a second) or its walk speed (16), as it goes. Its sword reaches 6 past
/// the bodies: its own of 4 and a Mangnyang's of 6 or the Tiger Woman's of 28.
#[test]
fn an_attacker_goes_into_reach_first() {
    for (ref_id, gap, walking, speed) in [
        ("1933", 15, false, 50.0),
        ("1933", 15, true, 16.0),
        ("1954", 37, false, 50.0),
    ] {
        let south = format!("{ref_id}\t25000\t969.0\t0.0\t1219.0\r\n");
        let (mut world, s, hero, mob) = against(arena(&south), hero());
        send(&mut world, s, CharacterActionRequest::gait(walking));
        frames(&mut world, s);
        send(&mut world, s, attack(mob));
        assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 1])]);
        steps(&mut world, 1);
        let goes = MovementResponse {
            unique_id: hero,
            has_destination: true,
            region: REGION,
            x: 969,
            y: 0,
            z: 1219 + gap,
            ..Default::default()
        };
        assert_eq!(frames(&mut world, s), [wire(goes)]);
        let way = (200 - gap) as f32;
        steps(&mut world, (way / speed * 30.0).ceil() as u64);
        assert_eq!(opcodes(&frames(&mut world, s)), [0xB070, 0x30BF]);
    }
}

/// On its way to a Mangnyang, Hero is asked to attack another one, the other
/// way: the request is answered `01 01` again, and in the next step Hero turns
/// to that one, which its first swing hits. One within reach it attacks where
/// it is: its client is told that it stops (0xB023) before it swings.
#[test]
fn a_request_on_the_way_takes_the_place_of_the_attack() {
    let south = "1933\t25000\t969.0\t0.0\t1219.0\r\n";
    for (north, turns) in [(1619.0, 0xB021), (1409.0, 0xB023)] {
        let north_row = format!("1933\t25000\t969.0\t0.0\t{north}\r\n");
        let (mut world, s, _, _) = against(arena(&[south, &north_row].concat()), hero());
        let at = |z: f32| move |(_, m): &(u32, &Monster)| m.position.z == z;
        let there = world.monsters().find(at(1219.0)).unwrap().0;
        let back = world.monsters().find(at(north)).unwrap().0;
        send(&mut world, s, attack(there));
        steps(&mut world, 10);
        frames(&mut world, s);
        send(&mut world, s, attack(back));
        assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 1])]);
        steps(&mut world, 1);
        assert_eq!(opcodes(&frames(&mut world, s))[0], turns);
        let mut struck = over(&mut world, s, 200).into_iter();
        let struck = struck.find_map(|(_, packet)| match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { target, .. }) => Some(target),
            _ => None,
        });
        assert_eq!(struck, Some(back));
    }
}

/// A request for a second Mangnyang during a swing at the first waits behind
/// it (`01 02`); when the swing ends (39 steps), it starts (`02 01`) and the
/// next swing hits the second.
#[test]
fn a_request_during_a_swing_waits_behind_it() {
    let two = [MANGNYANG, "1933\t25000\t969.0\t0.0\t1429.0\r\n"].concat();
    let (mut world, s, _, first) = against(arena(&two), hero());
    let second = world.monsters().nth(1).expect("it is placed").0;
    send(&mut world, s, attack(first));
    steps(&mut world, 1);
    frames(&mut world, s);
    send(&mut world, s, attack(second));
    assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 2])]);
    steps(&mut world, 38);
    assert_eq!(frames(&mut world, s), []);
    steps(&mut world, 1);
    let seen = over(&mut world, s, 1);
    let (_, Packet::ObjectActionResponse(starts)) = &seen[0] else {
        panic!("the request starts");
    };
    assert_eq!(*starts, ObjectActionResponse::Ended { queue_len: 1 });
    let (_, Packet::ObjectActionUpdate(ObjectActionUpdate::Success { target, .. })) = &seen[1]
    else {
        panic!("a swing follows");
    };
    assert_eq!(*target, second);
}

/// An attack's target is checked when the attack starts, not when it is asked
/// for [F OpenVSRO, 3fd41c714]. Asked for again during the swing that killed
/// it, the Mangnyang waits (`01 02`); when the swing ends, the request starts
/// (`02 01`), is refused for the target (0xB070 `02 06 30`) and ends (`02
/// 00`), as on the vSRO server (`packet_dump/0xb070.log:531`) [V capture, peer
/// vSRO]. Asked for while its body lies, and when that is gone, it is refused
/// so in the next step.
#[test]
fn an_attack_is_checked_for_its_target_when_it_starts() {
    let (mut world, s, _, mob) = against(arena(MANGNYANG), hero());
    until_dead(&mut world, s, mob);
    let b074 = |a, b| (0xB074, vec![a, b]);
    let refused = [(0xB070, vec![2, 6, 0x30]), b074(2, 0)];
    send(&mut world, s, attack(mob));
    assert_eq!(frames(&mut world, s), [b074(1, 2)]);
    steps(&mut world, 38);
    assert_eq!(frames(&mut world, s), []);
    steps(&mut world, 1);
    let waited = [&[b074(2, 1)][..], &refused].concat();
    assert_eq!(frames(&mut world, s), waited);
    send(&mut world, s, attack(mob));
    assert_eq!(frames(&mut world, s), [b074(1, 1)]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), refused);
    steps(&mut world, 150);
    frames(&mut world, s);
    assert!(world.monster(mob).is_none());
    send(&mut world, s, attack(mob));
    assert_eq!(frames(&mut world, s), [b074(1, 1)]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), refused);
}

/// A pickup asked for while a swing runs waits behind it (`01 02`), takes over
/// when it ends (`02 01`), and then runs; no swing follows.
#[test]
fn a_pickup_waits_behind_a_swing() {
    let mut refdata = arena(TIGER);
    add_piles(&mut refdata);
    let (mut world, s, hero, tiger) = against(refdata, hero());
    let pile = drop_pile(&mut world, 47, 974.0, 1419.0);
    send(&mut world, s, attack(tiger));
    steps(&mut world, 1);
    send(&mut world, s, pickup(pile));
    steps(&mut world, 2 * 39);
    let seen = frames(&mut world, s);
    let answers = seen.iter().filter(|f| f.0 == 0xB074).map(|f| &f.1[..]);
    let expected = [[1, 1], [1, 2], [2, 1], [2, 0]];
    assert_eq!(answers.collect::<Vec<_>>(), expected);
    assert_eq!(seen.iter().filter(|f| f.0 == 0xB070).count(), 1);
    assert_eq!(world.player(hero).unwrap().character.gold, 47);
}
