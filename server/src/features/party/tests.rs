//! Parties in-process: 0x7060 asks the target through the 0x3080 popup, and
//! its answer, a refusal or 30 s without one settles it for both. A party
//! outlasts a teleport and is dissolved when a session ends.

use bytes::Bytes;
use packets::agent::ingame::{InvitePetition, PETITION_EXCHANGE};
use packets::agent::party::PartyCreationRequest;

use crate::features::combat::api::kill;
use crate::features::npc::api::start_teleport;
use crate::features::testing::{self, character, send, shard, steps, teleport, REGION};
use crate::question;
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{Event, Reason, SessionId, World};

/// The soldier EM1 where the user's data puts it (`npcpos.txt:7`), in the
/// characters' region.
const NPCPOS: &str = "2031\t25000\t1009.54\t0.0\t1902.64\r\n";

/// The soldier's model 2031, an NPC's (type ids 1/2/2).
fn soldier_model() -> String {
    let mut row = vec![String::from("0"); 60];
    (row[1], row[9], row[10], row[11]) = ("2031".into(), "1".into(), "2".into(), "2".into());
    row.join("\t")
}

/// The seven Chinese masteries. The server keeps all of them for a character
/// it loads from the user's data, the unlearned at level 0.
const CHINESE_MASTERIES: [u32; 7] = [257, 258, 259, 273, 274, 275, 276];

/// Five characters in the game, with JIDs 1 to 5: Hero with three masteries;
/// Kiro 6 units from Hero at height -33, with 120 HP; Rin, who learned only
/// fire (275); Low at level 4, who learned none; Far 601 units from Hero. Rin
/// and Low hold the masteries as the user's data loads them. All see each
/// other and the soldier.
fn five() -> (World, [(SessionId, u32); 5]) {
    let mut refdata = RefData::default();
    refdata.add_characters(&soldier_model());
    refdata.add_npcs(NPCPOS).unwrap();
    let hero = Character {
        masteries: vec![(257, 8), (258, 3), (274, 10)],
        ..character("Hero", 969.0, 1419.0)
    };
    let mut kiro = character("Kiro", 975.0, 1419.0);
    kiro.position.y = -33.0;
    kiro.hp = 120;
    let rin = Character {
        masteries: CHINESE_MASTERIES
            .map(|id| (id, if id == 275 { 10 } else { 0 }))
            .to_vec(),
        ..character("Rin", 980.0, 1419.0)
    };
    let low = Character {
        level: 4,
        masteries: CHINESE_MASTERIES.map(|id| (id, 0)).to_vec(),
        ..character("Low", 985.0, 1419.0)
    };
    let cast = vec![hero, kiro, rin, low, character("Far", 1570.0, 1419.0)];
    let (world, entered) = shard(refdata, |_| {}, cast);
    (world, entered.try_into().expect("five came in"))
}

/// 0x7060 from `session`: found a party with `target`, setup flags 7.
fn ask(world: &mut World, session: SessionId, target: u32) {
    let request = PartyCreationRequest {
        unique_id: target,
        setup: 7,
    };
    send(world, session, request);
}

/// 0x3080 from `session`: the answer `body`.
fn answer(world: &mut World, session: SessionId, body: &[u8]) {
    world.receive(session, 0x3080, Bytes::copy_from_slice(body));
}

/// Hero and Kiro found party 1.
fn found(world: &mut World, (hero, kiro): (SessionId, SessionId), kiro_uid: u32) {
    ask(world, hero, kiro_uid);
    answer(world, kiro, &[1, 1]);
    party(world, hero);
    party(world, kiro);
}

/// The party frames `session` was sent: the question, the answers, the roster
/// and its update. Others, such as the HP that Kiro regains, are dropped.
fn party(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    frames.retain(|(opcode, _)| matches!(opcode, 0x3080 | 0xB060 | 0xB067 | 0x3065 | 0x3864));
    frames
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
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), ..]) = five();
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
    let (mut world, [_, _, (rin, _), (low, low_uid), _]) = five();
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
fn any_answer_byte_but_0_founds_the_party() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
    ask(&mut world, hero, kiro_uid);
    answer(&mut world, kiro, &[1, 2]);
    let founded = (0xB060, vec![1, 1, 0, 0, 0]);
    assert_eq!(party(&mut world, hero).first(), Some(&founded));
}

/// Party numbers count up: Rin and Low found party 2 after Hero and Kiro.
/// That Low is below level 5 does not matter for a target.
#[test]
fn the_next_party_is_number_two() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), (low, low_uid), _]) = five();
    found(&mut world, (hero, kiro), kiro_uid);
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
        let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
        ask(&mut world, hero, kiro_uid);
        party(&mut world, kiro);
        answer(&mut world, kiro, no);
        assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x0C, 0x2C])]);
        assert_eq!(party(&mut world, kiro), [(0xB067, vec![2, 0x0C, 0x2C])]);
        ask(&mut world, hero, kiro_uid);
        assert_eq!(party(&mut world, kiro)[0].0, 0x3080);
    }
}

/// Without an answer both hear 0x2C10 after 30 s.
#[test]
fn no_answer_in_30_s_tells_both_0x2c10() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
    ask(&mut world, hero, kiro_uid);
    party(&mut world, kiro);
    steps(&mut world, 900);
    assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x10, 0x2C])]);
    assert_eq!(party(&mut world, kiro), [(0xB067, vec![2, 0x10, 0x2C])]);
}

