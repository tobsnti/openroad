//! The basic attack in-process: what a request for it is answered, what its
//! swings do to a monster and what becomes of a killed one.

use packets::agent::ingame::{
    ActionKind, EntityBarsUpdate, HitEffect, ObjectActionRequest, ObjectActionResponse,
    ObjectActionUpdate,
};
use packets::agent::prelude::{MovementResponse, SelectEntityRequest};
use packets::Packet;

use super::{against, hero, MANGNYANG, TIGER};
use crate::features::testing::fight::{arena, attack, over};
use crate::features::testing::{frames, opcodes, row, send, steps, wire, REGION};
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
/// Mangnyang), and the client is told the HP left after each. The hit that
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

/// Hero, who selected MOB_TK_BONEGENERAL, attacks it. The monster has the
/// values of the user's data (`characterdata_5000.txt:1640`: level 80, 14614
/// HP, PD 838, PAR 80, ER 157) but its BR, which is `br`. The world, the
/// session and the monster's uid.
fn blocker(br: &str) -> (World, SessionId, u32) {
    let model = [(1, "3809"), (9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let values = [
        (57, "80"),
        (59, "14614"),
        (71, "838"),
        (73, "80"),
        (75, "157"),
        (76, br),
    ];
    let mut refdata = arena("3809\t25000\t979.0\t0.0\t1419.0\r\n");
    refdata.add_characters(&row(80, &[&model[..], &values[..]].concat()));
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

/// A Mangnyang 200 units south: Hero is answered `01 01`, told where it walks,
/// a unit inside reach of it (the sword's 6 and 10 for the bodies), and swings
/// when it gets there, at its run speed (50 units a second).
#[test]
fn an_attacker_walks_into_reach_first() {
    let south = "1933\t25000\t969.0\t0.0\t1219.0\r\n";
    let (mut world, s, hero, mob) = against(arena(south), hero());
    send(&mut world, s, attack(mob));
    assert_eq!(frames(&mut world, s), [(0xB074, vec![1, 1])]);
    steps(&mut world, 1);
    let walks = MovementResponse {
        unique_id: hero,
        has_destination: true,
        region: REGION,
        x: 969,
        y: 0,
        z: 1219 + 15,
        angle: 0,
    };
    assert_eq!(frames(&mut world, s), [wire(walks)]);
    steps(&mut world, (185.0f32 / 50.0 * 30.0).ceil() as u64);
    assert_eq!(opcodes(&frames(&mut world, s)), [0xB070]);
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
    let (starts, swing) = match &over(&mut world, s, 1)[..] {
        [(_, Packet::ObjectActionResponse(starts)), (_, Packet::ObjectActionUpdate(ObjectActionUpdate::Success { target, .. })), ..] => {
            (starts.clone(), *target)
        }
        _ => panic!("a swing follows"),
    };
    assert_eq!(starts, ObjectActionResponse::Ended { queue_len: 1 });
    assert_eq!(swing, second);
}

/// An attack's target is checked when the attack starts, not when it is asked
/// for [F OpenVSRO, 3fd41c714]. Asked for again during the swing that killed
/// it, the Mangnyang waits (`01 02`); when the swing ends, the request starts
/// (`02 01`), is refused for the target (0xB070 `02 06 30`) and ends (`02
/// 00`), as on the vSRO server (`packet_dump/0xb070.log:531`) [V capture, peer
/// vSRO]. Asked for twice while its body lies, the first is answered `01 01`
/// and the second waits; each is refused so in the next step, the first
/// ending with `02 01`, as one request waits behind it [F OpenVSRO,
/// 3fd41c714]. When the body is gone, it is the same.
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
    send(&mut world, s, attack(mob));
    assert_eq!(frames(&mut world, s), [b074(1, 1), b074(1, 2)]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), [refused[0].clone(), b074(2, 1)]);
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

/// Hero attacks the Mangnyang `mob` up to the step it dies in, whose frames
/// are taken.
fn until_dead(world: &mut World, session: SessionId, mob: u32) {
    send(world, session, attack(mob));
    while !opcodes(&frames(world, session)).contains(&0x30BF) {
        world.step();
    }
}

/// The killed Mangnyang's body lies 150 steps (5 s); then Hero is told it is
/// gone (0x3016), and it leaves the world. 420 to 510 steps (14 to 17 s) after
/// its death, the monster of its row comes back under a new uid, standing at
/// the row with full HP, as a single spawn whose last byte is 1.
#[test]
fn a_killed_monster_is_taken_away_and_its_row_comes_back() {
    let (mut world, s, _, mob) = against(arena(MANGNYANG), hero());
    until_dead(&mut world, s, mob);
    let (mut gone, mut back) = (Vec::new(), None);
    for step in 1..=510 {
        steps(&mut world, 1);
        for (opcode, body) in frames(&mut world, s) {
            match opcode {
                0x3016 => gone.push((step, body)),
                0x3015 => back = Some((step, body)),
                _ => {}
            }
        }
    }
    assert_eq!(gone, [(150, mob.to_le_bytes().to_vec())]);
    let (step, spawn) = back.expect("it comes back");
    assert!(step >= 420, "{step}");
    let (new, m) = world.monsters().next().expect("it is placed");
    assert_ne!(new, mob);
    let placed = (m.ref_id, m.position.x, m.position.z, m.hp, m.walk);
    assert_eq!(placed, (1933, 979.0, 1419.0, 54, None));
    assert_eq!(spawn[4..8], new.to_le_bytes());
    assert_eq!(spawn.last(), Some(&1));
}
