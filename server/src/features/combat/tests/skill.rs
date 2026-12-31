//! Attack skills in-process: their casting time, costs and cooldowns, and the
//! chains.

use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, CharacterActionRequest, MovementRequest,
    ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate, SkillEnd,
};
use packets::Packet;

use super::{against, hero, TIGER};
use crate::features::combat::api::{break_off, casts, slay};
use crate::features::movement::api::{motion, Motion};
use crate::features::testing::fight::{arena, attack, over};
use crate::features::testing::{frames, opcodes, row, send, steps, REGION};
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// The sword's SKILL_CH_SWORD_SMASH_A_01, the three steps of
/// SKILL_CH_SWORD_CHAIN_A, SMASH_B_01 and SMASH_D_01, and the spear's
/// SKILL_CH_SPEAR_PIERCE_A_01, in the columns the server reads of the user's
/// rows (skilldata_5000.txt:3, :6 to :8, :4 and :41, skilldata_10000.txt:2128):
/// id, code, chain, cast, duration, reuse, weapons, MP, 'att' share and adds,
/// Action_Overlap.
const SKILLS: &str = "3\tSKILL_CH_SWORD_SMASH_A_01\t0\t411\t1022\t3000\t2\t3\t19\t143\t15\t18\t33554432\n\
                      6\tSKILL_CH_SWORD_CHAIN_A_1S_01\t7\t0\t428\t8000\t2\t3\t32\t30\t18\t22\t0\n\
                      7\tSKILL_CH_SWORD_CHAIN_A_2S_01\t8\t0\t612\t0\t2\t3\t0\t53\t18\t22\t0\n\
                      8\tSKILL_CH_SWORD_CHAIN_A_3S_01\t0\t0\t993\t0\t2\t3\t0\t120\t18\t22\t0\n\
                      4\tSKILL_CH_SWORD_SMASH_B_01\t0\t500\t1100\t3000\t2\t3\t91\t160\t64\t78\t50331648\n\
                      7128\tSKILL_CH_SWORD_SMASH_D_01\t7140\t294\t834\t3000\t2\t3\t550\t113\t351\t429\t33554432\n\
                      41\tSKILL_CH_SPEAR_PIERCE_A_01\t0\t568\t1032\t4000\t4\t5\t29\t160\t18\t23\t285212672";

/// Hero, who learned `skills` and has `mp` of its 239 MP, next to the Tiger
/// Woman in a world with [`SKILLS`]: its session, its uid and the Tiger
/// Woman's.
fn skilled(skills: &[u32], mp: u32) -> (World, SessionId, u32, u32) {
    skilled_from(SKILLS, skills, mp)
}

/// [`skilled`] with the skill rows `rows`.
fn skilled_from(rows: &str, skills: &[u32], mp: u32) -> (World, SessionId, u32, u32) {
    let mut refdata = arena(TIGER);
    for line in rows.lines() {
        let values: [&str; 13] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let [id, code, chain, casting, duration, reuse, w1, w2, cost, share, least, most, overlap] =
            values;
        let columns = [(1, id), (3, code), (8, "2"), (9, chain)];
        let times = [(12, casting), (13, duration), (14, reuse), (18, overlap)];
        let more = [(22, "1"), (50, w1), (51, w2), (53, cost)];
        let att = ["6386804", "5", share, least, most, share];
        let params: Vec<_> = (69..).zip(att).collect();
        let values = [&columns[..], &times[..], &more[..], &params[..]].concat();
        refdata.add_skills(&row(119, &values)).unwrap();
    }
    let skills = skills.to_vec();
    against(
        refdata,
        Character {
            skills,
            mp,
            ..hero()
        },
    )
}

pub(super) fn cast(skill: u32, target: u32) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: skill,
        target: ActionTarget::Entity { unique_id: target },
    })
}

/// A request taken with `queue_len` attacks, and one refused on arrival with
/// `code`, 0x30 above it, while `queue_len` attacks run.
fn taken(queue_len: u8) -> (u16, Vec<u8>) {
    (0xB074, vec![1, queue_len])
}

fn refused(code: u8, queue_len: u8) -> [(u16, Vec<u8>); 2] {
    let answer = vec![3, queue_len, 4, 0x40];
    [(0xB070, vec![2, code, 0x30]), (0xB074, answer)]
}

const NO_MP: u8 = 0x04;
const COOLING: u8 = 0x05;
const WRONG_WEAPON: u8 = 0x0D;
const BROKEN_WEAPON: u8 = 0x0F;

