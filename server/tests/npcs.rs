//! NPCs and monsters in-process: placed from the reference data, seen in
//! groups by the characters around them.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::character_data::{
    parse_character_info, EntityMovement, EntityState, ItemTypeData, SpawnPosition,
    COS_STATE_NEVER_SUMMONED,
};
use packets::agent::entity_spawn::{
    parse_group_spawn, parse_single_spawn, Interaction, SingleTail, SpawnKind, SpawnedEntity,
};
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::prelude::{
    AgentLoginRequest, CharacterJoinRequest, CloseTalkRequest, InventoryOperationRequest,
    InventoryOperationResponse, InventoryOperationResult, ItemUseEffect, ItemUseRequest,
    ItemUseResponse, MovementRequest, MovementResponse, SelectEntityRequest, StoreBuyRequest,
    TalkRequest,
};
use packets::agent::storage::{parse_storage_items, StorageDataRequest};
use packets::region::{sector, REGION_SIZE};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, Item, MemoryStore, Position, Storage, Store};
use server::tick::STEPS_PER_SECOND;
use server::walk::Point;
use server::world::{Event, Phase, SessionId, World};
use sro_textdata::characterdata::CharacterData;
use sro_textdata::spawn::SpawnTables;

const REGION: u16 = 25000;

/// Rows as `npcpos.txt` has them: the smith in the start region (4 options),
/// a warehouse one region east (2 options), an NPC without options two
/// regions east, one in a dungeon; and, not placed, a model characterdata
/// does not have. Monsters have tests of their own (`tests/monsters.rs`).
const NPCPOS: &str = "2003\t25000\t332.73001\t0.0\t1406.7\r\n\
                      2013\t25001\t980.79999\t-32.43\t989.13\r\n\
                      2028\t25002\t100.0\t0.0\t100.0\r\n\
                      15004\t-32764\t100.0\t0.0\t200.0\r\n\
                      9252\t25000\t950.0\t0.0\t1400.0\r\n";

/// The models' characterdata rows as far as the server reads them: the type
/// ids, NPC (1/2/2) for the four NPCs, and the fortress column, which names
/// Jangan for the smith only; and Jangan's row of `siegefortress.txt`.
fn model_rows(refdata: &mut RefData) {
    for (ref_id, tid3, fortress) in [
        ("2003", "2", "FORTRESS_JANGAN"),
        ("2013", "2", "xxx"),
        ("2028", "2", "xxx"),
        ("15004", "2", "xxx"),
    ] {
        let mut row = vec![String::from("0"); 60];
        (row[1], row[9], row[10], row[11], row[55]) = (
            ref_id.into(),
            "1".into(),
            "2".into(),
            tid3.into(),
            fortress.into(),
        );
        refdata.add_characters(&row.join("\t"));
    }
    refdata.add_fortresses(
        "1\t1\tFORTRESS_JANGAN\t?\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL",
    ).unwrap();
}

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
        stat_points: 0,
        hp: 1000,
        mp: 1000,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: REGION,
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

fn world() -> (World, Arc<MemoryStore>) {
    world_with(refdata())
}

/// A world whose chance repeats from run to run.
fn world_with(refdata: RefData) -> (World, Arc<MemoryStore>) {
    seeded_with(refdata, 19)
}

fn seeded_with(refdata: RefData, seed: u64) -> (World, Arc<MemoryStore>) {
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero()]);
    let store = Arc::new(store);
    (World::seeded(store.clone(), refdata, seed), store)
}

/// The hero's model, the rows of [`model_rows`] and the NPCs of [`NPCPOS`].
fn refdata() -> RefData {
    let mut refdata = hero_model();
    model_rows(&mut refdata);
    refdata.add_npcs(NPCPOS).unwrap();
    refdata
}

/// The model 1907, a player's (type ids 1/1) with its walk and run speeds.
fn hero_model() -> RefData {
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
    refdata
}

/// Monster rows as `npcpos.txt` has them: a Mangnyang and a Tiger Woman in
/// the start region, a Mangnyang two regions east.
const MONSTERPOS: &str = "1933\t25000\t900.0\t0.0\t1400.0\r\n\
                          1954\t25000\t1000.0\t0.0\t1500.0\r\n\
                          1933\t25002\t100.0\t0.0\t100.0\r\n";

/// The monsters' characterdata rows with the values of the user's data:
/// MOB_CH_MANGNYANG, a normal monster (1/2/1, rarity 0, level 1, speeds 8
/// and 22, 54 HP, 24 EXP, PD 7, PAR 1, ER 27), and MOB_CH_TIGERWOMAN, a
/// unique (rarity 3, level 20, speeds 20 and 90, 598720 HP, 451200 EXP, PD
/// 42, PAR 20, ER 65).
fn monster_rows() -> String {
    let row = |id: &str,
               (rarity, level): (&str, &str),
               (walk, run): (&str, &str),
               (hp, exp): (&str, &str),
               (pd, par, er): (&str, &str, &str)| {
        let mut row = vec![String::from("0"); 80];
        (row[1], row[9], row[10], row[11], row[12]) =
            (id.into(), "1".into(), "2".into(), "1".into(), "1".into());
        (row[15], row[46], row[47], row[59]) = (rarity.into(), walk.into(), run.into(), hp.into());
        (row[57], row[79]) = (level.into(), exp.into());
        (row[71], row[73], row[75]) = (pd.into(), par.into(), er.into());
        row.join("\t")
    };
    let rows = [
        row(
            "1933",
            ("0", "1"),
            ("8", "22"),
            ("54", "24"),
            ("7", "1", "27"),
        ),
        row(
            "1954",
            ("3", "20"),
            ("20", "90"),
            ("598720", "451200"),
            ("42", "20", "65"),
        ),
    ];
    rows.join("\n")
}

