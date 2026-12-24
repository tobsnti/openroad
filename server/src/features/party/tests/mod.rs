//! Parties in-process: five characters, and what their clients send and get.

mod apply;
mod board;
mod changes;
mod chat;
mod founding;
mod members;
mod sharing;

use bytes::Bytes;
use packets::agent::ingame::PartyInviteRequest;
use packets::agent::party::PartyCreationRequest;

use crate::features::npc::api::start_teleport;
use crate::features::testing::{self, character, send, shard, REGION};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{Event, Reason, SessionId, World};

/// The soldier EM1 where the user's data puts it (`npcpos.txt:7`), in the
/// characters' region.
const NPCPOS: &str = "2031\t25000\t1009.54\t0.0\t1902.64\r\n";

/// The soldier's model 2031, an NPC's (type ids 1/2/2).
fn soldier_model() -> String {
    let mut row = vec![String::from("0"); 105];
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
    five_with(RefData::default())
}

/// [`five`] in a world that also holds `refdata`.
fn five_with(mut refdata: RefData) -> (World, [(SessionId, u32); 5]) {
    refdata.add_characters(&soldier_model()).unwrap();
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
    ask_with(world, session, target, 7);
}

fn ask_with(world: &mut World, session: SessionId, target: u32, setup: u8) {
    let request = PartyCreationRequest {
        unique_id: target,
        setup,
    };
    send(world, session, request);
}

/// 0x7062 from `session`: ask `target` into the party.
fn invite(world: &mut World, session: SessionId, target: u32) {
    send(world, session, PartyInviteRequest { unique_id: target });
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

/// Hero, Kiro and Rin are in party 1, with JIDs 1 to 3.
fn three() -> (World, [(SessionId, u32); 5]) {
    let (mut world, cast) = five();
    let [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..] = cast;
    found(&mut world, (hero, kiro), kiro_uid);
    invite(&mut world, hero, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    for session in [hero, kiro, rin] {
        party(&mut world, session);
    }
    (world, cast)
}

/// The character `uid` teleports to where it stands, and its client has not
/// loaded the place yet ([`testing::arrive`]).
fn depart(world: &mut World, uid: u32) {
    let there = world.player(uid).unwrap().character.position;
    assert!(start_teleport(world, uid, there));
}

/// The party frames `session` was sent: the questions, the answers, the roster
/// and who comes and goes. Others are dropped, and so is what changed of a
/// member ([`news`]).
fn party(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    let ours = [
        0x3080, 0x706D, 0xB060, 0xB062, 0xB067, 0xB06D, 0x3065, 0x3864,
    ];
    frames.retain(|frame| ours.contains(&frame.0) && !is_change(frame));
    frames
}

/// What `session` was told of changes of the members.
fn news(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    frames.retain(is_change);
    frames
}

/// 0x3864 type 6.
fn is_change((opcode, body): &(u16, Vec<u8>)) -> bool {
    *opcode == 0x3864 && body[0] == 6
}

/// The handler did not act on the request.
fn not_handled(session: SessionId, opcode: u16, len: usize) -> Event {
    rejected(session, opcode, len, Reason::NotHandled)
}

/// The state of the character forbids the request ([`crate::filter`]).
fn forbidden(session: SessionId, opcode: u16, len: usize) -> Event {
    rejected(session, opcode, len, Reason::Forbidden)
}

fn rejected(session: SessionId, opcode: u16, len: usize, reason: Reason) -> Event {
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

/// The roster (0x3065) of party 1 with setup flags 7, led by the member with
/// the JID `leader`.
fn roster(leader: u32, records: &[&[u8]]) -> (u16, Vec<u8>) {
    let mut r = vec![0xFF, 1, 0, 0, 0];
    r.extend(leader.to_le_bytes());
    r.extend([7, records.len() as u8]);
    records.iter().for_each(|record| r.extend(*record));
    (0x3065, r)
}
