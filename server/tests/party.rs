//! Founding a party in-process (Party slice 1a): 0x7060 asks the target
//! through the 0x3080 question, and its answer, a refusal or 30 s without one
//! settles it for both.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::party::PartyCreationRequest;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Storage, Store};
use server::world::{Event, Phase, Reason, SessionId, World};

const REGION: u16 = 25000;

/// The soldier EM1 where the user's data puts it (`npcpos.txt:7`), in the
/// characters' region.
const NPCPOS: &str = "2031\t25000\t1009.54\t0.0\t1902.64\r\n";

/// A level-`level` character of the model 1907 in [`REGION`]; at level 10 its
/// 20 STR and INT make 239 maximum HP and MP, and it enters with both full.
fn character(name: &str, level: u8, (x, y, z): (f32, f32, f32)) -> Character {
    Character {
        id: 0,
        name: name.to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level,
        max_level: level,
        exp: 0,
        skill_exp: 0,
        gold: 0,
        skill_points: 0,
        strength: 20,
        intellect: 20,
        stat_points: 0,
        hp: 1000,
        mp: 1000,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: REGION,
            x,
            y,
            z,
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

/// The model 1907: a player's (type ids 1/1), with its walk and run speeds.
fn player_model() -> String {
    let mut row = vec![String::from("0"); 48];
    (row[1], row[9], row[10], row[46], row[47]) = (
        "1907".into(),
        "1".into(),
        "1".into(),
        "16".into(),
        "50".into(),
    );
    row.join("\t")
}

/// The soldier's model 2031, an NPC's (type ids 1/2/2).
fn soldier_model() -> String {
    let mut row = vec![String::from("0"); 60];
    (row[1], row[9], row[10], row[11]) = ("2031".into(), "1".into(), "2".into(), "2".into());
    row.join("\t")
}

/// The seven Chinese masteries. The server keeps all of them for a character
/// it loads from the user's data, the unlearned at level 0.
const CHINESE_MASTERIES: [u32; 7] = [257, 258, 259, 273, 274, 275, 276];

/// Five characters in the game, accounts a to e, so JIDs 1 to 5: Hero with
/// three masteries; Kiro 6 units from Hero at height -33, with 120 HP; Rin,
/// who learned only fire (275); Low at level 4, who learned none; Far 601
/// units from Hero. Rin and Low hold the masteries as the user's data loads
/// them. All see each other and the soldier. What their clients were sent on
/// the way in is dropped.
fn shard() -> (World, [(SessionId, u32); 5]) {
    let mut refdata = RefData::default();
    refdata.add_characters(&player_model());
    refdata.add_characters(&soldier_model());
    refdata.add_npcs(NPCPOS);
    let mut hero = character("Hero", 10, (969.0, 0.0, 1419.0));
    hero.masteries = vec![(257, 8), (258, 3), (274, 10)];
    let mut kiro = character("Kiro", 10, (975.0, -33.0, 1419.0));
    kiro.hp = 120;
    let mut rin = character("Rin", 10, (980.0, 0.0, 1419.0));
    rin.masteries = CHINESE_MASTERIES
        .map(|id| (id, if id == 275 { 10 } else { 0 }))
        .to_vec();
    let mut low = character("Low", 4, (985.0, 0.0, 1419.0));
    low.masteries = CHINESE_MASTERIES.map(|id| (id, 0)).to_vec();
    let cast = [
        ("a", hero),
        ("b", kiro),
        ("c", rin),
        ("d", low),
        ("e", character("Far", 10, (1570.0, 0.0, 1419.0))),
    ];
    let mut store = MemoryStore::default();
    for (user, c) in cast.clone() {
        store.add_account(user, user, vec![c]);
    }
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata, 1);
    let entered = cast.map(|(user, c)| enter(&mut world, store.as_ref(), user, &c.name));
    for (session, _) in entered {
        world.take_frames(session);
    }
    world.take_events();
    (world, entered)
}

fn enter(world: &mut World, store: &MemoryStore, user: &str, name: &str) -> (SessionId, u32) {
    let account = login(store, user, user).unwrap();
    let token = world
        .admit(account, user, store.characters(account), Storage::default())
        .unwrap();
    let s = world.connect();
    let login = AgentLoginRequest {
        token,
        username: user.to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: name.to_owned(),
    };
    send(world, s, Packet::CharacterJoinRequest(join));
    world.receive(s, 0x3012, Bytes::new());
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("{name} is in the game");
    };
    (s, uid)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

/// 0x7060 from `session`: found a party with `target`, setup flags 7.
fn ask(world: &mut World, session: SessionId, target: u32) {
    let request = PartyCreationRequest {
        unique_id: target,
        setup: 7,
    };
    send(world, session, Packet::PartyCreationRequest(request));
}

/// 0x3080 from `session`: the answer `body`.
fn answer(world: &mut World, session: SessionId, body: &[u8]) {
    world.receive(session, 0x3080, Bytes::copy_from_slice(body));
}

/// The party frames `session` was sent: the question, the answers, the roster
/// and its update. Others, such as the HP that Kiro regains, are dropped.
fn party(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let frames = world.take_frames(session).into_iter();
    frames
        .filter(|f| matches!(f.opcode, 0x3080 | 0xB060 | 0xB067 | 0x3065 | 0x3864))
        .map(|f| (f.opcode, f.body.to_vec()))
        .collect()
}

fn not_handled(session: SessionId, opcode: u16, len: usize) -> Event {
    let reason = Reason::NotHandled;
    Event::Rejected {
        session,
        opcode,
        len,
        reason,
    }
}

/// A member's record in the captured shape (0x3065, 0x3864 type 2): mask
/// 0xFF, JID, name, model, level 10, HP/MP, region and three u16, the tail
/// `01 00 01 00`, an empty guild name, job 4 and two masteries.
fn record(jid: u32, name: &str, hp_mp: u8, at: [u16; 3], masteries: [u32; 2]) -> Vec<u8> {
    let mut r = vec![0xFF];
    r.extend(jid.to_le_bytes());
    r.extend((name.len() as u16).to_le_bytes());
    r.extend(name.as_bytes());
    r.extend(1907u32.to_le_bytes());
    r.extend([10, hp_mp]);
    r.extend(REGION.to_le_bytes());
    at.iter().for_each(|v| r.extend(v.to_le_bytes()));
    r.extend([0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 4]);
    masteries.iter().for_each(|m| r.extend(m.to_le_bytes()));
    r
}

/// Kiro is asked (0x3080 type 2, Hero's uid, the setup) and Hero hears
/// nothing yet. Kiro's yes founds party 1 with Hero as leader. Hero gets its
/// JID, the roster of itself and Kiro's record; Kiro its JID and the roster
/// of both. Kiro's HP/MP byte is 5 tenths of HP and 10 of MP, its height -33
/// wraps to 65503, and Hero's masteries are its two highest.
#[test]
fn a_yes_founds_the_party_and_tells_both_in_order() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), ..]) = shard();
    ask(&mut world, hero, kiro_uid);
    assert_eq!(party(&mut world, hero), []);
    let [a, b, c, d] = hero_uid.to_le_bytes();
    assert_eq!(party(&mut world, kiro), [(0x3080, vec![2, a, b, c, d, 7])]);

    answer(&mut world, kiro, &[1, 1]);
    let hero_record = record(1, "Hero", 0xAA, [969, 0, 1419], [274, 257]);
    let kiro_record = record(2, "Kiro", 0xA5, [975, 65503, 1419], [0, 0]);
    let roster = |records: &[&[u8]]| {
        let mut r = vec![0xFF, 1, 0, 0, 0, 1, 0, 0, 0, 7, records.len() as u8];
        records.iter().for_each(|record| r.extend(*record));
        r
    };
    let came = [&[2][..], &kiro_record].concat();
    let to_hero = [
        (0xB060, vec![1, 1, 0, 0, 0]),
        (0x3065, roster(&[&hero_record])),
        (0x3864, came),
    ];
    assert_eq!(party(&mut world, hero), to_hero);
    let to_kiro = [
        (0xB067, vec![1, 2, 0, 0, 0]),
        (0x3065, roster(&[&hero_record, &kiro_record])),
    ];
    assert_eq!(party(&mut world, kiro), to_kiro);
}