/// The hero's model and the monsters of [`MONSTERPOS`].
fn monster_world() -> (World, Arc<MemoryStore>) {
    monsters_at(MONSTERPOS)
}

/// The hero's model and the monsters of the rows `npcpos`.
fn monsters_at(npcpos: &str) -> (World, Arc<MemoryStore>) {
    world_with(monster_data(npcpos))
}

fn monster_data(npcpos: &str) -> RefData {
    let mut refdata = hero_model();
    refdata.add_characters(&monster_rows());
    refdata.add_npcs(npcpos).unwrap();
    refdata
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

/// Hero in the game; what the session was sent before 0x3012 is dropped.
fn enter((world, store): &mut (World, Arc<MemoryStore>)) -> (SessionId, u32) {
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
    send(world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: "Hero".to_owned(),
    };
    send(world, s, Packet::CharacterJoinRequest(join));
    world.take_frames(s);
    world.receive(s, 0x3012, Bytes::new());
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("Hero is in the game");
    };
    (s, uid)
}

fn uid_of(world: &World, ref_id: u32) -> u32 {
    world.npcs().find(|(_, n)| n.ref_id == ref_id).unwrap().0
}

/// The kind of the one group in `frames` (1 spawn, 2 despawn) and the uids it
/// names: a despawn lists them, a spawn's records start with ref and uid and
/// are as long as their options make them.
fn group(frames: &[(u16, Bytes)]) -> (u8, Vec<u32>) {
    let codes: Vec<u16> = frames.iter().map(|f| f.0).collect();
    assert_eq!(codes, [0x3017, 0x3019, 0x3018]);
    let (kind, count) = (
        frames[0].1[0],
        u16::from_le_bytes([frames[0].1[1], frames[0].1[2]]),
    );
    let data = &frames[1].1;
    let u32_at = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let mut uids = Vec::new();
    let mut at = 0;
    while at < data.len() {
        if kind == 2 {
            uids.push(u32_at(at));
            at += 4;
            continue;
        }
        uids.push(u32_at(at + 4));
        // ref, uid, position 16, standing movement 5, state 17, then the
        // interaction: a 0, or 2, the count and the options.
        let interaction = at + 8 + 16 + 5 + 17;
        at = interaction
            + if data[interaction] == 0 {
                1
            } else {
                2 + data[interaction + 1] as usize
            };
    }
    assert_eq!((at, uids.len()), (data.len(), count as usize));
    (kind, uids)
}

/// The frames `session` was sent, but for the entering character's own values
/// (0x303D), which are not about sight.
fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Bytes)> {
    let frames = world.take_frames(session).into_iter();
    frames
        .filter(|f| f.opcode != 0x303D)
        .map(|f| (f.opcode, f.body))
        .collect()
}

/// NPC models are placed as NPCs; the model not in the client's data is
/// counted and skipped.
#[test]
fn npcs_stand_where_the_data_puts_them() {
    let (world, _) = world();
    assert_eq!(world.skipped_npc_rows(), 1);
    let placed: Vec<(u32, u16, f32)> = world
        .npcs()
        .map(|(_, n)| (n.ref_id, n.position.region, n.position.x))
        .collect();
    assert_eq!(
        placed,
        [
            (2003, 25000, 332.73),
            (2013, 25001, 980.8),
            (2028, 25002, 100.0),
            (15004, 0x8004, 100.0)
        ]
    );
}

#[test]
fn a_character_entering_sees_the_npcs_around_it_in_one_group() {
    let mut shard = world();
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let expected = vec![uid_of(world, 2003), uid_of(world, 2013)];
    assert_eq!(group(&frames(world, s)), (1, expected));
}

/// Past what one 0x3019 may carry (here 100 bytes, the bench's knob), a
/// group goes out over several: the smith's record (52 bytes, four options)
/// and the warehouse's (50) do not fit one together. Each part holds whole
/// records, and joined they are the group one 0x3019 carries otherwise.
#[test]
fn a_group_past_a_part_goes_out_in_whole_records() {
    let mut shard = world();
    shard.0.limit_group_parts(100);
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let seen = frames(world, s);
    let codes: Vec<u16> = seen.iter().map(|f| f.0).collect();
    assert_eq!(codes, [0x3017, 0x3019, 0x3019, 0x3018]);
    let refdata = refdata();
    let tables = refdata.spawn_tables();
    for (_, part) in &seen[1..3] {
        let parsed = parse_group_spawn(part, true, 1, &tables);
        assert!(parsed.notes.is_empty(), "{:?}", parsed.notes);
        assert_eq!((parsed.spawns.len(), parsed.end), (1, part.len()));
    }
    let joined = Bytes::from([&seen[1].1[..], &seen[2].1[..]].concat());
    let one = [seen[0].clone(), (0x3019, joined), seen[3].clone()];
    let expected = vec![uid_of(world, 2003), uid_of(world, 2013)];
    assert_eq!(group(&one), (1, expected));
}