/// SMASH (411 ms cast, 1022 ms action, 19 MP) at the Tiger Woman: `01 01`,
/// its 0xB070 without hits, and 13 steps (411 ms) later a 0xB071 of the same
/// instance with its hit, as Hero pays the 19 MP (0x3057 from 4). The cast
/// ends 43 steps (1433 ms) after its 0xB070 with `02 00`, and no swing
/// follows. Asked again within its 3 s reuse (90 steps), it is refused; after,
/// it is taken.
#[test]
fn an_attack_skill_lands_its_hit_after_its_casting_time() {
    let (mut world, s, hero, tiger) = skilled(&[3], 239);
    send(&mut world, s, cast(3, tiger));
    let (mut casts, mut lands, mut costs, mut answers) = (vec![], vec![], vec![], vec![]);
    for (step, packet) in over(&mut world, s, 80) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                skill_id,
                instance,
                kind,
                ..
            }) => casts.push((step, skill_id, instance, kind)),
            Packet::SkillEnd(SkillEnd::Success {
                instance,
                target,
                kind: ActionKind::Attack { damage: Some(d) },
            }) => lands.push((step, instance, target, d.entities[0].hits.len())),
            Packet::EntityBarsUpdate(bars) if bars.source == 4 => {
                costs.push((step, bars.unique_id, bars.mp))
            }
            Packet::ObjectActionResponse(r) => answers.push((step, r)),
            _ => {}
        }
    }
    let instance = casts[0].2;
    assert_eq!(casts, [(1, 3, instance, ActionKind::None)]);
    assert_eq!(lands, [(14, instance, tiger, 1)]);
    assert_eq!(costs, [(14, hero, Some(239 - 19))]);
    let started = ObjectActionResponse::Started { queue_len: 1 };
    let ended = ObjectActionResponse::Ended { queue_len: 0 };
    assert_eq!(answers, [(0, started), (44, ended)]);
    frames(&mut world, s);
    send(&mut world, s, cast(3, tiger));
    assert_eq!(frames(&mut world, s), refused(COOLING, 0));
    steps(&mut world, 20);
    frames(&mut world, s);
    send(&mut world, s, cast(3, tiger));
    assert_eq!(frames(&mut world, s), [taken(1)]);
}

/// PIERCE wants a spear, and Hero holds a sword; SMASH costs 19 MP, and Hero
/// has 10. Both are refused, and nothing is cast.
#[test]
fn a_skill_is_refused_for_the_weapon_and_for_the_mp() {
    let (mut world, s, _, tiger) = skilled(&[3, 41], 10);
    send(&mut world, s, cast(41, tiger));
    assert_eq!(frames(&mut world, s), refused(WRONG_WEAPON, 0));
    send(&mut world, s, cast(3, tiger));
    assert_eq!(frames(&mut world, s), refused(NO_MP, 0));
    steps(&mut world, 1);
    let seen = opcodes(&frames(&mut world, s));
    assert!(!seen.contains(&0xB070), "{seen:x?}");
}

/// With a broken sword every skill that asks for a weapon is refused for that,
/// SMASH as well as PIERCE, which wants a spear [F OpenVSRO, e404152d5].
#[test]
fn a_skill_is_refused_for_a_broken_weapon() {
    let (mut world, s, uid, tiger) = skilled(&[3, 41], 239);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.equipment[0].wear = 1;
    for skill in [3, 41] {
        send(&mut world, s, cast(skill, tiger));
        assert_eq!(frames(&mut world, s), refused(BROKEN_WEAPON, 0));
    }
}