/// A record names only learned masteries, 0 for one missing; a mastery at
/// level 0 is not learned [F OpenVSRO, 3fd41c714]. Rin, who learned only fire,
/// founds a party with Low, who learned none: Rin's record ends in 275 and 0,
/// Low's in 0 and 0.
#[test]
fn a_record_names_only_learned_masteries() {
    let (mut world, [_, _, (rin, _), (low, low_uid), _]) = shard();
    ask(&mut world, rin, low_uid);
    answer(&mut world, low, &[1, 1]);
    let to_rin = party(&mut world, rin);
    let opcodes: Vec<u16> = to_rin.iter().map(|f| f.0).collect();
    assert_eq!(opcodes, [0xB060, 0x3065, 0x3864]);
    let masteries = |body: &[u8]| body[body.len() - 8..].to_vec();
    let ids = |first: u32, second: u32| [first.to_le_bytes(), second.to_le_bytes()].concat();
    assert_eq!(masteries(&to_rin[1].1), ids(275, 0), "Rin's record");
    assert_eq!(masteries(&to_rin[2].1), ids(0, 0), "Low's record");
}

/// Any answer byte but 0 is a yes, as the original's server reads it
/// [F OpenVSRO, 3fd41c714]; the client itself sends `01 01`.
#[test]
fn any_answer_byte_but_0_is_a_yes() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = shard();
    ask(&mut world, hero, kiro_uid);
    answer(&mut world, kiro, &[1, 2]);
    let founded = (0xB060, vec![1, 1, 0, 0, 0]);
    assert_eq!(party(&mut world, hero).first(), Some(&founded));
}