/// The group comes from the shared writer: the spawn reader in `packets`
/// reads it back as the NPCs, with their options, to its last byte.
#[test]
fn the_npc_group_reads_back_as_the_npcs() {
    let mut shard = world();
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let (smith, warehouse) = (uid_of(world, 2003), uid_of(world, 2013));
    let seen = frames(world, s);
    let data = &seen[1].1;
    let parsed = parse_group_spawn(data, true, 2, &refdata().spawn_tables());
    assert!(parsed.notes.is_empty(), "{:?}", parsed.notes);
    let read: Vec<_> = parsed
        .spawns
        .iter()
        .map(|e| (e.unique_id, e.kind.clone(), e.talk_options.clone()))
        .collect();
    let expected = vec![
        (smith, SpawnKind::Npc, vec![0x01, 0x02, 0x04, 0x20]),
        (warehouse, SpawnKind::Npc, vec![0x01, 0x03]),
    ];
    assert_eq!((read, parsed.end), (expected, data.len()));
}

/// One region east, the NPC two regions east comes into sight; back home it
/// goes out of it again, each time as a group of one.
#[test]
fn walking_brings_npcs_into_sight_and_takes_them_back() {
    let mut shard = world();
    let (s, hero) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let far = uid_of(world, 2028);
    for (region, x, kind) in [(REGION + 1, 100, 1), (REGION, 969, 2)] {
        let walk = MovementRequest::ToLocation {
            region,
            x,
            y: 0,
            z: 1419,
        };
        send(world, s, Packet::MovementRequest(walk));
        while world.player(hero).unwrap().walk.is_some() {
            world.step();
        }
        let seen = frames(world, s);
        assert_eq!(seen[0].0, 0xB021);
        assert_eq!(group(&seen[1..]), (kind, vec![far]));
    }
}

/// With the user's data (OPENROAD_TEXTDATA_DIR): Hero enters at the bench's
/// start point and is shown the NPCs and monsters around Jangan, and its gate,
/// the one gate building in sight, in one group.
/// Run it with OPENROAD_WIRE_LOG to have the reading contract check the real
/// records.
#[test]
#[ignore = "needs the user's data: OPENROAD_TEXTDATA_DIR=<textdata> cargo test -p server --test npcs -- --ignored"]
fn the_users_npcs_around_the_start_point_come_in_one_group() {
    let textdata = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
    let refdata = RefData::load(std::path::Path::new(&textdata)).expect("the textdata loads");
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero()]);
    let store = Arc::new(store);
    let mut shard = (World::new(store.clone(), refdata), store);
    let (s, _) = enter(&mut shard);
    // The group holds the monsters south of the town too, read as the client
    // reads them with the user's tables.
    let seen = frames(&mut shard.0, s);
    let count = u16::from_le_bytes([seen[0].1[1], seen[0].1[2]]);
    let tables = RefData::load(std::path::Path::new(&textdata)).expect("the textdata loads");
    let parsed = parse_group_spawn(&seen[1].1, true, count, &tables.spawn_tables());
    assert_eq!(
        (parsed.end, parsed.spawns.len()),
        (seen[1].1.len(), count as usize)
    );
    let world = &shard.0;
    let npcs = parsed
        .spawns
        .iter()
        .filter(|e| world.npc(e.unique_id).is_some());
    let monsters = parsed
        .spawns
        .iter()
        .filter(|e| world.monster(e.unique_id).is_some());
    let gates = parsed
        .spawns
        .iter()
        .filter(|e| world.gate(e.unique_id).is_some());
    let (npcs, monsters, gates) = (npcs.count(), monsters.count(), gates.count());
    assert!(npcs > 0 && monsters > 0 && gates == 1);
    assert_eq!(npcs + monsters + gates, count as usize);
    // The smith of Jangan, selected, talked to and left, with the user's
    // characterdata and siegefortress.txt deciding the fortress bytes.
    let smith = uid_of(&shard.0, 2003);
    send(
        &mut shard.0,
        s,
        Packet::SelectEntityRequest(SelectEntityRequest { unique_id: smith }),
    );
    let talk = TalkRequest {
        unique_id: smith,
        talk_flag: 1,
    };
    send(&mut shard.0, s, Packet::TalkRequest(talk));
    send(
        &mut shard.0,
        s,
        Packet::CloseTalkRequest(CloseTalkRequest { unique_id: smith }),
    );
    let codes: Vec<u16> = frames(&mut shard.0, s).iter().map(|f| f.0).collect();
    assert_eq!(codes, [0xB045, 0xB046, 0xB04B]);
}

/// One row is one monster, at the HP of its characterdata row.
#[test]
fn monsters_stand_where_the_data_puts_them() {
    let (world, _) = monster_world();
    let placed: Vec<(u32, u16, f32, u32)> = world
        .monsters()
        .map(|(_, m)| (m.ref_id, m.position.region, m.position.x, m.hp))
        .collect();
    let expected = [
        (1933, 25000, 900.0, 54),
        (1954, 25000, 1000.0, 598720),
        (1933, 25002, 100.0, 54),
    ];
    assert_eq!(
        (placed.as_slice(), world.skipped_npc_rows()),
        (&expected[..], 0)
    );
}