/// The asker's checks: below level 5 it is 0x2C0A, dead 0x2C09; asking
/// oneself gets no answer.
#[test]
fn the_asker_must_be_alive_and_level_5() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), _, (low, _), _]) = five();
    ask(&mut world, low, kiro_uid);
    assert_eq!(party(&mut world, low), [(0xB060, vec![2, 0x0A, 0x2C])]);
    ask(&mut world, hero, hero_uid);
    assert_eq!(party(&mut world, hero), []);
    assert_eq!(world.take_events(), [not_handled(hero, 0x7060, 5)]);
    assert!(kill(&mut world, hero_uid));
    ask(&mut world, hero, kiro_uid);
    assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x09, 0x2C])]);
    assert_eq!(party(&mut world, kiro), []);
}

/// The target's checks: a uid the client was not shown is `02 00 00`, the
/// soldier's 3 (no player), Far's 4 (601 units away). A dead target is asked.
#[test]
fn the_target_must_be_a_player_near_the_asker() {
    let (mut world, [(hero, _), (kiro, kiro_uid), _, _, (_, far_uid)]) = five();
    let soldier = world.npcs().next().expect("the soldier is placed").0;
    for (target, code) in [(9999, 0x00), (soldier, 0x03), (far_uid, 0x04)] {
        ask(&mut world, hero, target);
        let refused = [(0xB060, vec![2, code, 0x00])];
        assert_eq!(party(&mut world, hero), refused, "target {target}");
    }
    assert!(kill(&mut world, kiro_uid));
    ask(&mut world, hero, kiro_uid);
    assert_eq!(party(&mut world, kiro)[0].0, 0x3080);
}

/// A target that is asked, or asks itself, is refused 0x2C1F, as the vSRO
/// server refused three invites (0xB062) to a target with an open question;
/// one in a party is refused 0x2C18, as it refused a founding
/// [V capture, peer vSRO].
#[test]
fn a_target_asked_or_in_a_party_is_refused() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, _), ..]) = five();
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
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..]) = five();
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

/// A trade's question (kind 1) between Kiro and Rin. To Hero both are busy,
/// 0x2C06, and neither founds a party meanwhile.
#[test]
fn who_is_asked_about_a_trade_is_busy() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (_, rin_uid), ..]) = five();
    let trade = InvitePetition {
        petition: PETITION_EXCHANGE,
        unique_id: kiro_uid,
        setup: None,
        academy_text: None,
    };
    question::ask(&mut world, rin_uid, trade, |_, _, _| {}).unwrap();
    for target in [kiro_uid, rin_uid] {
        ask(&mut world, hero, target);
        assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x06, 0x2C])]);
    }
    ask(&mut world, kiro, hero_uid);
    assert_eq!(party(&mut world, kiro), []);
    assert_eq!(world.take_events(), [not_handled(kiro, 0x7060, 5)]);
}

/// An asker that logged out or teleported before the answer leaves the target
/// 0x2C0E, whether it says no or yes.
#[test]
fn an_asker_gone_by_the_answer_is_0x2c0e() {
    for reply in [[1, 0], [1, 1]] {
        for logs_out in [true, false] {
            let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
            ask(&mut world, hero, kiro_uid);
            if logs_out {
                world.disconnect(hero);
            } else {
                teleport(&mut world, hero, 969.0, 1419.0);
            }
            party(&mut world, kiro);
            answer(&mut world, kiro, &reply);
            assert_eq!(party(&mut world, kiro), [(0xB067, vec![2, 0x0E, 0x2C])]);
            assert_eq!(party(&mut world, hero), []);
        }
    }
}

/// A target that teleports before it answers is not told how the question
/// ended; the asker hears 0x2C10, and may ask it anew under its new unique id.
#[test]
fn a_target_gone_before_its_answer_is_a_timeout_for_the_asker() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
    ask(&mut world, hero, kiro_uid);
    let kiro_uid = teleport(&mut world, kiro, 975.0, 1419.0);
    party(&mut world, kiro);
    answer(&mut world, kiro, &[1, 1]);
    steps(&mut world, 900);
    assert_eq!(party(&mut world, hero), [(0xB060, vec![2, 0x10, 0x2C])]);
    assert_eq!(party(&mut world, kiro), []);
    ask(&mut world, hero, kiro_uid);
    assert_eq!(party(&mut world, kiro)[0].0, 0x3080);
}

/// When a member's session ends, a party of two is dissolved: the other is
/// told `01 0B 00`, as on the vSRO server [V capture, peer vSRO], and founds
/// the next one.
#[test]
fn a_member_that_logs_out_dissolves_a_party_of_two() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (_, rin_uid), ..]) = five();
    found(&mut world, (hero, kiro), kiro_uid);
    world.disconnect(kiro);
    assert_eq!(party(&mut world, hero), [(0x3864, vec![1, 0x0B, 0x00])]);
    ask(&mut world, hero, rin_uid);
    assert_eq!(party(&mut world, hero), []);
    assert_eq!(world.take_events(), []);
}

/// A teleport leaves the party as it is, though the member has a new unique
/// id. When its session ends before the client has loaded, it leaves.
#[test]
fn a_member_that_teleports_stays_in_the_party() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), ..]) = five();
    found(&mut world, (hero, kiro), kiro_uid);
    let kiro_uid = teleport(&mut world, kiro, 975.0, 1419.0);
    assert_eq!(party(&mut world, hero), []);
    ask(&mut world, rin, kiro_uid);
    assert_eq!(party(&mut world, rin), [(0xB060, vec![2, 0x18, 0x2C])]);

    let there = world.player(kiro_uid).unwrap().character.position;
    assert!(start_teleport(&mut world, kiro_uid, there));
    world.disconnect(kiro);
    assert_eq!(party(&mut world, hero), [(0x3864, vec![1, 0x0B, 0x00])]);
}