/// Party numbers count up: Rin and Low found party 2 after Hero and Kiro.
/// That Low is below level 5 does not matter for a target.
#[test]
fn the_next_party_is_number_two() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), (low, low_uid), _]) = shard();
    ask(&mut world, hero, kiro_uid);
    answer(&mut world, kiro, &[1, 1]);
    ask(&mut world, rin, low_uid);
    answer(&mut world, low, &[1, 1]);
    let frames = party(&mut world, rin);
    assert_eq!(frames[1].0, 0x3065);
    assert_eq!(frames[1].1[1..5], 2u32.to_le_bytes());
}

/// A no `{1, 0}` and the client's refusal `{2, 0x2C0C}` both tell the asker
/// (0xB060) and the target (0xB067) 0x2C0C. No party is founded: Hero may
/// ask again.
#[test]
fn a_no_or_a_refusal_tells_both_0x2c0c() {
    for no in [&[1, 0][..], &[2, 0x0C, 0x2C]] {
        let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = shard();
        ask(&mut world, hero, kiro_uid);
        party(&mut world, kiro);
        answer(&mut world, kiro, no);
        assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x0C, 0x2C])]);
        assert_eq!(party(&mut world, kiro), [(0xB067, vec![2, 0x0C, 0x2C])]);
        ask(&mut world, hero, kiro_uid);
        assert_eq!(party(&mut world, kiro)[0].0, 0x3080);
    }
}

/// The question stays open for 899 steps and is over in the 900th, 30 s:
/// both hear 0x2C10, and a yes after that is dropped.
#[test]
fn no_answer_in_30_s_tells_both_0x2c10() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = shard();
    ask(&mut world, hero, kiro_uid);
    party(&mut world, kiro);
    for _ in 0..899 {
        world.step();
    }
    assert_eq!(party(&mut world, hero), []);
    assert_eq!(party(&mut world, kiro), []);
    world.step();
    assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x10, 0x2C])]);
    assert_eq!(party(&mut world, kiro), [(0xB067, vec![2, 0x10, 0x2C])]);
    answer(&mut world, kiro, &[1, 1]);
    assert_eq!(party(&mut world, hero), []);
    assert_eq!(party(&mut world, kiro), []);
}