/// The monsters around the entering character come in one group, read as the
/// client reads it, with tables of its own: standing, alive, the speeds and
/// the rarity of their rows, option 5.
#[test]
fn the_monsters_around_come_in_one_group_as_the_client_reads_it() {
    let mut shard = monster_world();
    let (s, _) = enter(&mut shard);
    let near: Vec<(u32, u32)> = (shard.0.monsters())
        .filter(|(_, m)| m.position.region == REGION)
        .map(|(uid, m)| (uid, m.ref_id))
        .collect();
    let seen = frames(&mut shard.0, s);
    let codes: Vec<u16> = seen.iter().map(|f| f.0).collect();
    assert_eq!(codes, [0x3017, 0x3019, 0x3018]);
    let characters = CharacterData::parse_shard(&monster_rows());
    let client = SpawnTables {
        characters: Some(&characters),
        items: None,
        gates: None,
    };
    let parsed = parse_group_spawn(&seen[1].1, true, 2, &client);
    assert_eq!(parsed.end, seen[1].1.len());
    let monster = |(unique_id, ref_id), (x, z), rarity, (walk_speed, run_speed)| SpawnedEntity {
        ref_id,
        unique_id,
        position: SpawnPosition {
            region: REGION,
            x,
            y: 0.0,
            z,
            heading: 0,
        },
        name: None,
        guild: None,
        movement: Some(EntityMovement {
            has_destination: false,
            move_type: 1,
            source: Some(0),
            angle: Some(0),
            ..Default::default()
        }),
        state: Some(EntityState {
            life_state: 1,
            unk: 0,
            motion_state: 0,
            body_state: 0,
            walk_speed,
            run_speed,
            hwan_speed: 100.0,
            buffs: Vec::new(),
        }),
        spawn_rarity: Some(rarity),
        talk_options: vec![5],
        interaction: Some(Interaction {
            flags: 2,
            ..Interaction::default()
        }),
        kind: SpawnKind::Monster { extra: None },
    };
    let expected = vec![
        monster(near[0], (900.0, 1400.0), 0, (8.0, 22.0)),
        monster(near[1], (1000.0, 1500.0), 3, (20.0, 90.0)),
    ];
    assert_eq!(parsed.spawns, expected);
}

/// Selecting a monster the client was shown answers its HP, also for one the
/// bench placed; a monster the client was not shown is not answered, and a
/// model that is no monster's is not placed.
#[test]
fn a_monster_is_selected_with_its_hp() {
    let mut shard = monster_world();
    let at = Position {
        region: REGION,
        x: 969.0,
        y: 0.0,
        z: 369.0,
        heading: 0,
    };
    let placed = shard.0.place_monster(1933, at).unwrap();
    assert_eq!(shard.0.place_monster(1907, at), None);
    let (s, _) = enter(&mut shard);
    frames(&mut shard.0, s);
    let at_x = |x: f32| {
        shard
            .0
            .monsters()
            .find(|(_, m)| m.position.x == x)
            .unwrap()
            .0
    };
    let (mangnyang, far) = (at_x(900.0), at_x(100.0));
    let mut select = |uid: u32| {
        let select = SelectEntityRequest { unique_id: uid };
        send(&mut shard.0, s, Packet::SelectEntityRequest(select));
        frames(&mut shard.0, s)
    };
    let selected = |uid: u32| {
        let body = [
            &[1][..],
            &uid.to_le_bytes(),
            &[1],
            &54u32.to_le_bytes(),
            &[1, 5],
        ]
        .concat();
        vec![(0xB045, Bytes::from(body))]
    };
    assert_eq!(select(mangnyang), selected(mangnyang));
    assert_eq!(select(placed), selected(placed));
    assert_eq!(select(far), []);
}

/// The monster's walk speed: a Mangnyang (8 units per second) sent 88 units
/// east walks 11 s, 330 steps; the client that sees it is told where it
/// goes, as for a character.
#[test]
fn a_monster_walks_at_its_walk_speed_and_is_seen_walking() {
    let mut shard = monster_world();
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let mangnyang = world
        .monsters()
        .find(|(_, m)| m.position.x == 900.0)
        .unwrap()
        .0;
    let (sx, sz) = sector(REGION);
    let to = Point {
        x: f32::from(sx) * REGION_SIZE + 988.0,
        y: 0.0,
        z: f32::from(sz) * REGION_SIZE + 1400.0,
    };
    assert!(world.walk_monster(mangnyang, to));
    let told = MovementResponse {
        unique_id: mangnyang,
        has_destination: true,
        region: REGION,
        x: 988,
        y: 0,
        z: 1400,
        angle: 0,
    };
    let (opcode, body) = Packet::MovementResponse(told).into_serialize();
    assert_eq!(frames(world, s), [(opcode, body)]);
    for _ in 0..329 {
        world.step();
    }
    assert!(world.monster(mangnyang).unwrap().walk.is_some());
    world.step();
    let m = world.monster(mangnyang).unwrap();
    assert_eq!(
        (m.walk, m.position.region, m.position.x),
        (None, REGION, 988.0)
    );
}

/// A monster walking into a region the hero sees comes alone, walking, in a
/// single spawn whose last byte is 4, and is taken back alone (0x3016) when it
/// walks out again. Before it comes, the hero is not told where it goes.
#[test]
fn a_monster_walking_into_sight_comes_alone_and_walking() {
    let mut shard = monster_world();
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let far = world
        .monsters()
        .find(|(_, m)| m.position.x == 100.0)
        .unwrap()
        .0;
    let point = |region: u16, x: f32| {
        let (sx, sz) = sector(region);
        let (x, z) = (
            f32::from(sx) * REGION_SIZE + x,
            f32::from(sz) * REGION_SIZE + 100.0,
        );
        Point { x, y: 0.0, z }
    };
    // What the hero was sent about this monster; the others near it wander.
    let walk = |world: &mut World, to| {
        assert!(world.walk_monster(far, to));
        while world.monster(far).unwrap().walk.is_some() {
            world.step();
        }
        let about = |f: &(u16, Bytes)| f.0 != 0xB021 || f.1[..4] == far.to_le_bytes();
        frames(world, s)
            .into_iter()
            .filter(about)
            .collect::<Vec<_>>()
    };
    let seen = walk(world, point(REGION + 1, 1800.0));
    let codes: Vec<u16> = seen.iter().map(|f| f.0).collect();
    assert_eq!(codes, [0x3015]);
    let characters = CharacterData::parse_shard(&monster_rows());
    let client = SpawnTables {
        characters: Some(&characters),
        items: None,
        gates: None,
    };
    let (entity, tail) = parse_single_spawn(&seen[0].1, &client).unwrap();
    let walking = EntityMovement {
        has_destination: true,
        move_type: 0,
        dest_region: Some(REGION + 1),
        dest_x: Some(1800),
        dest_y: Some(0),
        dest_z: Some(100),
        ..Default::default()
    };
    let read = (entity.unique_id, entity.movement, tail);
    assert_eq!(read, (far, Some(walking), SingleTail::Figure(4)));
    // Walking out, the hero is told where it goes, then sees it taken back.
    let seen = walk(world, point(REGION + 2, 100.0));
    let codes: Vec<u16> = seen.iter().map(|f| f.0).collect();
    assert_eq!(codes, [0xB021, 0x3016]);
    assert_eq!(seen[1].1[..], far.to_le_bytes());
}