/// SKILL_EU_WARRIOR_ONEHANDA_SHIELD_A_01 (skilldata_10000.txt, id 8699) names
/// no weapon, but the European shield (`'reqi' 4 2`): without one, or with the
/// Chinese one, it is refused as with a wrong weapon, and with a broken one as
/// with a broken weapon; a broken sword does not matter [F OpenVSRO,
/// e404152d5].
#[test]
fn a_skill_that_names_gear_wants_a_whole_piece_of_it() {
    let mut refdata = arena(TIGER);
    let columns = [(1, "8699"), (8, "2"), (13, "1500"), (14, "4000")];
    let any = [(22, "1"), (50, "255"), (51, "255"), (53, "44")];
    let params = [
        "6386804",
        "5",
        "138",
        "34",
        "42",
        "0",
        "1919250793",
        "4",
        "2",
    ];
    let params: Vec<_> = (69..).zip(params).collect();
    let bash = row(119, &[&columns[..], &any[..], &params[..]].concat());
    refdata.add_skills(&bash).unwrap();
    // ITEM_CH_SHIELD_01_A_DEF and ITEM_EU_SHIELD_01_A_DEF
    // (itemdata_15000.txt:491 and :501).
    for (id, of, durability) in [("10886", "1", "46"), ("10896", "2", "41")] {
        let kind = [(1, id), (9, "3"), (10, "1"), (11, "4"), (12, of)];
        let shield = row(160, &[&kind[..], &[(63, durability)]].concat());
        refdata.add_items(&shield).unwrap();
    }
    let skills = vec![8699];
    let (mut world, s, uid, tiger) = against(refdata, Character { skills, ..hero() });
    let worn = |shield, wear| Item {
        wear,
        ..Item::one(7, shield)
    };
    for (shield, answer) in [
        (None, Err(WRONG_WEAPON)),
        (Some(worn(10886, 0)), Err(WRONG_WEAPON)),
        (Some(worn(10896, 41)), Err(BROKEN_WEAPON)),
        (Some(worn(10896, 40)), Ok(())),
    ] {
        let hero = &mut world.player_mut(uid).unwrap().character;
        hero.equipment[0].wear = 1;
        hero.equipment.truncate(1);
        hero.equipment.extend(shield);
        send(&mut world, s, cast(8699, tiger));
        let expected = match answer {
            Ok(()) => vec![taken(1)],
            Err(code) => refused(code, 0).into(),
        };
        assert_eq!(frames(&mut world, s), expected);
    }
}

/// PIERCE wants a spear, and Hero holds a sword. Asked for while PIERCE cools
/// down, it is refused for the cooldown, which the original checks before the
/// weapon [V original server]. As Hero cannot change weapons yet, CHAIN_A's
/// first step chains into PIERCE here, which casts it without a request's
/// checks.
#[test]
fn a_skill_is_refused_for_its_cooldown_before_the_weapon() {
    let rows = SKILLS.replace("CHAIN_A_1S_01\t7", "CHAIN_A_1S_01\t41");
    let (mut world, s, _, tiger) = skilled_from(&rows, &[6, 41], 239);
    send(&mut world, s, cast(6, tiger));
    let mut casts = Vec::new();
    for (step, packet) in over(&mut world, s, 15) {
        if let Packet::ObjectActionUpdate(ObjectActionUpdate::Success { skill_id, .. }) = packet {
            casts.push((step, skill_id));
        }
    }
    assert_eq!(casts, [(1, 6), (14, 41)]);
    frames(&mut world, s);
    send(&mut world, s, cast(41, tiger));
    assert_eq!(frames(&mut world, s), refused(COOLING, 1));
}

/// SMASH A and D share group 2 (Action_Overlap 0x02000000), CHAIN_A has
/// none. After SMASH A, D is refused for the group's cooldown and CHAIN_A is
/// taken; D with its Action_ReuseDelay set to 0 is taken at once (and costing
/// A's 19 MP, which Hero has) [V original server].
#[test]
fn a_skill_cools_down_with_its_group() {
    let after_smash = |rows: &str| {
        let (mut world, s, _, tiger) = skilled_from(rows, &[3, 6, 7128], 239);
        send(&mut world, s, cast(3, tiger));
        over(&mut world, s, 46);
        frames(&mut world, s);
        (world, s, tiger)
    };
    let (mut world, s, tiger) = after_smash(SKILLS);
    send(&mut world, s, cast(7128, tiger));
    assert_eq!(frames(&mut world, s), refused(COOLING, 0));
    send(&mut world, s, cast(6, tiger));
    assert_eq!(frames(&mut world, s), [taken(1)]);
    let free = SKILLS.replace("834\t3000\t2\t3\t550", "834\t0\t2\t3\t19");
    let (mut world, s, tiger) = after_smash(&free);
    send(&mut world, s, cast(7128, tiger));
    assert_eq!(frames(&mut world, s), [taken(1)]);
}

