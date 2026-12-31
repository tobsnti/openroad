//! A character's progress in-process: free stat points, masteries and skills.

use bytes::Bytes;
use packets::agent::ingame::{
    CharacterPointsUpdate, CharacterStatsUpdate, IncreaseIntRequest, IncreaseStrRequest,
    IncreaseStrResponse, MasteryLearnRequest, MasteryLearnResponse, SkillLearnRequest,
    SkillLearnResponse,
};

use super::api::{grant_exp as grant, raise_level};
use crate::features::testing::{character, frames, row, send, shard, wire, EUROPEAN, MODEL};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{Event, Reason, SessionId, World};

mod beginner;
mod withdraw;

/// Level 10 with STR and INT 20 and one free stat point.
fn hero() -> Character {
    Character {
        stat_points: 1,
        ..character("Hero", 969.0, 1419.0)
    }
}

/// `hero` in the game, in a world that knows the leveldata rows `levels` and
/// the skilldata rows `skills`.
fn entered(hero: Character, levels: &str, skills: &[String]) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    refdata.add_levels(levels).unwrap();
    refdata.add_skills(&skills.join("\n")).unwrap();
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, uid) = cast[0];
    (world, s, uid)
}

/// One free point: +STR is answered with the new values (STR 21, the
/// maximum HP of level 10 with it, 250, and the bare hands' attack of 21 *
/// 30.6 % to 21 * 34.2 %) and then `01`, as the vSRO server answers; the HP
/// stay where they entered (239). With no point left, +INT is answered `02`
/// with the original's 0x7406 and nothing else.
#[test]
fn a_free_point_raises_str_and_then_none_is_left() {
    let (mut world, s, uid) = entered(hero(), "", &[]);
    send(&mut world, s, IncreaseStrRequest);
    let values = CharacterStatsUpdate {
        phys_attack_min: 6,
        phys_attack_max: 7,
        mag_attack_min: 9,
        mag_attack_max: 10,
        phys_defense: 0,
        mag_defense: 0,
        hit_rate: 20,
        parry_rate: 20,
        max_hp: 250,
        max_mp: 239,
        strength: 21,
        intelligence: 20,
    };
    let raised = [wire(values), wire(IncreaseStrResponse::Success)];
    assert_eq!(frames(&mut world, s), raised);
    send(&mut world, s, IncreaseIntRequest);
    assert_eq!(frames(&mut world, s), [(0xB051, vec![0x02, 0x06, 0x74])]);
    let c = &world.player(uid).unwrap().character;
    assert_eq!(
        (c.strength, c.intellect, c.stat_points, c.hp),
        (21, 20, 0, 239)
    );
}

/// A death took Hero from level 17 to 16. One gain brings him back, which gives
/// him nothing again, and on to level 18, which gives STR, INT and three points.
#[test]
fn a_level_taken_by_a_death_gives_no_points_again() {
    let fallen = Character {
        level: 16,
        max_level: 17,
        exp: 127_800,
        ..hero()
    };
    let levels = "16\t127840\t1\t0\t0\t376\r\n17\t161798\t1\t0\t0\t400";
    let (mut world, s, uid) = entered(fallen, levels, &[]);
    assert_eq!(grant(&mut world, uid, 40 + 161_798), Some((true, 18)));
    let c = &world.player(uid).unwrap().character;
    let has = (c.max_level, c.strength, c.intellect, c.stat_points);
    assert_eq!(has, (18, 21, 21, 4));
    let told = frames(&mut world, s).into_iter();
    let told = told.filter(|(opcode, _)| *opcode == 0x3056);
    // A level-up's frame ends with the free points.
    let points = told.map(|(_, body)| body[body.len() - 2..].to_vec());
    assert_eq!(points.collect::<Vec<_>>(), [[1, 0], [4, 0]]);
}

/// The bench has a character rise as a gain does; one that is as high stays as it is.
#[test]
fn the_bench_raises_a_character_to_a_level() {
    let young = Character {
        level: 16,
        max_level: 16,
        exp: 127_800,
        ..hero()
    };
    let levels = "16\t127840\t1\t0\t0\t376\r\n17\t161798\t1\t0\t0\t400";
    let (mut world, s, uid) = entered(young, levels, &[]);
    assert_eq!(raise_level(&mut world, uid, 18), Some(18));
    assert_eq!(raise_level(&mut world, uid, 17), Some(18));
    assert_eq!(raise_level(&mut world, uid + 1, 18), None);
    assert_eq!(world.player(uid).unwrap().character.exp, 0);
    let told = frames(&mut world, s).into_iter();
    assert_eq!(told.filter(|(opcode, _)| *opcode == 0x3056).count(), 2);
}