/// Monsters near the hero wander: in the first minute each takes a few
/// steps, each at most 111 units long and ending at most 250 units from its
/// row, at least 9.2 s apart; the Tiger Woman, walking 20 units a second,
/// rests most of that time.
#[test]
fn monsters_near_a_character_wander_around_their_rows() {
    let mut shard = monster_world();
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let in_world = |region: u16, x: f32, z: f32| {
        let (sx, sz) = sector(region);
        (
            f32::from(sx) * REGION_SIZE + x,
            f32::from(sz) * REGION_SIZE + z,
        )
    };
    let placed = |world: &World, x: f32, z: f32| {
        let uid = world.monsters().find(|(_, m)| m.position.x == x).unwrap().0;
        (uid, in_world(REGION, x, z))
    };
    let near = [placed(world, 900.0, 1400.0), placed(world, 1000.0, 1500.0)];
    let mut moves: Vec<(u32, u64, (f32, f32))> = Vec::new();
    for step in 0..60 * 30 {
        world.step();
        for (opcode, body) in frames(world, s) {
            let Ok(Packet::MovementResponse(m)) = Packet::deserialize(opcode, body) else {
                continue;
            };
            moves.push((
                m.unique_id,
                step,
                in_world(m.region, m.x as f32, m.z as f32),
            ));
        }
    }
    let dist = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    for (uid, home) in near {
        let mine: Vec<(u64, (f32, f32))> = (moves.iter())
            .filter(|m| m.0 == uid)
            .map(|m| (m.1, m.2))
            .collect();
        assert!(mine.len() >= 2, "{uid}: {mine:?}");
        let mut from = (0, home);
        for (step, to) in mine {
            // The destinations are whole units on the wire.
            assert!(dist(to, home) <= 250.0 + 1.0, "{to:?}");
            assert!(dist(from.1, to) <= 111.0 + 1.0, "{from:?} {to:?}");
            assert!(from.0 == 0 || step - from.0 >= 276, "{from:?} {step}");
            from = (step, to);
        }
    }
}

/// Monsters think a region beyond what the hero sees. One whose row lies at
/// the edge of sight and that walked out comes back within ten minutes,
/// alone; one three regions away does not move.
#[test]
fn a_monster_that_walked_out_of_sight_walks_back_in() {
    const EDGE: &str = "1933\t25001\t1880.0\t0.0\t100.0\r\n\
                        1933\t25003\t100.0\t0.0\t100.0\r\n";
    let mut shard = monsters_at(EDGE);
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let placed = |world: &World, region| {
        let mut monsters = world.monsters();
        monsters
            .find(|(_, m)| m.position.region == region)
            .unwrap()
            .0
    };
    let (edge, beyond) = (placed(world, REGION + 1), placed(world, REGION + 3));
    let (sx, sz) = sector(REGION + 2);
    let out = Point {
        x: f32::from(sx) * REGION_SIZE + 60.0,
        y: 0.0,
        z: f32::from(sz) * REGION_SIZE + 100.0,
    };
    assert!(world.walk_monster(edge, out));
    while world.monster(edge).unwrap().walk.is_some() {
        world.step();
    }
    frames(world, s);
    // A single spawn whose record, after its ref, names the monster.
    let back = (0..10 * 60 * 30).any(|_| {
        world.step();
        let seen: Vec<_> = (frames(world, s).into_iter())
            .filter(|f| f.0 != 0xB021)
            .collect();
        let codes: Vec<u16> = seen.iter().map(|f| f.0).collect();
        codes == [0x3015] && seen[0].1[4..8] == edge.to_le_bytes()
    });
    assert!(back);
    let unmoved = world.monster(beyond).unwrap();
    assert_eq!((unmoved.walk, unmoved.position.x), (None, 100.0));
}

/// The world's chance repeats from its seed: in a minute, two worlds of the
/// same seed send the hero the same monster moves, and a world of another
/// seed other ones.
#[test]
fn a_seeded_world_repeats_its_monsters_moves() {
    let moves = |seed: u64| {
        let mut shard = seeded_with(monster_data(MONSTERPOS), seed);
        let (s, _) = enter(&mut shard);
        let world = &mut shard.0;
        frames(world, s);
        let mut moves = Vec::new();
        for _ in 0..60 * 30 {
            world.step();
            moves.extend(frames(world, s).into_iter().filter(|f| f.0 == 0xB021));
        }
        moves
    };
    let once = moves(19);
    assert!(!once.is_empty());
    assert_eq!(moves(19), once);
    assert_ne!(moves(20), once);
}