/// A swing, even cancelled, bars the next attack for its duration (36 steps
/// from its 0xB070): SMASH is taken (`01 01`) and ends without a word
/// (`02 00`), and a new swing at the Tiger Woman waits in reach until then.
#[test]
fn a_cancelled_swing_still_bars_the_next_attack() {
    let (mut world, s, _, tiger) = skilled(&[3], 239);
    send(&mut world, s, attack(tiger));
    steps(&mut world, 1);
    send(&mut world, s, ObjectActionRequest::Cancel);
    steps(&mut world, 1);
    frames(&mut world, s);
    send(&mut world, s, cast(3, tiger));
    assert_eq!(frames(&mut world, s), [taken(1)]);
    steps(&mut world, 1);
    assert_eq!(frames(&mut world, s), [(0xB074, vec![2, 0])]);
    send(&mut world, s, attack(tiger));
    let swing = over(&mut world, s, 50)
        .into_iter()
        .find(|(_, p)| matches!(p, Packet::ObjectActionUpdate(_)));
    assert_eq!(swing.expect("it swings").0, 34);
}

/// A cancel during SMASH drops the swing that waits behind it (`02 01`), and
/// the next is refused (`03 01 04 40`): SMASH hits and ends as if nobody had
/// asked [F OpenVSRO, e404152d5].
#[test]
fn a_cancel_does_not_end_a_cast() {
    let (mut world, s, _, tiger) = skilled(&[3], 239);
    send(&mut world, s, cast(3, tiger));
    steps(&mut world, 1);
    send(&mut world, s, attack(tiger));
    frames(&mut world, s);
    for answer in [vec![2, 1], vec![3, 1, 4, 0x40]] {
        send(&mut world, s, ObjectActionRequest::Cancel);
        assert_eq!(frames(&mut world, s), [(0xB074, answer)]);
    }
    let sent = over(&mut world, s, 60).into_iter();
    let sent = sent.filter_map(|(step, packet)| match packet {
        Packet::SkillEnd(_) => Some((step, 0xB071)),
        Packet::ObjectActionResponse(_) => Some((step, 0xB074)),
        Packet::ObjectActionUpdate(_) => Some((step, 0xB070)),
        _ => None,
    });
    assert_eq!(sent.collect::<Vec<_>>(), [(13, 0xB071), (43, 0xB074)]);
}

/// SMASH comes to nothing (0xB071 `02`) and costs no MP if within its casting time the Tiger
/// Woman dies, Hero breaks off what it does, or its MP runs short. It is told in the next step, at
/// once, or when the hits were due, and from then on Hero may walk. The attack ends when SMASH
/// would have (`02 00`), but one that was broken off at once [F OpenVSRO, e404152d5].
#[test]
fn a_cast_that_comes_to_nothing_costs_nothing() {
    type Spoil = fn(&mut World, u32, u32);
    let dies: Spoil = |world, _, tiger| assert!(slay(world, None, tiger));
    let breaks_off: Spoil = |world, uid, _| break_off(world, uid);
    let runs_short: Spoil = |world, uid, _| world.player_mut(uid).unwrap().character.mp = 10;
    for (spoil, told, ends) in [(dies, 1, 39), (breaks_off, 0, 0), (runs_short, 9, 39)] {
        let (mut world, s, uid, tiger) = skilled(&[3], 239);
        send(&mut world, s, cast(3, tiger));
        steps(&mut world, 5);
        spoil(&mut world, uid, tiger);
        let mut seen = over(&mut world, s, told + 1);
        assert!(!casts(&world, uid));
        let later = over(&mut world, s, 50).into_iter();
        seen.extend(later.map(|(step, packet)| (told + 1 + step, packet)));
        let (mut instances, mut sent) = (vec![], vec![]);
        for (step, packet) in seen {
            match packet {
                Packet::ObjectActionUpdate(ObjectActionUpdate::Success { instance, .. }) => {
                    instances.push(instance)
                }
                Packet::SkillEnd(SkillEnd::Failure { error: 0, instance }) => {
                    instances.push(instance);
                    sent.push((step, 0xB071));
                }
                Packet::SkillEnd(_) => panic!("it hits"),
                Packet::EntityBarsUpdate(bars) if bars.source == 4 => sent.push((step, 0x3057)),
                Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len: 0 }) => {
                    sent.push((step, 0xB074))
                }
                _ => {}
            }
        }
        assert_eq!(sent, [(told, 0xB071), (ends, 0xB074)]);
        assert_eq!(instances, [instances[0]; 2]);
    }
}