fn raise(
    world: &mut World,
    session: SessionId,
    mastery_id: u32,
    amount: u8,
) -> Vec<(u16, Vec<u8>)> {
    let request = MasteryLearnRequest { mastery_id, amount };
    send(world, session, request);
    frames(world, session)
}

fn mastery_refused(code: u16) -> Vec<(u16, Vec<u8>)> {
    vec![wire(MasteryLearnResponse::Failure(code))]
}

/// The original's rules for a mastery level [V original server], at level 10
/// with 5 SP: Bicheon (257) from 5 to 6 costs 2 (`leveldata.txt:5`) and leaves
/// 3, too few for 7 (4, `leveldata.txt:6`); 258 at 10 may not pass the level;
/// 0x0D is none of the character's; a request for two levels is refused
/// unread. The first level of 259 is free, so nothing is sent of the SP
/// [F OpenVSRO, e404152d5: `CGCharSkillBlock::RaiseMastery`]. A raise also
/// sends the values, after the answer.
#[test]
fn a_mastery_rises_one_level_by_the_originals_rules() {
    let hero = Character {
        skill_points: 5,
        masteries: vec![(257, 5), (258, 10), (259, 0)],
        ..hero()
    };
    let (mut world, s, uid) = entered(hero, "5\t2938\t2\r\n6\t5640\t4\r\n", &[]);
    let sp = CharacterPointsUpdate::Sp {
        amount: 3,
        display: 0,
    };
    let up = |mastery_id, new_level| {
        wire(MasteryLearnResponse::Success {
            mastery_id,
            new_level,
        })
    };
    // Bare hands: the values stay those of level 10 with STR and INT 20.
    let values = CharacterStatsUpdate {
        phys_attack_min: 6,
        phys_attack_max: 6,
        mag_attack_min: 9,
        mag_attack_max: 10,
        phys_defense: 0,
        mag_defense: 0,
        hit_rate: 20,
        parry_rate: 20,
        max_hp: 239,
        max_mp: 239,
        strength: 20,
        intelligence: 20,
    };
    let values = wire(values);
    let raised = [wire(sp), up(257, 6), values.clone()];
    assert_eq!(raise(&mut world, s, 257, 1), raised);
    assert_eq!(raise(&mut world, s, 259, 1), [up(259, 1), values]);
    assert_eq!(raise(&mut world, s, 257, 1), mastery_refused(0x3802));
    assert_eq!(raise(&mut world, s, 258, 1), mastery_refused(0x3804));
    assert_eq!(raise(&mut world, s, 0x0D, 1), mastery_refused(0x3801));
    assert_eq!(raise(&mut world, s, 259, 2), []);
    let unread = Event::Rejected {
        session: s,
        opcode: 0x70A2,
        len: 5,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [unread]);
    let c = &world.player(uid).unwrap().character;
    assert_eq!(
        (c.skill_points, &c.masteries[..]),
        (3, &[(257, 6), (258, 10), (259, 1)][..])
    );
}

/// A Chinese character's masteries add up to 330 at most [V original server].
#[test]
fn the_masteries_of_a_chinese_character_add_up_to_330_at_most() {
    let hero = Character {
        level: 110,
        skill_points: 1000,
        masteries: vec![(257, 110), (258, 110), (259, 110), (273, 0)],
        ..hero()
    };
    let (mut world, s, _) = entered(hero, "1\t118\t1\r\n", &[]);
    assert_eq!(raise(&mut world, s, 273, 1), mastery_refused(0x3805));
}

/// [V original server]
#[test]
fn the_masteries_of_a_european_add_up_to_twice_its_level_and_to_240_at_most() {
    for (level, [first, second], rises) in [
        (10, [10, 9], true),
        (10, [10, 10], false),
        (125, [120, 119], true),
        (125, [120, 120], false),
    ] {
        let hero = Character {
            ref_id: EUROPEAN,
            level,
            masteries: vec![(513, first), (514, second), (515, 0)],
            ..hero()
        };
        let (mut world, s, uid) = entered(hero, "", &[]);
        let answer = raise(&mut world, s, 515, 1);
        assert_eq!(answer == mastery_refused(0x3805), !rises);
        let masteries = &world.player(uid).unwrap().character.masteries;
        assert_eq!(masteries[2], (515, u8::from(rises)));
    }
}

/// A skilldata row of 119 columns: service 1, id, group, level, the mastery
/// it asks and its level, the SP it costs, and `more` at their columns.
fn skill(
    id: &str,
    group: &str,
    level: &str,
    mastery: (&str, &str),
    sp: &str,
    more: &[(usize, &str)],
) -> String {
    let (mastery, needs) = mastery;
    let own = [(0, "1"), (1, id), (2, group), (7, level), (46, sp)];
    let asked = [(34, mastery), (36, needs)];
    row(119, &[&own[..], &asked[..], more].concat())
}