/// A table row: `values` at their columns, 0 elsewhere.
fn row(width: usize, values: &[(usize, &str)]) -> String {
    let mut row = vec!["0"; width];
    for (at, value) in values {
        row[*at] = value;
    }
    row.join("\t")
}

/// The hero with the bag the bench fixture fills, less the horse scrolls: two
/// HP potions in slot 13, five return scrolls in 14 and a quest item in 15
/// (TypeIDs as the user's itemdata has them: 3/3/1/1, 3/3/3/1, 3/3/9/0).
fn carrying() -> (World, Arc<MemoryStore>) {
    let mut refdata = hero_model();
    for (id, tid) in [
        ("4", ["3", "3", "1", "1"]),
        ("10382", ["3", "3", "3", "1"]),
        ("5914", ["3", "3", "9", "0"]),
    ] {
        let mut values = vec![(1, id)];
        values.extend(tid.iter().enumerate().map(|(i, t)| (9 + i, *t)));
        refdata.add_items(&row(160, &values));
    }
    let stack = |slot, ref_id, count| Item {
        slot,
        ref_id,
        count,
    };
    let hero = Character {
        bag: vec![stack(13, 4, 2), stack(14, 10382, 5), stack(15, 5914, 1)],
        ..hero()
    };
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero]);
    let store = Arc::new(store);
    (World::seeded(store.clone(), refdata, 19), store)
}

/// The uses the bench's Z5 makes, answered as the vSRO server answers them: a
/// potion with its slot, what is left and the request's type word, then its
/// effect on the hero (0x305C); a worn slot and one past the bag with 0x1806,
/// an empty slot with 0x1809, a return scroll and a quest item with 0x183E
/// (decision 0023 E4). The last potion, a second after the first, empties its
/// slot, which the user is told behind the effect (`01 0f <slot> 02`).
#[test]
fn a_potion_is_used_and_other_uses_are_refused() {
    let mut shard = carrying();
    let (s, uid) = enter(&mut shard);
    let world = &mut shard.0;
    let uses = [
        (13, 0x08EC),
        (0, 0x0000),
        (14, 0x09EC),
        (20, 0x08EC),
        (0xFF, 0x08EC),
        (15, 0x0000),
        (13, 0x08EC),
        (13, 0x08EC),
    ];
    for (n, (slot, type_id)) in uses.into_iter().enumerate() {
        // The next potion of a kind waits a second (`tests/recovery.rs`).
        if n == 6 {
            for _ in 0..STEPS_PER_SECOND {
                world.step();
            }
        }
        let request = ItemUseRequest::Simple { slot, type_id };
        send(world, s, Packet::ItemUseRequest(request));
    }
    let used = |remaining| {
        Packet::ItemUseResponse(ItemUseResponse::Success {
            slot: 13,
            remaining,
            type_id: 0x08EC,
        })
    };
    let effect = || {
        Packet::ItemUseEffect(ItemUseEffect {
            unique_id: uid,
            ref_id: 4,
        })
    };
    let refused = |code| Packet::ItemUseResponse(ItemUseResponse::Error { code });
    let expected = vec![
        used(1),
        effect(),
        refused(0x1806),
        refused(0x183E),
        refused(0x1809),
        refused(0x1806),
        refused(0x183E),
        used(0),
        effect(),
        Packet::InventoryOperationResponse(InventoryOperationResponse {
            result: 1,
            operation: Some(InventoryOperationResult::Removed { slot: 13, kind: 2 }),
            error: None,
        }),
        refused(0x1809),
    ];
    let expected: Vec<(u16, Bytes)> = expected.into_iter().map(Packet::into_serialize).collect();
    assert_eq!(frames(world, s), expected);
}

/// The quest item and the sword of the bench fixture's storage and a pet's
/// scroll, as the user's itemdata types them (3/3/9/0, 3/1/6/2, 3/2/1/1).
fn storage_items(refdata: &mut RefData) {
    for (id, tid) in [
        ("5914", ["3", "3", "9", "0"]),
        ("71", ["3", "1", "6", "2"]),
        ("7488", ["3", "2", "1", "1"]),
    ] {
        let mut values = vec![(1, id)];
        values.extend(tid.iter().enumerate().map(|(i, t)| (9 + i, *t)));
        refdata.add_items(&row(160, &values));
    }
}

/// At the warehouse, the account's storage comes as the vSRO server sends it:
/// its gold (0x3047), its 150 slots with their items (0x3049), the end
/// (0x3048). An item without an itemdata row (46560) is not sent, but reported.
/// Asked again in the session, the storage is refused with `02 0E1C`, and not
/// answered at all when the request's byte is 1 (A6).
#[test]
fn the_storage_is_opened_once_at_the_warehouse() {
    let mut refdata = refdata();
    storage_items(&mut refdata);
    let mut store = MemoryStore::default();
    let account = store.add_account("a", "a", vec![hero()]);
    let one = |slot, ref_id| Item {
        slot,
        ref_id,
        count: 1,
    };
    let stored = Storage {
        gold: 1234,
        items: vec![one(0, 5914), one(1, 71), one(2, 46560), one(3, 7488)],
    };
    store.set_storage(account, stored);
    let store = Arc::new(store);
    let mut shard = (World::seeded(store.clone(), refdata, 19), store);
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    world.take_events();
    let warehouse = uid_of(world, 2013);
    let open = |unknown| {
        Packet::StorageDataRequest(StorageDataRequest {
            npc_unique_id: warehouse,
            unknown,
        })
    };
    send(world, s, open(0));
    let out = frames(world, s);
    let opcodes: Vec<u16> = out.iter().map(|(opcode, _)| *opcode).collect();
    assert_eq!(opcodes, vec![0x3047, 0x3049, 0x3048]);
    assert_eq!(out[0].1, Bytes::copy_from_slice(&1234u64.to_le_bytes()));
    let mut types = RefData::default();
    storage_items(&mut types);
    let section = parse_storage_items(&out[1].1, types.items()).expect("a storage section");
    assert!(section.stopped_at.is_none());
    let held: Vec<(u8, u32)> = section.items.iter().map(|i| (i.slot, i.ref_id)).collect();
    assert_eq!(
        (section.size, held),
        (150, vec![(0, 5914), (1, 71), (3, 7488)])
    );
    let unknown = Event::UnknownItem {
        session: s,
        ref_id: 46560,
    };
    assert_eq!(world.take_events(), [unknown]);
    let stack = &section.items[0].data;
    assert!(matches!(
        stack,
        ItemTypeData::Expendable { stack_count: 1, .. }
    ));
    assert!(matches!(section.items[1].data, ItemTypeData::Equipment(_)));

    send(world, s, open(0));
    send(world, s, open(1));
    let refused = (0xB03C, Bytes::from_static(&[0x02, 0x0E, 0x1C]));
    assert_eq!(frames(world, s), vec![refused]);
}

