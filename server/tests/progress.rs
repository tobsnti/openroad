//! A character's progress in-process: free stat points, masteries and skills.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::ingame::{
    CharacterPointsUpdate, CharacterStatsUpdate, IncreaseIntRequest, IncreaseStrRequest,
    IncreaseStrResponse, MasteryLearnRequest, MasteryLearnResponse, SkillLearnRequest,
    SkillLearnResponse,
};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Store};
use server::world::{Event, Phase, Reason, SessionId, World};

/// Level 10 with STR and INT 20 and one free stat point.
fn hero() -> Character {
    Character {
        id: 0,
        name: "Hero".to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level: 10,
        max_level: 10,
        exp: 0,
        skill_exp: 0,
        gold: 0,
        skill_points: 0,
        strength: 20,
        intellect: 20,
        stat_points: 1,
        hp: 1000,
        mp: 1000,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: 25000,
            x: 969.0,
            y: 0.0,
            z: 1419.0,
            heading: 0,
        },
        return_point: 2094,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
    }
}

/// `hero` in the game, in a world that knows its model (1907, a player's,
/// with its speeds), the leveldata rows `levels` and the skilldata rows
/// `skills`; what its client was sent and what was reported so far is
/// dropped.
fn entered(hero: Character, levels: &str, skills: &[String]) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    refdata.add_levels(levels).unwrap();
    refdata.add_skills(&skills.join("\n")).unwrap();
    let mut row = vec![String::from("0"); 105];
    (row[1], row[9], row[10], row[46], row[47]) = (
        "1907".into(),
        "1".into(),
        "1".into(),
        "16".into(),
        "50".into(),
    );
    refdata.add_characters(&row.join("\t")).unwrap();
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero]);
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata, 19);
    let account = login(store.as_ref(), "a", "a").unwrap();
    let token = world
        .admit(
            account,
            "a",
            store.characters(account),
            store.storage(account),
        )
        .unwrap();
    let s = world.connect();
    let login = AgentLoginRequest {
        token,
        username: "a".to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(&mut world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: "Hero".to_owned(),
    };
    send(&mut world, s, Packet::CharacterJoinRequest(join));
    world.receive(s, 0x3012, Bytes::new());
    world.take_frames(s);
    world.take_events();
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("Hero is in the game");
    };
    (world, s, uid)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let frames = world.take_frames(session).into_iter();
    frames.map(|f| (f.opcode, f.body.to_vec())).collect()
}

fn wire(packet: Packet) -> (u16, Vec<u8>) {
    let (opcode, body) = packet.into_serialize();
    (opcode, body.to_vec())
}

/// One free point: +STR is answered with the new values (STR 21, the
/// maximum HP of level 10 with it, 250, and the bare hands' attack of 21 *
/// 30.6 % to 21 * 34.2 %) and then `01`, as the vSRO server answers; the HP
/// stay where they entered (239). With no point left, +INT is answered `02`
/// with the original's 0x7406 and nothing else.
#[test]
fn a_free_point_raises_str_and_then_none_is_left() {
    let (mut world, s, uid) = entered(hero(), "", &[]);
    send(
        &mut world,
        s,
        Packet::IncreaseStrRequest(IncreaseStrRequest),
    );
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
    let raised = [
        wire(Packet::CharacterStatsUpdate(values)),
        wire(Packet::IncreaseStrResponse(IncreaseStrResponse::Success)),
    ];
    assert_eq!(frames(&mut world, s), raised);
    send(
        &mut world,
        s,
        Packet::IncreaseIntRequest(IncreaseIntRequest),
    );
    assert_eq!(frames(&mut world, s), [(0xB051, vec![0x02, 0x06, 0x74])]);
    let c = &world.player(uid).unwrap().character;
    assert_eq!(
        (c.strength, c.intellect, c.stat_points, c.hp),
        (21, 20, 0, 239)
    );
}

fn raise(
    world: &mut World,
    session: SessionId,
    mastery_id: u32,
    amount: u8,
) -> Vec<(u16, Vec<u8>)> {
    let request = MasteryLearnRequest { mastery_id, amount };
    send(world, session, Packet::MasteryLearnRequest(request));
    frames(world, session)
}

