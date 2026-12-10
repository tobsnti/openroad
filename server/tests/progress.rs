//! A character's progress in-process: free stat points, masteries and skills.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::ingame::{
    CharacterStatsUpdate, IncreaseIntRequest, IncreaseStrRequest, IncreaseStrResponse,
};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Store};
use server::world::{Phase, SessionId, World};

/// Level 10 with STR and INT 20 and one free stat point.
fn hero() -> Character {
    Character {
        id: 0,
        name: "Hero".to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level: 10,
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
        position: Position {
            region: 25000,
            x: 969.0,
            y: 0.0,
            z: 1419.0,
            heading: 0,
        },
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
    }
}

/// `hero` in the game, in a world that knows its model (1907, a player's,
/// with its speeds); what its client was sent so far is dropped.
fn entered(hero: Character) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    let mut row = vec![String::from("0"); 48];
    (row[1], row[9], row[10], row[46], row[47]) = (
        "1907".into(),
        "1".into(),
        "1".into(),
        "16".into(),
        "50".into(),
    );
    refdata.add_characters(&row.join("\t"));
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

/// One free point: +STR is answered with the new values (STR 21 and the
/// maximum HP of level 10 with it, 250) and then `01`, as the vSRO server
/// answers; the HP stay where they entered (239). With no point left, +INT
/// is answered `02` with the original's 0x7406 and nothing else.
#[test]
fn a_free_point_raises_str_and_then_none_is_left() {
    let (mut world, s, uid) = entered(hero());
    send(
        &mut world,
        s,
        Packet::IncreaseStrRequest(IncreaseStrRequest),
    );
    let values = CharacterStatsUpdate {
        phys_attack_min: 0,
        phys_attack_max: 0,
        mag_attack_min: 0,
        mag_attack_max: 0,
        phys_defense: 0,
        mag_defense: 0,
        hit_rate: 0,
        parry_rate: 0,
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