/// The user's potion seller near the start (NPC_CH_POTION, 1/2/2), its store
/// as the seven ref-shop tables hold it, reduced to the MP potion at tab 0,
/// slot 5 for 60 gold (refshopgoods.txt:329, refpricepolicyofitem.txt:1062 of
/// the user's data), and the MP potion's itemdata row (3/3/1/2, MaxStack 1000).
/// In slot 0 it sells, as the stable does in the user's data, a pet's scroll
/// (3/2/1/1, MaxStack 1) for 2,000,000 gold (refshopgoods.txt:372,
/// refpricepolicyofitem.txt:930).
fn potion_seller() -> RefData {
    let mut refdata = hero_model();
    let mut npc_row = vec![String::from("0"); 60];
    (npc_row[1], npc_row[2], npc_row[9], npc_row[10], npc_row[11]) = (
        "2005".into(),
        "NPC_CH_POTION".into(),
        "1".into(),
        "2".into(),
        "2".into(),
    );
    refdata.add_characters(&npc_row.join("\t"));
    refdata
        .add_npcs("2005\t25000\t990.0\t0.0\t1419.0\r\n")
        .unwrap();
    let potion = [(1, "11"), (2, "ITEM_ETC_MP_POTION_01"), (9, "3"), (10, "3")];
    refdata.add_items(&row(
        160,
        &[&potion[..], &[(11, "1"), (12, "2"), (57, "1000")]].concat(),
    ));
    let scroll = [(1, "7488"), (2, "ITEM_COS_P_FLUTE"), (9, "3"), (10, "2")];
    refdata.add_items(&row(
        160,
        &[&scroll[..], &[(11, "1"), (12, "1"), (57, "1")]].concat(),
    ));
    refdata.add_shops([
        "1\t15\t981\tGROUP_STORE_CH_POTION\tNPC_CH_POTION",
        "1\t15\tGROUP_STORE_CH_POTION\tSTORE_CH_POTION",
        "1\t15\tSTORE_CH_POTION\tSTORE_CH_POTION_GROUP1",
        "1\t15\t1\tSTORE_CH_POTION_TAB1\tSTORE_CH_POTION_GROUP1\tSN_STORE_CH_POTION_TAB1",
        "1\t15\tSTORE_CH_POTION_TAB1\tPACKAGE_ITEM_ETC_MP_POTION_01\t5\r\n\
         1\t15\tSTORE_CH_POTION_TAB1\tPACKAGE_ITEM_COS_P_FLUTE\t0",
        "1\t15\tPACKAGE_ITEM_ETC_MP_POTION_01\tITEM_ETC_MP_POTION_01\t0\t0\t0\r\n\
         1\t15\tPACKAGE_ITEM_COS_P_FLUTE\tITEM_COS_P_FLUTE\t0\t0\t0",
        "1\t15\tPACKAGE_ITEM_ETC_MP_POTION_01\t1\t0\t60\r\n\
         1\t15\tPACKAGE_ITEM_COS_P_FLUTE\t1\t0\t2000000",
    ]);
    refdata
}

/// With 100 gold and one MP potion in slot 13, a buy before the store is open
/// (a talk with option 01) is not answered. Two potions cost 120, more than
/// the 100, and are refused with 0x180F. Then one MP potion of tab 0, slot 5
/// is bought as the vSRO server sells: the new gold (0x304E, 40) before the
/// buy (0xB034), the potion in its own stack in slot 14, the first free one
/// (decision 0023 E2). A second costs more than the 40 left and is refused,
/// as K08 and K19 expect.
#[test]
fn a_potion_is_bought_and_a_second_without_the_gold_is_refused() {
    let mut store = MemoryStore::default();
    let one_potion = Item {
        slot: 13,
        ref_id: 11,
        count: 1,
    };
    let buyer = Character {
        gold: 100,
        bag: vec![one_potion],
        ..hero()
    };
    store.add_account("a", "a", vec![buyer]);
    let store = Arc::new(store);
    let mut shard = (World::seeded(store.clone(), potion_seller(), 19), store);
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let seller = uid_of(world, 2005);
    let buy = |quantity| {
        Packet::InventoryOperationRequest(InventoryOperationRequest::Buy(StoreBuyRequest {
            tab: 0,
            slot: 5,
            quantity,
            npc_unique_id: seller,
        }))
    };
    send(world, s, buy(1));
    assert!(frames(world, s).is_empty(), "no store is open yet");
    let open = TalkRequest {
        unique_id: seller,
        talk_flag: 0x01,
    };
    send(world, s, Packet::TalkRequest(open));
    frames(world, s);
    let refused = (0xB034, Bytes::from_static(&[0x02, 0x0F, 0x18]));
    send(world, s, buy(2));
    assert_eq!(frames(world, s), vec![refused.clone()]);
    send(world, s, buy(1));
    let gold = CharacterPointsUpdate::Gold {
        amount: 40,
        display: 0,
    };
    let bought = Bytes::from_static(&[0x01, 0x08, 0x00, 0x05, 0x01, 0x0E, 0x01, 0x00, 0, 0, 0, 0]);
    let expected = vec![
        Packet::CharacterPointsUpdate(gold).into_serialize(),
        (0xB034, bought),
    ];
    assert_eq!(frames(world, s), expected);

    send(world, s, buy(1));
    assert_eq!(frames(world, s), vec![refused]);
}