/// What a client is told of a skill, and the maximum HP of the values (0x303D) that come last
/// once its character learned it.
type Told = (Vec<(u16, Vec<u8>)>, Option<u32>);

fn learn(world: &mut World, session: SessionId, id: u32) -> Told {
    let request = SkillLearnRequest { ref_skill_id: id };
    send(world, session, request);
    let mut told = frames(world, session);
    let values = told.pop_if(|(opcode, _)| *opcode == 0x303D);
    let values = values.map(|(_, body)| CharacterStatsUpdate::try_from(Bytes::from(body)));
    (told, values.map(|values| values.unwrap().max_hp))
}

fn learned(sp: u32, id: u32, max_hp: u32) -> Told {
    let sp = CharacterPointsUpdate::Sp {
        amount: sp,
        display: 0,
    };
    let ack = SkillLearnResponse::Success { ref_skill_id: id };
    (vec![wire(sp), wire(ack)], Some(max_hp))
}

/// Skilldata column 47: 0 is for the Chinese, 1 for the Europeans and 3 for both.
#[test]
fn a_skill_is_for_its_own_country() {
    let rows = ["0", "1", "3"].map(|race| {
        let (id, group) = (format!("90{race}"), format!("18{race}"));
        skill(&id, &group, "1", ("257", "1"), "1", &[(47, race)])
    });
    for (ref_id, own) in [(MODEL, 900), (EUROPEAN, 901)] {
        let hero = Character {
            ref_id,
            skill_points: 10,
            masteries: vec![(257, 7)],
            ..hero()
        };
        let (mut world, s, uid) = entered(hero, "", &rows);
        for id in [900, 901, 903] {
            learn(&mut world, s, id);
        }
        let skills = &world.player(uid).unwrap().character.skills;
        assert_eq!(skills[..], [own, 903]);
    }
}

/// The original's rules for a skill [V original server], for a hero at level
/// 10 with Bicheon (257) at 7, STR and INT 20 and 10 SP. SMASH_A_01 (3, group
/// 174, `skilldata_5000.txt:3`) costs 2; asked again it is 0x340C, and the
/// client stays (decision 0025 E5); SMASH_A_02 (291, `skilldata_5000.txt:289`)
/// then replaces it for 5. Every other row fails one check, in the original's
/// order, and an id without a row is 0x3409. The passive SPEAR_PASSIVE_A_01 (69)
/// raises the maximum HP from 239 by 102.
#[test]
fn a_skill_is_learned_by_the_originals_rules() {
    let hero = Character {
        skill_points: 10,
        masteries: vec![(257, 7)],
        ..hero()
    };
    let rows = [
        skill("3", "174", "1", ("257", "5"), "2", &[]),
        skill("291", "174", "2", ("257", "7"), "5", &[]),
        skill("900", "175", "1", ("258", "1"), "1", &[]),
        skill("901", "176", "1", ("257", "8"), "1", &[]),
        skill("902", "177", "1", ("257", "1"), "1", &[(38, "21")]),
        skill("903", "178", "1", ("257", "1"), "1", &[(39, "150")]),
        skill("904", "179", "1", ("257", "1"), "1", &[(47, "1")]),
        skill("905", "180", "2", ("257", "1"), "1", &[]),
        skill(
            "906",
            "181",
            "1",
            ("257", "1"),
            "1",
            &[(40, "182"), (43, "1")],
        ),
        skill("907", "183", "1", ("257", "1"), "50", &[]),
        skill(
            "69",
            "215",
            "1",
            ("257", "1"),
            "1",
            &[(69, "6844521"), (70, "102")],
        ),
    ];
    let (mut world, s, uid) = entered(hero, "", &rows);
    assert_eq!(learn(&mut world, s, 3), learned(8, 3, 239));
    let refused = |code| (vec![wire(SkillLearnResponse::Failure(code))], None);
    assert_eq!(learn(&mut world, s, 3), refused(0x340C));
    assert_eq!(learn(&mut world, s, 291), learned(3, 291, 239));
    let codes = [
        0x3401, 0x3402, 0x3403, 0x3404, 0x3405, 0x3406, 0x3407, 0x340A,
    ];
    for (id, code) in (900..).zip(codes) {
        assert_eq!(learn(&mut world, s, id), refused(code), "skill {id}");
    }
    assert_eq!(learn(&mut world, s, 999), refused(0x3409));
    assert_eq!(learn(&mut world, s, 69), learned(2, 69, 341));
    assert!(world.take_events().is_empty());
    let c = &world.player(uid).unwrap().character;
    assert_eq!((&c.skills[..], c.skill_points), (&[291, 69][..], 2));
}