fn mastery_refused(code: u16) -> Vec<(u16, Vec<u8>)> {
    vec![wire(Packet::MasteryLearnResponse(
        MasteryLearnResponse::Failure(code),
    ))]
}

/// The original's rules for a mastery level [V original server], at level 10
/// with 5 SP: Bicheon (257) from 5 to 6 costs 4 (`leveldata.txt:6`) and leaves
/// 1, too few for 7 (5, `leveldata.txt:7`); 258 at 10 may not pass the level;
/// 0x0D is none of the character's; a request for two levels is refused
/// unread. A raise also sends the values, after the answer.
#[test]
fn a_mastery_rises_one_level_by_the_originals_rules() {
    let hero = Character {
        skill_points: 5,
        masteries: vec![(257, 5), (258, 10), (259, 0)],
        ..hero()
    };
    let (mut world, s, uid) = entered(hero, "6\t5640\t4\r\n7\t9048\t5\r\n", &[]);
    let sp = CharacterPointsUpdate::Sp {
        amount: 1,
        display: 0,
    };
    let up = MasteryLearnResponse::Success {
        mastery_id: 257,
        new_level: 6,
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
    let raised = [
        wire(Packet::CharacterPointsUpdate(sp)),
        wire(Packet::MasteryLearnResponse(up)),
        wire(Packet::CharacterStatsUpdate(values)),
    ];
    assert_eq!(raise(&mut world, s, 257, 1), raised);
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
        (1, &[(257, 6), (258, 10), (259, 0)][..])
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
    let mut row = vec!["0"; 119];
    (row[0], row[1], row[2], row[7]) = ("1", id, group, level);
    (row[34], row[36], row[46]) = (mastery.0, mastery.1, sp);
    for (at, value) in more {
        row[*at] = value;
    }
    row.join("\t")
}

fn learn(world: &mut World, session: SessionId, id: u32) -> Vec<(u16, Vec<u8>)> {
    let request = SkillLearnRequest { ref_skill_id: id };
    send(world, session, Packet::SkillLearnRequest(request));
    frames(world, session)
}

fn learned(sp: u32, id: u32) -> Vec<(u16, Vec<u8>)> {
    let sp = CharacterPointsUpdate::Sp {
        amount: sp,
        display: 0,
    };
    let ack = SkillLearnResponse::Success { ref_skill_id: id };
    vec![
        wire(Packet::CharacterPointsUpdate(sp)),
        wire(Packet::SkillLearnResponse(ack)),
    ]
}

/// The original's rules for a skill [V original server], for a hero at level
/// 10 with Bicheon (257) at 7, STR and INT 20 and 10 SP. SMASH_A_01 (3, group
/// 174, `skilldata_5000.txt:3`) costs 2; asked again it is 0x340C, and the
/// client stays (decision 0025 E5); SMASH_A_02 (291, `skilldata_5000.txt:289`)
/// then replaces it for 5. Every other row fails one check, in the original's
/// order, and an id without a row is 0x3409.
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
    ];
    let (mut world, s, uid) = entered(hero, "", &rows);
    assert_eq!(learn(&mut world, s, 3), learned(8, 3));
    let refused = |code| {
        vec![wire(Packet::SkillLearnResponse(
            SkillLearnResponse::Failure(code),
        ))]
    };
    assert_eq!(learn(&mut world, s, 3), refused(0x340C));
    assert_eq!(learn(&mut world, s, 291), learned(3, 291));
    let codes = [
        0x3401, 0x3402, 0x3403, 0x3404, 0x3405, 0x3406, 0x3407, 0x340A,
    ];
    for (id, code) in (900..).zip(codes) {
        assert_eq!(learn(&mut world, s, id), refused(code), "skill {id}");
    }
    assert_eq!(learn(&mut world, s, 999), refused(0x3409));
    assert!(world.take_events().is_empty());
    let c = &world.player(uid).unwrap().character;
    assert_eq!((&c.skills[..], c.skill_points), (&[291][..], 3));
}