/// An open store holds the character, as at the vSRO server (`npc::occupation`):
/// a walk goes unanswered and a second talk is refused with 0x1C0B. Closing the
/// store ends that, and so does death, which closes it: the dead buy nothing.
#[test]
fn an_open_store_holds_the_character() {
    let mut store = MemoryStore::default();
    let buyer = Character {
        gold: 1000,
        ..hero()
    };
    store.add_account("a", "a", vec![buyer]);
    let store = Arc::new(store);
    let mut shard = (World::seeded(store.clone(), potion_seller(), 19), store);
    let (s, uid) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let seller = uid_of(world, 2005);
    let ask = |world: &mut World, packet| {
        send(world, s, packet);
        frames(world, s)
    };
    let turn = || Packet::MovementRequest(MovementRequest::ToAngle { angle: 90 });
    let open = || {
        Packet::TalkRequest(TalkRequest {
            unique_id: seller,
            talk_flag: 0x01,
        })
    };
    let frame = |opcode, body: &'static [u8]| vec![(opcode, Bytes::from_static(body))];
    let (opened, closed) = (frame(0xB046, &[1, 1]), frame(0xB04B, &[1]));

    assert_eq!(ask(world, open()), opened);
    assert_eq!(ask(world, turn()), []);
    assert_eq!(ask(world, open()), frame(0xB046, &[2, 0x0B, 0x1C]));
    let close = CloseTalkRequest { unique_id: seller };
    assert_eq!(ask(world, Packet::CloseTalkRequest(close)), closed);
    assert_eq!(ask(world, turn())[0].0, 0xB021);

    assert_eq!(ask(world, open()), opened);
    assert!(server::kill(world, uid));
    assert_eq!(frames(world, s)[..1], closed);
    let buy = InventoryOperationRequest::Buy(StoreBuyRequest {
        tab: 0,
        slot: 5,
        quantity: 1,
        npc_unique_id: seller,
    });
    assert_eq!(ask(world, Packet::InventoryOperationRequest(buy)), []);
}

/// A pet's scroll, bought and never summoned, stays in the bag over a teleport
/// and a new login, and its record is the scroll without a pet, as the client
/// reads it. The server could not write that record, which ended the world for
/// everybody at the buyer's next load.
#[test]
fn a_bought_pet_scroll_is_carried_through_a_teleport_and_a_new_login() {
    let mut store = MemoryStore::default();
    let buyer = Character {
        gold: 2_000_000,
        ..hero()
    };
    store.add_account("a", "a", vec![buyer]);
    let store = Arc::new(store);
    let mut shard = (World::seeded(store.clone(), potion_seller(), 19), store);
    let (s, hero) = enter(&mut shard);
    let world = &mut shard.0;
    let seller = uid_of(world, 2005);
    let open = TalkRequest {
        unique_id: seller,
        talk_flag: 0x01,
    };
    send(world, s, Packet::TalkRequest(open));
    let buy = InventoryOperationRequest::Buy(StoreBuyRequest {
        tab: 0,
        slot: 0,
        quantity: 1,
        npc_unique_id: seller,
    });
    send(world, s, Packet::InventoryOperationRequest(buy));
    let bought = Item {
        slot: 13,
        ref_id: 7488,
        count: 1,
    };
    let buyer = &world.player(hero).unwrap().character;
    assert_eq!((buyer.gold, &buyer.bag), (0, &vec![bought]));

    let here = buyer.position;
    assert!(server::start_teleport(world, hero, here));
    frames(world, s);
    world.receive(s, 0x34B6, Bytes::new());
    let loaded = frames(world, s);
    let (_, record) = loaded.iter().find(|f| f.0 == 0x3013).expect("a record");
    let info = parse_character_info(record, None, potion_seller().items());
    assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
    let carried: Vec<(u8, u32, ItemTypeData)> = info
        .inventory
        .expect("the record's inventory")
        .into_iter()
        .map(|item| (item.slot, item.ref_id, item.data))
        .collect();
    let no_pet = ItemTypeData::CosPet {
        state: COS_STATE_NEVER_SUMMONED,
        cos_ref_id: None,
        name: None,
        rent_seconds: None,
        unk: None,
    };
    assert_eq!(carried, vec![(13, 7488, no_pet)]);

    world.disconnect(s);
    for changes in world.take_commits() {
        shard.1.commit(&changes).unwrap();
    }
    let (_, again) = enter(&mut shard);
    let bag = &shard.0.player(again).unwrap().character.bag;
    assert_eq!(bag, &vec![bought]);
}