/// CHAIN_A at the Tiger Woman: its first step, without casting time, hits in
/// its 0xB070 and costs 32 MP; when it ends (428 ms, 13 steps) the second
/// step is cast, 19 steps (612 ms) later the third, each hitting in its
/// 0xB070 and costing nothing, and 30 steps (993 ms) after the third the
/// attack ends (`02 00`).
#[test]
fn a_chain_casts_its_steps_one_after_another() {
    let (mut world, s, _, tiger) = skilled(&[6], 239);
    send(&mut world, s, cast(6, tiger));
    let (mut casts, mut costs, mut answers) = (vec![], vec![], vec![]);
    for (step, packet) in over(&mut world, s, 80) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                skill_id,
                kind: ActionKind::Attack { damage: Some(d) },
                ..
            }) => casts.push((step, skill_id, d.entities[0].hits.len())),
            Packet::EntityBarsUpdate(bars) if bars.source == 4 => costs.push((step, bars.mp)),
            Packet::ObjectActionResponse(r) => answers.push((step, r)),
            _ => {}
        }
    }
    assert_eq!(casts, [(1, 6, 1), (14, 7, 1), (33, 8, 1)]);
    assert_eq!(costs, [(1, Some(239 - 32))]);
    let started = ObjectActionResponse::Started { queue_len: 1 };
    let ended = ObjectActionResponse::Ended { queue_len: 0 };
    assert_eq!(answers, [(0, started), (63, ended)]);
}

/// With 40 MP, CHAIN_A (32 MP) is asked for while SMASH (19 MP) is cast, and
/// waits (`01 02`). When SMASH ends (`02 01`) 21 MP are left, and the waiting
/// CHAIN_A is checked again, as the original checks it [V original server]:
/// it is refused for the MP (0xB070 `02 04 30`) and ends (`02 00`)
/// [F OpenVSRO, 3fd41c714], without a cast.
#[test]
fn a_waiting_skill_is_checked_again_when_it_starts() {
    let (mut world, s, _, tiger) = skilled(&[3, 6], 40);
    send(&mut world, s, cast(3, tiger));
    steps(&mut world, 1);
    send(&mut world, s, cast(6, tiger));
    let (mut casts, mut costs, mut answers) = (vec![], vec![], vec![]);
    for (step, packet) in over(&mut world, s, 80) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { skill_id, .. }) => {
                casts.push((step, skill_id))
            }
            Packet::EntityBarsUpdate(bars) if bars.source == 4 => costs.push((step, bars.mp)),
            Packet::ObjectActionResponse(_) | Packet::ObjectActionUpdate(_) => {
                let (opcode, body) = packet.into_serialize();
                answers.push((step, opcode, body.to_vec()));
            }
            _ => {}
        }
    }
    assert_eq!(casts, [(0, 3)]);
    assert_eq!(costs, [(13, Some(21))]);
    let expected = [
        (0, 0xB074, vec![1, 1]),
        (0, 0xB074, vec![1, 2]),
        (43, 0xB074, vec![2, 1]),
        (43, 0xB070, vec![2, NO_MP, 0x30]),
        (43, 0xB074, vec![2, 0]),
    ];
    assert_eq!(answers, expected);
}

/// Until SMASH hits, and until the last step of the chain begins, Hero neither
/// sits down nor walks, and its client is told nothing [F OpenVSRO,
/// e404152d5].
#[test]
fn who_casts_stays_where_it_is() {
    let way = MovementRequest::ToLocation {
        region: REGION,
        x: 969,
        y: 0,
        z: 1219,
    };
    let seat = Packet::from(CharacterActionRequest::sit_stand());
    for (request, does) in [(seat, Motion::Changes), (way.into(), Motion::Runs)] {
        for (skill, over) in [(3, 14), (6, 33)] {
            let (mut world, s, uid, tiger) = skilled(&[skill], 239);
            send(&mut world, s, cast(skill, tiger));
            steps(&mut world, over - 1);
            frames(&mut world, s);
            send(&mut world, s, request.clone());
            assert_eq!(frames(&mut world, s), []);
            assert_eq!(motion(&world, uid), Motion::Stands, "{skill}");
            steps(&mut world, 1);
            send(&mut world, s, request.clone());
            assert_eq!(motion(&world, uid), does, "{skill}");
        }
    }
}

/// The chain has not begun while Hero is on its way to the target.
#[test]
fn who_goes_to_cast_sits_down() {
    let (mut world, s, uid, tiger) = skilled(&[6], 239);
    let hero = world.player_mut(uid).expect("Hero is in the game");
    hero.character.position.z += 200.0;
    send(&mut world, s, cast(6, tiger));
    steps(&mut world, 10);
    assert_eq!(motion(&world, uid), Motion::Runs);
    send(&mut world, s, CharacterActionRequest::sit_stand());
    assert_eq!(motion(&world, uid), Motion::Changes);
}