/// An answer without an open question gets no word.
#[test]
fn an_answer_without_a_question_is_dropped() {
    let (mut world, [(hero, _), (kiro, _), ..]) = shard();
    answer(&mut world, kiro, &[1, 1]);
    assert_eq!(party(&mut world, kiro), []);
    assert_eq!(party(&mut world, hero), []);
    assert_eq!(world.take_events(), [not_handled(kiro, 0x3080, 2)]);
}

/// The asker's checks: below level 5 it is 0x2C0A, dead 0x2C09; asking
/// oneself gets no answer.
#[test]
fn the_asker_must_be_alive_and_level_5() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), _, (low, _), _]) = shard();
    ask(&mut world, low, kiro_uid);
    assert_eq!(party(&mut world, low), [(0xB060, vec![2, 0x0A, 0x2C])]);
    ask(&mut world, hero, hero_uid);
    assert_eq!(party(&mut world, hero), []);
    assert_eq!(world.take_events(), [not_handled(hero, 0x7060, 5)]);
    assert!(server::death::kill(&mut world, hero_uid));
    ask(&mut world, hero, kiro_uid);
    assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x09, 0x2C])]);
    assert_eq!(party(&mut world, kiro), []);
}

/// The target's checks: a uid the client was not shown is `02 00 00`, the
/// soldier's 3 (no player), Far's 4 (601 units away). A dead target is asked.
#[test]
fn the_target_must_be_a_player_near_the_asker() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _, _, (_, far_uid)]) = shard();
    let soldier = world.npcs().next().expect("the soldier is placed").0;
    for (target, code) in [(9999, 0x00), (soldier, 0x03), (far_uid, 0x04)] {
        ask(&mut world, hero, target);
        let refused = [(0xB060, vec![2, code, 0x00])];
        assert_eq!(party(&mut world, hero), refused, "target {target}");
    }
    assert!(server::death::kill(&mut world, kiro_uid));
    ask(&mut world, hero, kiro_uid);
    assert_eq!(party(&mut world, kiro)[0].0, 0x3080);
}

/// A target that is asked, or asks itself, is refused 0x2C1F, as the vSRO
/// server refused three invites (0xB062) to a target with an open question;
/// one in a party is refused 0x2C18, as it refused a founding
/// [V capture, peer vSRO].
#[test]
fn a_target_asked_or_in_a_party_is_refused() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, _), ..]) = shard();
    ask(&mut world, hero, kiro_uid);
    ask(&mut world, rin, kiro_uid);
    assert_eq!(party(&mut world, rin), [(0xB060, vec![2, 0x1F, 0x2C])]);
    ask(&mut world, rin, hero_uid);
    assert_eq!(party(&mut world, rin), [(0xB060, vec![2, 0x1F, 0x2C])]);
    answer(&mut world, kiro, &[1, 1]);
    ask(&mut world, rin, kiro_uid);
    assert_eq!(party(&mut world, rin), [(0xB060, vec![2, 0x18, 0x2C])]);
}

/// Who asks, is asked or is in a party gets no answer to 0x7060, as the
/// original's message filter drops it.
#[test]
fn who_asks_is_asked_or_is_in_a_party_gets_no_answer() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..]) = shard();
    ask(&mut world, hero, kiro_uid);
    ask(&mut world, hero, rin_uid);
    ask(&mut world, kiro, rin_uid);
    assert_eq!(party(&mut world, rin), []);
    answer(&mut world, kiro, &[1, 1]);
    ask(&mut world, hero, rin_uid);
    assert_eq!(party(&mut world, rin), []);
    let dropped = [
        not_handled(hero, 0x7060, 5),
        not_handled(kiro, 0x7060, 5),
        not_handled(hero, 0x7060, 5),
    ];
    assert_eq!(world.take_events(), dropped);
}

/// An asker that left before the answer leaves the target 0x2C0E, whether
/// it says no or yes.
#[test]
fn an_asker_gone_by_the_answer_is_0x2c0e() {
    for reply in [&[1, 0], &[1, 1]] {
        let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = shard();
        ask(&mut world, hero, kiro_uid);
        world.disconnect(hero);
        party(&mut world, kiro);
        answer(&mut world, kiro, reply);
        assert_eq!(party(&mut world, kiro), [(0xB067, vec![2, 0x0E, 0x2C])]);
    }
}
