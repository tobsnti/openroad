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
use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, BuffAdd, BuffRemove, CharacterPointsUpdate,
    CharacterStatsUpdate, EntityBarsUpdate, HitEffect, ObjectActionRequest, ObjectActionResponse,
    ObjectActionUpdate, ReceiveExperience, SkillEnd, BARS_FLAG_HP, BARS_FLAG_MP,
    BARS_SOURCE_LEVEL_UP, BARS_SOURCE_REGEN,
};
use packets::agent::prelude::{
    AgentLoginRequest, CharacterJoinRequest, CloseTalkRequest, InventoryOperationRequest,
    ItemUseEffect, ItemUseRequest, ItemUseResponse, MovementRequest, MovementResponse,
    SelectEntityRequest, TalkRequest,
};
use packets::agent::storage::{parse_storage_items, StorageDataRequest};
use packets::region::{sector, REGION_SIZE};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, Item, MemoryStore, Position, Storage, Store};
use server::tick::STEPS_PER_SECOND;
use server::world::{Event, Phase, Point, SessionId, World};
use sro_textdata::characterdata::CharacterData;
use sro_textdata::itemdata::ItemData;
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
    );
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
    refdata.add_npcs(NPCPOS);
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
    refdata.add_npcs(npcpos);
    refdata
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

/// Hero in the game; what the session was sent before 0x3012 is dropped.
fn enter(shard: &mut (World, Arc<MemoryStore>)) -> (SessionId, u32) {
    enter_as(shard, "a", "Hero")
}

/// The character `name` of account `user` in the game, as [`enter`].
fn enter_as(
    (world, store): &mut (World, Arc<MemoryStore>),
    user: &str,
    name: &str,
) -> (SessionId, u32) {
    let account = login(store.as_ref(), user, user).unwrap();
    let token = world
        .admit(
            account,
            user,
            store.characters(account),
            store.storage(account),
        )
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
    world.take_frames(s);
    world.receive(s, 0x3012, Bytes::new());
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("{name} is in the game");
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

/// The smith (a Jangan fortress NPC) and the warehouse, selected, talked to
/// and closed: the selection carries the options and, for the smith only,
/// the fortress's two bytes; a talk about an option the NPC does not offer,
/// or about an id the client was not shown, is refused.
#[test]
fn an_npc_is_selected_talked_to_and_closed() {
    let mut shard = world();
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    frames(world, s);
    let (smith, warehouse) = (uid_of(world, 2003), uid_of(world, 2013));
    let ask = |world: &mut World, packet| {
        send(world, s, packet);
        frames(world, s)
    };
    let select = |uid| Packet::SelectEntityRequest(SelectEntityRequest { unique_id: uid });
    let talk = |uid, talk_flag| {
        Packet::TalkRequest(TalkRequest {
            unique_id: uid,
            talk_flag,
        })
    };
    let id = |uid: u32| uid.to_le_bytes().to_vec();
    let selected = |uid, tail: &[u8]| (0xB045, Bytes::from([&[1][..], &id(uid), tail].concat()));
    assert_eq!(
        ask(world, select(smith)),
        [selected(smith, &[0, 4, 1, 2, 4, 0x20, 0, 0, 0])]
    );
    assert_eq!(
        ask(world, select(warehouse)),
        [selected(warehouse, &[0, 2, 1, 3, 0])]
    );
    let opened = (0xB046, Bytes::from_static(&[0x01, 0x01]));
    let refused = || (0xB046, Bytes::from_static(&[0x02, 0x00, 0x00]));
    assert_eq!(ask(world, talk(smith, 1)), [opened]);
    assert_eq!(ask(world, talk(smith, 3)), [refused()]);
    assert_eq!(ask(world, talk(uid_of(world, 2028), 1)), [refused()]);
    let close = Packet::CloseTalkRequest(CloseTalkRequest { unique_id: smith });
    assert_eq!(ask(world, close), [(0xB04B, Bytes::from_static(&[0x01]))]);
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

fn armed_at(npcpos: &str) -> (World, Arc<MemoryStore>) {
    armed(monster_data(npcpos), hero())
}

/// A table row: `values` at their columns, 0 elsewhere.
fn row(width: usize, values: &[(usize, &str)]) -> String {
    let mut row = vec!["0"; width];
    for (at, value) in values {
        row[*at] = value;
    }
    row.join("\t")
}

/// `hero` with the bench's sword, in a world of `refdata` and the sword (its
/// attack and CHR) and the basic attacks of the fist and the sword as the
/// user's data holds them (itemdata_5000.txt:1683, skilldata_5000.txt:1 and :2).
fn armed(refdata: RefData, hero: Character) -> (World, Arc<MemoryStore>) {
    armed_all(refdata, vec![("a", hero)])
}

/// [`armed`] for the characters of several accounts, each account's password
/// its name.
fn armed_all(mut refdata: RefData, heroes: Vec<(&str, Character)>) -> (World, Arc<MemoryStore>) {
    let sword = [
        (1, "3632"),
        (9, "3"),
        (10, "1"),
        (11, "6"),
        (12, "2"),
        (94, "6"),
    ];
    let white = [(95, "15"), (96, "16"), (97, "16"), (98, "18")];
    let chr = [(116, "3"), (117, "15")];
    refdata.add_items(&row(160, &[&sword[..], &white[..], &chr[..]].concat()));
    let basic = |id, code, duration, weapons: [&'static str; 2], params: &[&'static str]| {
        let mut values = vec![(1, id), (3, code), (7, "1"), (8, "2"), (13, duration)];
        // Both rows hold their duration as their reuse delay too.
        values.push((14, duration));
        values.extend([(50, weapons[0]), (51, weapons[1]), (57, "255")]);
        values.extend(params.iter().enumerate().map(|(at, p)| (69 + at, *p)));
        row(119, &values)
    };
    let att = |share| ["6386804", "5", share, "0", "0", share];
    refdata.add_skills(&basic(
        "1",
        "SKILL_PUNCH_01",
        "1500",
        ["1", "255"],
        &att("150"),
    ));
    let sword_base = [&att("60")[..], &["28003", "2", "2"]].concat();
    refdata.add_skills(&basic(
        "2",
        "SKILL_CH_SWORD_BASE_01",
        "1200",
        ["2", "3"],
        &sword_base,
    ));
    let mut store = MemoryStore::default();
    for (user, hero) in heroes {
        let armed = Character {
            equipment: vec![(6, 3632)],
            ..hero
        };
        store.add_account(user, user, vec![armed]);
    }
    let store = Arc::new(store);
    (World::seeded(store.clone(), refdata, 19), store)
}

fn attack(target: u32) -> Packet {
    let target = ActionTarget::Entity { unique_id: target };
    Packet::ObjectActionRequest(ObjectActionRequest::Execute(ActionCommand::Attack(target)))
}

/// What the hero's client is sent, decoded, with the step and the opcode:
/// from an attack on the Mangnyang next to it (10 units east), having
/// selected it or not, until the attack ends; and the hero's and the
/// Mangnyang's uids.
fn fight(select: bool) -> (Vec<(u64, u16, Packet)>, u32, u32) {
    let mut shard = armed_at("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    let (s, hero) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    if select {
        send(
            world,
            s,
            Packet::SelectEntityRequest(SelectEntityRequest { unique_id: mob }),
        );
    }
    frames(world, s);
    send(world, s, attack(mob));
    let mut seen = Vec::new();
    for step in 0..60 * 30 {
        for (op, body) in frames(world, s) {
            seen.push((step, op, Packet::deserialize(op, body).unwrap()));
        }
        let end = ObjectActionResponse::Ended { queue_len: 0 };
        if matches!(seen.last(), Some((_, _, Packet::ObjectActionResponse(r))) if *r == end) {
            break;
        }
        world.step();
    }
    (seen, hero, mob)
}

/// The hero selects the Mangnyang next to it and attacks it with the sword.
/// It is answered `01 01`; a swing every 39 steps (1200 ms and the pause)
/// lands two hits of 3 each, or 6 to 7 for a critical one, which the sword's
/// CHR makes happen (the damage rules for level 10 with an attack of 15 to 16
/// and HR 20 on the level 1 Mangnyang), and the client that selected the
/// Mangnyang is told the HP left after each. The hit that
/// kills carries 0x80 and one after it lands on nothing (arm 8); the death
/// follows (0x30BF `00 02`) with the Mangnyang's EXP (0x3056), and the end of
/// that swing ends the attack.
#[test]
fn a_monster_in_reach_is_hit_until_it_dies() {
    let (seen, hero, mob) = fight(true);
    let started = ObjectActionResponse::Started { queue_len: 1 };
    assert!(matches!(&seen[0], (0, _, Packet::ObjectActionResponse(r)) if *r == started));
    let (mut hp, mut swings, mut criticals) = (54u32, Vec::new(), 0);
    let (mut died, mut gained) = (None, 0);
    for (step, opcode, packet) in &seen[1..] {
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
            _ => panic!("unexpected {opcode:#06x}"),
        }
    }
    assert_eq!((hp, gained), (0, 1));
    assert!(criticals > 0);
    let numbered: Vec<u32> = swings.iter().map(|s| s.1).collect();
    assert_eq!(numbered, (1..=swings.len() as u32).collect::<Vec<_>>());
    assert!(
        swings.windows(2).all(|w| w[1].0 - w[0].0 == 39),
        "{swings:?}"
    );
}

/// The hero, who selected MOB_TK_BONEGENERAL next to it, attacks it with the
/// sword. The monster has the values of the user's data
/// (characterdata_5000.txt:1640: level 80, 14614 HP, PD 838, PAR 80, ER 157)
/// but its BR, which is `br`. The world, the session and the monster's uid.
fn blocker(br: &str) -> (World, SessionId, u32) {
    let mut refdata = hero_model();
    let model = [(1, "3809"), (9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let values = [
        (57, "80"),
        (59, "14614"),
        (71, "838"),
        (73, "80"),
        (75, "157"),
        (76, br),
    ];
    refdata.add_characters(&row(80, &[&model[..], &values[..]].concat()));
    refdata.add_npcs("3809\t25000\t979.0\t0.0\t1419.0\r\n");
    let mut shard = armed(refdata, hero());
    let (s, _) = enter(&mut shard);
    let mut world = shard.0;
    let mob = world.monsters().next().unwrap().0;
    let select = SelectEntityRequest { unique_id: mob };
    send(&mut world, s, Packet::SelectEntityRequest(select));
    frames(&mut world, s);
    send(&mut world, s, attack(mob));
    (world, s, mob)
}

/// MOB_TK_BONEGENERAL with its BR of 20 (characterdata_5000.txt:1640) blocks
/// the hero's hits by its BR: one in five, drawn from a counter as a critical
/// is, so 40 of the first 200 give or take one. A blocked hit is arm 2 alone,
/// and the HP the selecting client is told, after each swing that took some
/// off, drops by the other hits only.
#[test]
fn a_monster_blocks_one_hit_in_a_hundred_over_its_br() {
    let (mut world, s, _) = blocker("20");
    let (mut hp, mut hits, mut blocked) = (14614u32, 0, 0);
    let (mut hurt, mut told) = (0, 0);
    while hits < 200 {
        for (op, body) in frames(&mut world, s) {
            match Packet::deserialize(op, body).unwrap() {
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
        world.step();
    }
    assert!((39..=41).contains(&blocked), "{blocked} of {hits}");
    assert_eq!(told, hurt);
}

/// A swing whose hits the monster all blocks leaves its HP as it was, and the
/// selecting client is not told it again (no 0x3057) [V original server].
/// With a BR of 100 every hit is blocked.
#[test]
fn a_swing_blocked_whole_tells_no_hp() {
    let (mut world, s, mob) = blocker("100");
    let mut swings = 0;
    for _ in 0..200 {
        for (op, body) in frames(&mut world, s) {
            match Packet::deserialize(op, body).unwrap() {
                Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                    kind: ActionKind::Attack { damage: Some(_) },
                    ..
                }) => swings += 1,
                Packet::EntityBarsUpdate(bars) if bars.unique_id == mob => panic!("{bars:?}"),
                _ => {}
            }
        }
        world.step();
    }
    assert!(swings >= 5, "{swings}");
}

/// A client that has not selected the monster is not told its HP.
#[test]
fn only_a_selecting_client_is_told_the_hp() {
    let (seen, _, _) = fight(false);
    let opcodes: Vec<u16> = seen.iter().map(|(_, op, _)| *op).collect();
    assert!(
        !opcodes.contains(&0x3057) && opcodes.contains(&0x30BF),
        "{opcodes:x?}"
    );
}

/// The Tiger Woman stands while the hero attacks it (decision 0020, E4). A
/// cancel during a swing ends the attack with two `02 00`, and no swing
/// follows.
#[test]
fn a_cancel_during_a_swing_ends_the_attack() {
    let mut shard = armed_at("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let tiger = world.monsters().next().unwrap().0;
    frames(world, s);
    send(world, s, attack(tiger));
    for _ in 0..30 * 30 {
        world.step();
    }
    let opcodes: Vec<u16> = frames(world, s).iter().map(|f| f.0).collect();
    assert!(
        opcodes.contains(&0xB070) && !opcodes.contains(&0xB021),
        "{opcodes:x?}"
    );
    send(
        world,
        s,
        Packet::ObjectActionRequest(ObjectActionRequest::Cancel),
    );
    let ended = (0xB074, Bytes::from_static(&[2, 0]));
    assert_eq!(frames(world, s), [ended.clone(), ended]);
    for _ in 0..3 * 30 {
        world.step();
    }
    let opcodes: Vec<u16> = frames(world, s).iter().map(|f| f.0).collect();
    assert!(!opcodes.contains(&0xB070), "{opcodes:x?}");
}

/// A Mangnyang 200 units south: the hero is answered `01 01`, told where it
/// walks, a unit inside reach of it (the sword's 6 and 10 for the bodies),
/// and swings when it gets there, at its run speed (50 units a second).
#[test]
fn an_attacker_walks_into_reach_first() {
    let mut shard = armed_at("1933\t25000\t969.0\t0.0\t1219.0\r\n");
    let (s, hero) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    frames(world, s);
    send(world, s, attack(mob));
    assert_eq!(frames(world, s), [(0xB074, Bytes::from_static(&[1, 1]))]);
    world.step();
    let walks = MovementResponse {
        unique_id: hero,
        has_destination: true,
        region: REGION,
        x: 969,
        y: 0,
        z: 1219 + 15,
        angle: 0,
    };
    let (opcode, body) = Packet::MovementResponse(walks).into_serialize();
    assert_eq!(frames(world, s), [(opcode, body)]);
    let walked = (185.0f32 / 50.0 * 30.0).ceil() as usize;
    for _ in 0..walked {
        world.step();
    }
    let opcodes: Vec<u16> = frames(world, s).iter().map(|f| f.0).collect();
    assert_eq!(opcodes, [0xB070]);
}

/// A request for a second Mangnyang during a swing at the first waits behind
/// it (`01 02`); when the swing ends (39 steps), it starts (`02 01`) and the
/// next swing hits the second.
#[test]
fn a_request_during_a_swing_waits_behind_it() {
    let rows = "1933\t25000\t979.0\t0.0\t1419.0\r\n1933\t25000\t969.0\t0.0\t1429.0\r\n";
    let mut shard = armed_at(rows);
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let at = |world: &World, x: f32| world.monsters().find(|(_, m)| m.position.x == x).unwrap().0;
    let (first, second) = (at(world, 979.0), at(world, 969.0));
    frames(world, s);
    send(world, s, attack(first));
    world.step();
    frames(world, s);
    send(world, s, attack(second));
    assert_eq!(frames(world, s), [(0xB074, Bytes::from_static(&[1, 2]))]);
    for _ in 0..38 {
        world.step();
    }
    assert_eq!(frames(world, s), []);
    world.step();
    let sent = frames(world, s);
    assert_eq!(sent[0], (0xB074, Bytes::from_static(&[2, 1])));
    let Ok(Packet::ObjectActionUpdate(ObjectActionUpdate::Success { target, .. })) =
        Packet::deserialize(sent[1].0, sent[1].1.clone())
    else {
        panic!("a swing follows");
    };
    assert_eq!(target, second);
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
    let mut shard = armed_at("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    frames(world, s);
    send(world, s, attack(mob));
    let died = (0..60 * 30).find(|_| {
        world.step();
        frames(world, s).iter().any(|f| f.0 == 0x30BF)
    });
    assert!(died.is_some());
    let b074 = |body: &'static [u8]| (0xB074, Bytes::from_static(body));
    let refused = [(0xB070, Bytes::from_static(&[2, 6, 0x30])), b074(&[2, 0])];
    send(world, s, attack(mob));
    assert_eq!(frames(world, s), [b074(&[1, 2])]);
    for _ in 0..38 {
        world.step();
    }
    assert_eq!(frames(world, s), []);
    world.step();
    let waited = [&[b074(&[2, 1])][..], &refused].concat();
    assert_eq!(frames(world, s), waited);
    send(world, s, attack(mob));
    send(world, s, attack(mob));
    assert_eq!(frames(world, s), [b074(&[1, 1]), b074(&[1, 2])]);
    world.step();
    assert_eq!(frames(world, s), [refused[0].clone(), b074(&[2, 1])]);
    world.step();
    assert_eq!(frames(world, s), refused);
    for _ in 0..150 {
        world.step();
    }
    frames(world, s);
    assert!(world.monster(mob).is_none());
    send(world, s, attack(mob));
    assert_eq!(frames(world, s), [b074(&[1, 1])]);
    world.step();
    assert_eq!(frames(world, s), refused);
}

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

/// The hero, who learned `skills` and has `mp`, holds the sword next to the
/// Tiger Woman (10 units east), in a world with [`SKILLS`]. Its session and
/// uid, and the Tiger Woman's uid.
fn skilled(skills: Vec<u32>, mp: u32) -> (World, SessionId, u32, u32) {
    skilled_from(SKILLS, skills, mp)
}

/// As [`skilled`], with the skill rows `rows`.
fn skilled_from(rows: &str, skills: Vec<u32>, mp: u32) -> (World, SessionId, u32, u32) {
    let mut refdata = monster_data("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    for line in rows.lines() {
        let values: [&str; 13] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let [id, code, chain, casting, duration, reuse, w1, w2, cost, share, least, most, overlap] =
            values;
        let columns = [(1, id), (3, code), (8, "2"), (9, chain)];
        let times = [(12, casting), (13, duration), (14, reuse), (18, overlap)];
        let more = [(50, w1), (51, w2), (53, cost)];
        let att = ["6386804", "5", share, least, most, share];
        let params: Vec<_> = (69..).zip(att).collect();
        let values = [&columns[..], &times[..], &more[..], &params[..]].concat();
        refdata.add_skills(&row(119, &values));
    }
    let hero = Character {
        skills,
        mp,
        ..hero()
    };
    let mut shard = armed(refdata, hero);
    let (s, uid) = enter(&mut shard);
    let mut world = shard.0;
    let tiger = world.monsters().next().unwrap().0;
    frames(&mut world, s);
    (world, s, uid, tiger)
}

fn cast(skill: u32, target: u32) -> Packet {
    let target = ActionTarget::Entity { unique_id: target };
    let command = ActionCommand::CastSkill {
        ref_skill_id: skill,
        target,
    };
    Packet::ObjectActionRequest(ObjectActionRequest::Execute(command))
}

/// What `session` is sent over `steps` steps, decoded, with the step it came
/// in.
fn over(world: &mut World, session: SessionId, steps: u64) -> Vec<(u64, Packet)> {
    let mut seen = Vec::new();
    for step in 0..steps {
        let sent = frames(world, session).into_iter();
        seen.extend(sent.map(|(op, body)| (step, Packet::deserialize(op, body).unwrap())));
        world.step();
    }
    seen
}

/// SMASH (411 ms cast, 1022 ms action, 19 MP) at the Tiger Woman: `01 01`,
/// its 0xB070 without hits, and 13 steps (411 ms) later a 0xB071 of the same
/// instance with its hit, as the hero pays the 19 MP (0x3057 from 4). The
/// cast ends 43 steps (1433 ms) after its 0xB070 with `02 00`, and no swing
/// follows. Asked again within its 3 s reuse (90 steps), it is refused
/// (0xB070 `02 05 30`, 0xB074 `03 00 04 40`); after, it is taken.
#[test]
fn an_attack_skill_lands_its_hit_after_its_casting_time() {
    let (mut world, s, hero, tiger) = skilled(vec![3], 1000);
    let mp = world.player(hero).unwrap().character.mp;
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
    assert_eq!(costs, [(14, hero, Some(mp - 19))]);
    let started = ObjectActionResponse::Started { queue_len: 1 };
    let ended = ObjectActionResponse::Ended { queue_len: 0 };
    assert_eq!(answers, [(0, started.clone()), (44, ended)]);
    frames(&mut world, s);
    send(&mut world, s, cast(3, tiger));
    let cooling = (0xB070, Bytes::from_static(&[2, 5, 0x30]));
    let refused = (0xB074, Bytes::from_static(&[3, 0, 4, 0x40]));
    assert_eq!(frames(&mut world, s), [cooling, refused]);
    for _ in 0..20 {
        world.step();
    }
    frames(&mut world, s);
    send(&mut world, s, cast(3, tiger));
    assert_eq!(
        frames(&mut world, s),
        [(0xB074, Bytes::from_static(&[1, 1]))]
    );
}

/// PIERCE wants a spear, and the hero holds a sword: it is refused for the
/// weapon (0x300D). SMASH, with 10 MP of the 19 it costs, is refused for the
/// MP (0x3004). Either comes with 0xB074 `03 00 04 40`, and nothing is cast.
#[test]
fn a_skill_is_refused_for_the_weapon_and_for_the_mp() {
    let (mut world, s, _, tiger) = skilled(vec![3, 41], 10);
    let refused = |code: u8| {
        let update = Bytes::copy_from_slice(&[2, code, 0x30]);
        [
            (0xB070, update),
            (0xB074, Bytes::from_static(&[3, 0, 4, 0x40])),
        ]
    };
    send(&mut world, s, cast(41, tiger));
    assert_eq!(frames(&mut world, s), refused(0x0D));
    send(&mut world, s, cast(3, tiger));
    assert_eq!(frames(&mut world, s), refused(0x04));
    world.step();
    let opcodes: Vec<u16> = frames(&mut world, s).iter().map(|f| f.0).collect();
    assert!(!opcodes.contains(&0xB070), "{opcodes:x?}");
}

/// PIERCE wants a spear, and the hero holds a sword. Asked for while PIERCE
/// cools down, it is refused for the cooldown (0x3005), which the original
/// checks before the weapon [V original server]. As the hero cannot change
/// weapons yet, CHAIN_A's first step chains into PIERCE here, which casts it
/// without a request's checks.
#[test]
fn a_skill_is_refused_for_its_cooldown_before_the_weapon() {
    let rows = SKILLS.replace("CHAIN_A_1S_01\t7", "CHAIN_A_1S_01\t41");
    let (mut world, s, _, tiger) = skilled_from(&rows, vec![6, 41], 1000);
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
    let cooling = (0xB070, Bytes::from_static(&[2, 5, 0x30]));
    let refused = (0xB074, Bytes::from_static(&[3, 1, 4, 0x40]));
    assert_eq!(frames(&mut world, s), [cooling, refused]);
}

/// SMASH A and D share group 2 (Action_Overlap 0x02000000), CHAIN_A has
/// none. After SMASH A, D is refused for the group's cooldown (0x3005) and
/// CHAIN_A is taken; D with its Action_ReuseDelay set to 0 is taken at once
/// (and costing A's 19 MP, which the hero has) [V original server].
#[test]
fn a_skill_cools_down_with_its_group() {
    let after_smash = |rows: &str| {
        let (mut world, s, _, tiger) = skilled_from(rows, vec![3, 6, 7128], 1000);
        send(&mut world, s, cast(3, tiger));
        over(&mut world, s, 46);
        frames(&mut world, s);
        (world, s, tiger)
    };
    let taken = [(0xB074, Bytes::from_static(&[1, 1]))];
    let (mut world, s, tiger) = after_smash(SKILLS);
    send(&mut world, s, cast(7128, tiger));
    let cooling = (0xB070, Bytes::from_static(&[2, 5, 0x30]));
    let refused = (0xB074, Bytes::from_static(&[3, 0, 4, 0x40]));
    assert_eq!(frames(&mut world, s), [cooling, refused]);
    send(&mut world, s, cast(6, tiger));
    assert_eq!(frames(&mut world, s), taken);
    let free = SKILLS.replace("834\t3000\t2\t3\t550", "834\t0\t2\t3\t19");
    let (mut world, s, tiger) = after_smash(&free);
    send(&mut world, s, cast(7128, tiger));
    assert_eq!(frames(&mut world, s), taken);
}

/// SMASH A, cancelled in its cast, still bars the next attack for its casting
/// time and duration (43 steps from its 0xB070): SMASH B, of another group, is
/// taken (`01 01`) and ends without a word (`02 00`), and a swing at the Tiger
/// Woman waits in reach until then.
#[test]
fn a_cancelled_cast_still_bars_the_next_attack() {
    let (mut world, s, _, tiger) = skilled(vec![3, 4], 1000);
    send(&mut world, s, cast(3, tiger));
    world.step();
    send(
        &mut world,
        s,
        Packet::ObjectActionRequest(ObjectActionRequest::Cancel),
    );
    world.step();
    frames(&mut world, s);
    send(&mut world, s, cast(4, tiger));
    assert_eq!(
        frames(&mut world, s),
        [(0xB074, Bytes::from_static(&[1, 1]))]
    );
    world.step();
    assert_eq!(
        frames(&mut world, s),
        [(0xB074, Bytes::from_static(&[2, 0]))]
    );
    send(&mut world, s, attack(tiger));
    let swings: Vec<u64> = over(&mut world, s, 50)
        .into_iter()
        .filter(|(_, p)| matches!(p, Packet::ObjectActionUpdate(_)))
        .map(|(step, _)| step)
        .collect();
    assert_eq!(swings.first(), Some(&41));
}

/// CHAIN_A at the Tiger Woman: its first step, without casting time, hits in
/// its 0xB070 and costs 32 MP; when it ends (428 ms, 13 steps) the second
/// step is cast, 19 steps (612 ms) later the third, each hitting in its
/// 0xB070 and costing nothing, and 30 steps (993 ms) after the third the
/// attack ends (`02 00`).
#[test]
fn a_chain_casts_its_steps_one_after_another() {
    let (mut world, s, hero, tiger) = skilled(vec![6], 1000);
    let mp = world.player(hero).unwrap().character.mp;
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
    assert_eq!(costs, [(1, Some(mp - 32))]);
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
    let (mut world, s, _, tiger) = skilled(vec![3, 6], 40);
    send(&mut world, s, cast(3, tiger));
    world.step();
    send(&mut world, s, cast(6, tiger));
    let (mut casts, mut costs, mut answers) = (vec![], vec![], vec![]);
    for (step, packet) in over(&mut world, s, 80) {
        match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { skill_id, .. }) => {
                casts.push((step, skill_id))
            }
            Packet::EntityBarsUpdate(bars) if bars.source == 4 => costs.push((step, bars.mp)),
            p @ (Packet::ObjectActionResponse(_)
            | Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { .. })) => {
                answers.push((step, p.into_serialize()))
            }
            _ => {}
        }
    }
    assert_eq!(casts, [(0, 3)]);
    assert_eq!(costs, [(13, Some(21))]);
    let b074 = |body: &'static [u8]| (0xB074, Bytes::from_static(body));
    let short = (0xB070, Bytes::from_static(&[2, 4, 0x30]));
    assert_eq!(
        answers,
        [
            (0, b074(&[1, 1])),
            (0, b074(&[1, 2])),
            (43, b074(&[2, 1])),
            (43, short),
            (43, b074(&[2, 0])),
        ]
    );
}

/// SKILL_CH_FIRE_GIGONGTA_A_01 and _A_07 and SKILL_CH_COLD_GIGONGTA_A_01 in
/// the columns the server reads of the user's rows (skilldata_5000.txt:124,
/// :1348 and :90): id, GroupID, level, MP and the 'att' adds. Each is a cast
/// imbue (Activity 1, column 68 3) of 5 s ('dura' and Action_ReuseDelay) for
/// any weapon, with Action_Overlap 1.
const IMBUES: &str = "124\t271\t1\t52\t16\t26\n\
                      1375\t271\t7\t132\t40\t66\n\
                      90\t237\t1\t52\t13\t19";

/// The hero, who learned [`IMBUES`] and has `mp`, holds the sword next to the
/// Tiger Woman (10 units east), and a second character, who sees the hero,
/// stands 10 units east of her. The hero's and the second's sessions, the
/// hero's uid and the Tiger Woman's.
fn imbuing(mp: u32) -> (World, [SessionId; 2], u32, u32) {
    let mut refdata = monster_data("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    for line in IMBUES.lines() {
        let values: [&str; 6] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let [id, group, level, cost, least, most] = values;
        let columns = [
            (1, id),
            (2, group),
            (7, level),
            (8, "1"),
            (14, "5000"),
            (18, "1"),
        ];
        let more = [(50, "255"), (51, "255"), (53, cost), (68, "3")];
        let params = [
            "1685418593",
            "5000",
            "6386804",
            "8",
            "100",
            least,
            most,
            "100",
        ];
        let params: Vec<_> = (69..).zip(params).collect();
        refdata.add_skills(&row(119, &[&columns[..], &more[..], &params[..]].concat()));
    }
    let caster = Character {
        skills: vec![124, 1375, 90],
        mp,
        ..hero()
    };
    let second = Character {
        name: "Second".to_owned(),
        position: Position {
            x: 989.0,
            ..hero().position
        },
        ..hero()
    };
    let mut shard = armed_all(refdata, vec![("a", caster), ("b", second)]);
    let (a, uid) = enter_as(&mut shard, "a", "Hero");
    let (b, _) = enter_as(&mut shard, "b", "Second");
    let mut world = shard.0;
    let tiger = world.monsters().next().unwrap().0;
    frames(&mut world, a);
    frames(&mut world, b);
    (world, [a, b], uid, tiger)
}

fn imbue(skill: u32) -> Packet {
    let command = ActionCommand::CastSkill {
        ref_skill_id: skill,
        target: ActionTarget::None,
    };
    Packet::ObjectActionRequest(ObjectActionRequest::Execute(command))
}

/// `packets` as the frames they are sent as.
fn encoded(packets: &[Packet]) -> Vec<(u16, Bytes)> {
    packets
        .iter()
        .cloned()
        .map(Packet::into_serialize)
        .collect()
}

/// The instance of the first cast in the frames `sent`.
fn instance_of(sent: &[(u16, Bytes)]) -> u32 {
    let instance = |(op, body): &(u16, Bytes)| match Packet::deserialize(*op, body.clone()) {
        Ok(Packet::ObjectActionUpdate(ObjectActionUpdate::Success { instance, .. })) => {
            Some(instance)
        }
        _ => None,
    };
    sent.iter().find_map(instance).unwrap()
}

/// The buffs `session` is told have ended (0xB072) over `steps` steps, with
/// the step it came in ([`over`]).
fn removals(world: &mut World, session: SessionId, steps: u64) -> Vec<(u64, BuffRemove)> {
    let sent = over(world, session, steps).into_iter();
    let removed = |(step, packet)| match packet {
        Packet::BuffRemove(removed) => Some((step, removed)),
        _ => None,
    };
    sent.filter_map(removed).collect()
}

/// What who knows `hero` is told when it casts the imbue `skill` as the
/// action `instance`: the cast, its end and the buff of the next instance.
fn imbued(hero: u32, skill: u32, instance: u32) -> [Packet; 3] {
    let cast = ObjectActionUpdate::Success {
        unknown: 0x3000,
        skill_id: skill,
        source: hero,
        instance,
        target: 0,
        kind: ActionKind::None,
    };
    let ended = SkillEnd::Success {
        instance,
        target: 0,
        kind: ActionKind::None,
    };
    let buff = BuffAdd {
        unique_id: hero,
        ref_skill_id: skill,
        buff_instance_id: instance + 1,
        skill_fields: Bytes::new(),
    };
    [
        Packet::ObjectActionUpdate(cast),
        Packet::SkillEnd(ended),
        Packet::BuffAdd(buff),
    ]
}

/// FIRE A_01 without an attack is answered `01 00`. The hero and the second
/// character, who sees it, are told of the cast (0xB070 with the word 0x3000,
/// no target, no action), its end (0xB071) and the buff (0xB0BD of the next
/// instance, nothing behind it), as with 37 of 37 casts [V capture, peer
/// vSRO]. The hero alone is told of the 52 MP it pays (0x3057 from 4).
#[test]
fn an_imbue_is_cast_at_once_and_its_mp_told_to_its_caster_alone() {
    let (mut world, [a, b], hero, _) = imbuing(1000);
    let mp = world.player(hero).unwrap().character.mp;
    send(&mut world, a, imbue(124));
    let sent = frames(&mut world, a);
    let told = imbued(hero, 124, instance_of(&sent));
    let started = ObjectActionResponse::Started { queue_len: 0 };
    let paid = EntityBarsUpdate {
        unique_id: hero,
        source: 4,
        flag: BARS_FLAG_MP,
        hp: None,
        mp: Some(mp - 52),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let started = [Packet::ObjectActionResponse(started)];
    let paid = [Packet::EntityBarsUpdate(paid)];
    let all = [&started[..], &told[..], &paid[..]].concat();
    assert_eq!(sent, encoded(&all));
    assert_eq!(frames(&mut world, b), encoded(&told));
}

/// FIRE A_01 while the hero attacks the Tiger Woman is answered `01 01` and
/// cast at once, and the hero swings on: the vSRO server swung 726 ms after
/// such a cast (`.` 0xb070.log:148) [V capture, peer vSRO].
#[test]
fn an_imbue_does_not_wait_behind_an_attack() {
    let (mut world, [a, _], hero, tiger) = imbuing(1000);
    send(&mut world, a, attack(tiger));
    over(&mut world, a, 10);
    send(&mut world, a, imbue(124));
    let (mut answers, mut casts) = (vec![], vec![]);
    for (step, packet) in over(&mut world, a, 80) {
        match packet {
            Packet::ObjectActionResponse(r) => answers.push(r),
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                unknown, source, ..
            }) if source == hero => casts.push((step, unknown)),
            _ => {}
        }
    }
    assert_eq!(answers, [ObjectActionResponse::Started { queue_len: 1 }]);
    assert_eq!(casts[0], (0, 0x3000));
    assert!(casts[1..].iter().any(|c| c.1 == 0x3002), "{casts:?}");
}

/// FIRE A_01 ends in the 151st step after its 0xB0BD, the first in which more
/// than its 5000 ms ('dura') have passed, and by time alone: the hero's
/// attack does not end it [V original server]. Who knows the hero is told
/// (0xB072 of the buff's instance).
#[test]
fn an_imbue_ends_once_its_duration_has_passed() {
    let (mut world, [a, b], _, tiger) = imbuing(1000);
    send(&mut world, a, imbue(124));
    let buff = instance_of(&frames(&mut world, a)) + 1;
    send(&mut world, a, attack(tiger));
    frames(&mut world, b);
    let removed = BuffRemove {
        buff_instance_ids: vec![buff],
    };
    assert_eq!(removals(&mut world, b, 200), [(151, removed.clone())]);
    let removed = Packet::BuffRemove(removed).into_serialize();
    assert!(frames(&mut world, a).contains(&removed));
}

/// FIRE A_01 again within its 5 s reuse (150 steps) is refused (0xB070
/// `02 05 30`, 0xB074 `03 00 04 40`) and taken from then on; with less MP
/// than its 52 it is refused (0xB070 `02 04 30`) [V original server].
#[test]
fn an_imbue_is_refused_for_its_cooldown_and_for_the_mp() {
    let (mut world, [a, _], _, _) = imbuing(1000);
    send(&mut world, a, imbue(124));
    for _ in 0..149 {
        world.step();
    }
    frames(&mut world, a);
    send(&mut world, a, imbue(124));
    let cooling = (0xB070, Bytes::from_static(&[2, 5, 0x30]));
    let refused = (0xB074, Bytes::from_static(&[3, 0, 4, 0x40]));
    assert_eq!(frames(&mut world, a), [cooling, refused.clone()]);
    world.step();
    frames(&mut world, a);
    send(&mut world, a, imbue(124));
    let taken = (0xB074, Bytes::from_static(&[1, 0]));
    assert_eq!(frames(&mut world, a)[0], taken);
    let (mut world, [a, _], _, _) = imbuing(51);
    send(&mut world, a, imbue(124));
    let no_mp = (0xB070, Bytes::from_static(&[2, 4, 0x30]));
    assert_eq!(frames(&mut world, a), [no_mp, refused]);
}

/// While FIRE A_07 runs, FIRE A_01, of its GroupID and a lower level, is
/// refused (0xB070 `02 0C 30`), and so is COLD A_01, of another GroupID, for
/// the overlap bit FIRE holds [V original server]; once FIRE has ended, COLD
/// is taken.
#[test]
fn an_imbue_is_refused_for_a_running_one_of_a_higher_level_or_its_bits() {
    let (mut world, [a, _], _, _) = imbuing(1000);
    send(&mut world, a, imbue(1375));
    frames(&mut world, a);
    let held = (0xB070, Bytes::from_static(&[2, 0x0C, 0x30]));
    let refused = (0xB074, Bytes::from_static(&[3, 0, 4, 0x40]));
    for skill in [124, 90] {
        send(&mut world, a, imbue(skill));
        let sent = frames(&mut world, a);
        assert_eq!(sent, [held.clone(), refused.clone()], "{skill}");
    }
    for _ in 0..151 {
        world.step();
    }
    frames(&mut world, a);
    send(&mut world, a, imbue(90));
    let taken = (0xB074, Bytes::from_static(&[1, 0]));
    assert_eq!(frames(&mut world, a)[0], taken);
}

/// FIRE A_01 cast again as its first one runs out (its 5 s reuse is over a
/// step before its 5 s 'dura') takes the first one's place, its GroupID's and
/// level: who knows the hero is told of the cast, its end, the new buff and
/// then the end of the old one (0xB072) [V original server], which does not
/// end again.
#[test]
fn an_imbue_takes_the_place_of_a_running_one_of_its_group_and_level() {
    let (mut world, [a, b], hero, _) = imbuing(1000);
    send(&mut world, a, imbue(124));
    let first = instance_of(&frames(&mut world, a)) + 1;
    for _ in 0..150 {
        world.step();
    }
    frames(&mut world, a);
    frames(&mut world, b);
    send(&mut world, a, imbue(124));
    let sent = frames(&mut world, b);
    let instance = instance_of(&sent);
    let removed = |buff| BuffRemove {
        buff_instance_ids: vec![buff],
    };
    let old = Packet::BuffRemove(removed(first));
    let told = [&imbued(hero, 124, instance)[..], &[old][..]].concat();
    assert_eq!(sent, encoded(&told));
    assert_eq!(removals(&mut world, b, 200), [(151, removed(instance + 1))]);
}

/// The killed Mangnyang's body lies 150 steps (5 s); then the hero is told it
/// is gone (0x3016), and it leaves the world. 420 to 510 steps (14 to 17 s)
/// after its death, the monster of its row comes back under a new uid,
/// standing at the row with full HP, as a single spawn whose last byte is 1.
#[test]
fn a_killed_monster_is_taken_away_and_its_row_comes_back() {
    let mut shard = armed_at("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    frames(world, s);
    send(world, s, attack(mob));
    let died = (0..60 * 30u64).find(|_| {
        world.step();
        frames(world, s).iter().any(|f| f.0 == 0x30BF)
    });
    let died = died.unwrap();
    let (mut gone, mut back) = (None, None);
    for step in died + 1..died + 600 {
        world.step();
        for (opcode, body) in frames(world, s) {
            match opcode {
                0x3016 => gone = Some((step, body)),
                0x3015 => back = Some((step, body)),
                _ => {}
            }
        }
    }
    let gone = gone.unwrap();
    assert_eq!((gone.0, &gone.1[..]), (died + 150, &mob.to_le_bytes()[..]));
    assert!(world.monster(mob).is_none());
    let (at, spawn) = back.unwrap();
    assert!((died + 420..=died + 510).contains(&at), "{at}");
    let (new, m) = world.monsters().next().unwrap();
    assert_ne!(new, mob);
    let placed = (m.ref_id, m.position.x, m.position.z, m.hp, m.walk);
    assert_eq!(placed, (1933, 979.0, 1419.0, 54, None));
    let tail = spawn[spawn.len() - 1];
    assert_eq!((&spawn[4..8], tail), (&new.to_le_bytes()[..], 1));
}

/// The first six columns of `leveldata.txt:1` and `:2`.
const LEVELS: &str = "1\t118\t1\t0\t0\t24\r\n2\t470\t1\t0\t0\t47\r\n";

/// A kill gives a level 1 hero without masteries the 23 EXP and 119 SP-EXP
/// that the vSRO server gave for a Mangnyang (`packet_dump/0x3056.log:19`),
/// the monster named as their origin. From 390 SP-EXP that makes a skill
/// point, which its client is told (0x304E 2), with 109 SP-EXP left over.
#[test]
fn a_kill_gives_exp_and_sp_exp_and_400_sp_exp_make_a_skill_point() {
    let hero = Character {
        level: 1,
        max_level: 1,
        skill_exp: 390,
        skill_points: 7,
        ..hero()
    };
    let mut refdata = monster_data("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    refdata.add_levels(LEVELS);
    let mut shard = armed(refdata, hero);
    let (s, uid) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    frames(world, s);
    send(world, s, attack(mob));
    let (mut exp, mut points) = (Vec::new(), Vec::new());
    for _ in 0..60 * 30 {
        world.step();
        for (op, body) in frames(world, s) {
            match Packet::deserialize(op, body).unwrap() {
                Packet::ReceiveExperience(p) => exp.push((p.exp_origin, p.experience, p.sp_exp)),
                Packet::CharacterPointsUpdate(p) => points.push(p),
                _ => {}
            }
        }
    }
    let sp = CharacterPointsUpdate::Sp {
        amount: 8,
        display: 0,
    };
    assert_eq!((exp, points), (vec![(mob, 23, 119)], vec![sp]));
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.exp, c.skill_exp, c.skill_points), (23, 109, 8));
}

/// Two heroes hurt the Mangnyang, one from each side. When it dies, each gains
/// for its share of the damage, the one that did not kill it too: less than
/// the 23 EXP and 119 SP-EXP of a kill alone [V original server].
#[test]
fn whoever_hurt_a_monster_gains_for_its_share() {
    let at = |name: &str, x| Character {
        name: name.to_owned(),
        level: 1,
        max_level: 1,
        position: Position {
            x,
            ..hero().position
        },
        ..hero()
    };
    let mut refdata = monster_data("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    refdata.add_levels(LEVELS);
    let heroes = vec![("a", at("Hero", 969.0)), ("b", at("Second", 989.0))];
    let mut shard = armed_all(refdata, heroes);
    let (a, _) = enter_as(&mut shard, "a", "Hero");
    let (b, _) = enter_as(&mut shard, "b", "Second");
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    send(world, a, attack(mob));
    send(world, b, attack(mob));
    let mut gained = Vec::new();
    for _ in 0..60 * 30 {
        world.step();
        for s in [a, b] {
            for (op, body) in frames(world, s) {
                if let Packet::ReceiveExperience(p) = Packet::deserialize(op, body).unwrap() {
                    gained.push((s, p.exp_origin, p.experience, p.sp_exp));
                }
            }
        }
    }
    let sessions: Vec<SessionId> = gained.iter().map(|g| g.0).collect();
    assert_eq!(sessions, [a, b], "{gained:?}");
    for (_, origin, exp, sp_exp) in gained {
        assert!(origin == mob && (1..23).contains(&exp) && (1..119).contains(&sp_exp));
    }
}

/// The values follow from level, STR and INT (decision 0025 E2). A kill that
/// takes the EXP past the level's need (115 + 23 against 118 at level 1, as
/// at `packet_dump/0x3056.log:24`) is one 0x3056 with the 3 free stat points,
/// then 0x3054 with the hero's uid, the values of level 2 (STR and INT 21,
/// max HP and MP 214) and HP and MP filled (0x3057, source 0x80), as the vSRO
/// server's level-up of 2026-08-12 [V capture, peer vSRO].
#[test]
fn a_kill_past_the_levels_need_raises_the_level() {
    let hero = Character {
        level: 1,
        max_level: 1,
        exp: 115,
        mp: 150,
        ..hero()
    };
    let mut refdata = monster_data("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    refdata.add_levels(LEVELS);
    let mut shard = armed(refdata, hero);
    let (s, uid) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    // At level 1 with STR and INT 20 the maximum is 200: the stored HP of
    // 1000 enters as it, the MP of 150 as it is.
    let entered = world
        .take_frames(s)
        .into_iter()
        .find(|f| f.opcode == 0x303D);
    let Ok(Packet::CharacterStatsUpdate(entry)) =
        Packet::deserialize(0x303D, entered.unwrap().body)
    else {
        panic!("0x303D decodes");
    };
    let c = &world.player(uid).unwrap().character;
    assert_eq!(
        (entry.max_hp, entry.max_mp, c.hp, c.mp),
        (200, 200, 200, 150)
    );
    send(world, s, attack(mob));
    let (mut order, mut exp, mut shown, mut values, mut bars) =
        (vec![], vec![], vec![], vec![], vec![]);
    for _ in 0..60 * 30 {
        world.step();
        for f in world.take_frames(s) {
            match Packet::deserialize(f.opcode, f.body).unwrap() {
                Packet::ReceiveExperience(p) => exp.push(p),
                Packet::EntityLevelUp(p) => shown.push(p.unique_id),
                Packet::CharacterStatsUpdate(p) => values.push(p),
                // The MP regained while the swings run is not this test's.
                Packet::EntityBarsUpdate(p)
                    if p.unique_id == uid && p.source != BARS_SOURCE_REGEN =>
                {
                    bars.push(p)
                }
                _ => continue,
            }
            order.push(f.opcode);
        }
    }
    assert_eq!(order, [0x3056, 0x3054, 0x303D, 0x3057]);
    let up = ReceiveExperience {
        exp_origin: mob,
        experience: 23,
        sp_exp: 119,
        flags: 0,
        cumulated: None,
        accumulated: None,
        stat_points: Some(3),
    };
    assert_eq!((exp, shown), (vec![up], vec![uid]));
    // The sword's attack (15 to 16, no PAStr in this row) and the hit and
    // parry of level 2.
    let level_2 = CharacterStatsUpdate {
        phys_attack_min: 15,
        phys_attack_max: 16,
        mag_attack_min: 0,
        mag_attack_max: 0,
        phys_defense: 0,
        mag_defense: 0,
        hit_rate: 12,
        parry_rate: 12,
        max_hp: 214,
        max_mp: 214,
        strength: 21,
        intelligence: 21,
    };
    let filled = EntityBarsUpdate {
        unique_id: uid,
        source: BARS_SOURCE_LEVEL_UP,
        flag: BARS_FLAG_HP | BARS_FLAG_MP,
        hp: Some(214),
        mp: Some(214),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    assert_eq!((values, bars), (vec![level_2], vec![filled]));
    let c = &world.player(uid).unwrap().character;
    assert_eq!((c.level, c.max_level, c.exp, c.stat_points), (2, 2, 20, 3));
}

/// The gold piles as the user's data holds them (itemdata_5000.txt:1-3):
/// ITEM_ETC_GOLD_01 to _03 (3/3/5), Param1 1, 1000 and 10000, each lying
/// 180000 ms.
fn gold_rows() -> String {
    let piles = [
        ("1", "ITEM_ETC_GOLD_01", "1"),
        ("2", "ITEM_ETC_GOLD_02", "1000"),
        ("3", "ITEM_ETC_GOLD_03", "10000"),
    ];
    let rows: Vec<String> = piles
        .iter()
        .map(|&(id, code, least)| {
            let types = [(9, "3"), (10, "3"), (11, "5"), (13, "180000")];
            row(
                160,
                &[&[(1, id), (2, code), (118, least)][..], &types[..]].concat(),
            )
        })
        .collect();
    rows.join("\n")
}

/// The Mangnyang next to the hero (10 units east), and gold as the user's
/// data holds it: a level 1 monster drops 28 to 59 (levelgold.txt:1).
fn gold_data() -> RefData {
    let mut refdata = monster_data("1933\t25000\t979.0\t0.0\t1419.0\r\n");
    refdata.add_items(&gold_rows());
    refdata.add_level_gold("1\t28\t59\r\n");
    refdata
}

/// A killed Mangnyang drops its gold for the hero in the step it dies, each
/// pile alone (0x3015): an ITEM_ETC_GOLD_01 of 28 to 59 gold (a level 1
/// monster, levelgold.txt:1), owned by the hero's id, from the Mangnyang
/// (source 5), 10 to 30 units from it. A client that comes into the game
/// later is shown the piles in its group, and 180 s after the death they go
/// (0x3016).
#[test]
fn a_killed_monster_drops_gold_that_lies_until_its_decay_time() {
    let mut shard = armed(gold_data(), hero());
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    let at = world.monster(mob).unwrap().position;
    frames(world, s);
    send(world, s, attack(mob));
    let (mut died, mut piles) = (None, Vec::new());
    for step in 0..60 * 30u64 {
        world.step();
        for (opcode, body) in frames(world, s) {
            match opcode {
                0x30BF => died = Some(step),
                0x3015 => piles.push((step, body)),
                _ => {}
            }
        }
        if died.is_some() {
            break;
        }
    }
    let died = died.unwrap();
    let characters = CharacterData::parse_shard(&monster_rows());
    let items = ItemData::parse_shard(&gold_rows());
    let client = SpawnTables {
        characters: Some(&characters),
        items: Some(&items),
        gates: None,
    };
    let mut uids = Vec::new();
    for (step, body) in &piles {
        let (pile, tail) = parse_single_spawn(body, &client).unwrap();
        let SpawnKind::Item {
            amount: Some(amount),
            owner,
            ..
        } = pile.kind
        else {
            panic!("{pile:?}");
        };
        assert_eq!(
            (*step, pile.ref_id, owner, pile.spawn_rarity),
            (died, 1, Some(1), Some(0))
        );
        assert!((28..=59).contains(&amount), "{amount}");
        let from = SingleTail::Item {
            source: 5,
            dropper: Some(mob),
        };
        assert_eq!((pile.position.region, tail), (at.region, from));
        let apart = (pile.position.x - at.x).hypot(pile.position.z - at.z);
        assert!((10.0..=30.0).contains(&apart), "{apart}");
        uids.push(pile.unique_id);
    }
    assert!(!uids.is_empty());
    for _ in 0..200 {
        world.step();
    }
    world.disconnect(s);
    let (s, _) = enter(&mut shard);
    let world = &mut shard.0;
    let seen = frames(world, s);
    let begin = seen.iter().position(|f| f.0 == 0x3017).unwrap();
    let (kind, count) = (
        seen[begin].1[0],
        u16::from_le_bytes([seen[begin].1[1], seen[begin].1[2]]),
    );
    let group = parse_group_spawn(&seen[begin + 1].1, kind == 1, count, &client);
    let shown: Vec<u32> = group.spawns.iter().map(|e| e.unique_id).collect();
    assert_eq!(shown, uids);
    let mut gone = Vec::new();
    for step in died + 201..died + 5500 {
        world.step();
        for (opcode, body) in frames(world, s) {
            if opcode == 0x3016 {
                gone.push((step, u32::from_le_bytes(body[..4].try_into().unwrap())));
            }
        }
    }
    let due: Vec<(u64, u32)> = uids.iter().map(|uid| (died + 5400, *uid)).collect();
    assert_eq!((gone, world.ground_items().count()), (due, 0));
}

fn pickup(item: u32) -> Packet {
    let target = ActionTarget::Entity { unique_id: item };
    Packet::ObjectActionRequest(ObjectActionRequest::Execute(ActionCommand::Pickup(target)))
}

/// A world in which the hero killed the Mangnyang for gold.
struct Killed {
    shard: (World, Arc<MemoryStore>),
    s: SessionId,
    hero: u32,
    /// The first pile dropped: its uid, where it lies and its gold.
    pile: (u32, SpawnPosition, u32),
}

/// The hero kills the Mangnyang in a world with gold, up to the step it dies,
/// whose frames are taken.
fn killed_for_gold() -> Killed {
    let mut shard = armed(gold_data(), hero());
    let (s, hero) = enter(&mut shard);
    let world = &mut shard.0;
    let mob = world.monsters().next().unwrap().0;
    frames(world, s);
    send(world, s, attack(mob));
    let characters = CharacterData::parse_shard(&monster_rows());
    let items = ItemData::parse_shard(&gold_rows());
    let client = SpawnTables {
        characters: Some(&characters),
        items: Some(&items),
        gates: None,
    };
    let pile = (0..60 * 30).find_map(|_| {
        world.step();
        let (_, body) = frames(world, s).into_iter().find(|f| f.0 == 0x3015)?;
        let (pile, _) = parse_single_spawn(&body, &client)?;
        let SpawnKind::Item { amount, .. } = pile.kind else {
            return None;
        };
        Some((pile.unique_id, pile.position, amount?))
    });
    let pile = pile.unwrap();
    Killed {
        shard,
        s,
        hero,
        pile,
    }
}

/// The hero walks to `(x, z)` of `region` and stands there; what it was sent
/// meanwhile is taken.
fn walk_to(world: &mut World, s: SessionId, hero: u32, region: u16, (x, z): (f32, f32)) {
    while world.player(hero).unwrap().attack.is_some() {
        world.step();
    }
    let (x, z) = (x.round() as i32, z.round() as i32);
    send(
        world,
        s,
        Packet::MovementRequest(MovementRequest::ToLocation { region, x, y: 0, z }),
    );
    while world.player(hero).unwrap().walk.is_some() {
        world.step();
    }
    frames(world, s);
}

/// What the hero's client is sent until pile `pile` is gone, but for others'
/// moves and goings.
fn until_picked(world: &mut World, s: SessionId, hero: u32, pile: u32) -> Vec<(u16, Vec<u8>)> {
    let mut seen = Vec::new();
    for _ in 0..30 * 30 {
        for (opcode, body) in frames(world, s) {
            let about = u32::from_le_bytes(body[..4.min(body.len())].try_into().unwrap_or([0; 4]));
            let others = (opcode == 0xB021 && about != hero) || (opcode == 0x3016 && about != pile);
            if !others {
                seen.push((opcode, body.to_vec()));
            }
        }
        if world.ground_item(pile).is_none() {
            break;
        }
        world.step();
    }
    seen
}

/// The pickup's frames as the vSRO server sends them, for `amount` gold that
/// the hero, who had none, picked up facing `rotation`.
fn picked_up(hero: u32, pile: u32, amount: u32, rotation: u8) -> Vec<(u16, Vec<u8>)> {
    let total = [&[1][..], &u64::from(amount).to_le_bytes(), &[0]].concat();
    let bend = [&hero.to_le_bytes()[..], &[rotation]].concat();
    let picked = [&[1, 6, 0xFE][..], &amount.to_le_bytes()].concat();
    vec![
        (0x304E, total),
        (0x3016, pile.to_le_bytes().to_vec()),
        (0x3036, bend),
        (0xB034, picked),
        (0xB074, vec![2, 0]),
    ]
}

/// A pile 100 units off is answered `01 01`; the hero walks until it is 1.9
/// units from it, then picks it up facing it, and has its gold.
#[test]
fn a_pile_out_of_reach_is_walked_to_and_picked_up() {
    let Killed {
        mut shard,
        s,
        hero,
        pile: (pile, at, amount),
    } = killed_for_gold();
    let world = &mut shard.0;
    walk_to(world, s, hero, at.region, (at.x - 100.0, at.z));
    send(world, s, pickup(pile));
    let seen = until_picked(world, s, hero, pile);
    let Packet::MovementResponse(walk) =
        Packet::deserialize(seen[1].0, seen[1].1.clone().into()).unwrap()
    else {
        panic!("{:#06x}", seen[1].0);
    };
    let short = (walk.x as f32 - at.x).hypot(walk.z as f32 - at.z);
    assert!(
        walk.unique_id == hero && (1.2..=2.6).contains(&short),
        "{short}"
    );
    // Walking along +x, the hero faces 0.
    let mut expected = vec![(0xB074, vec![1, 1]), seen[1].clone()];
    expected.extend(picked_up(hero, pile, amount, 0));
    assert_eq!(seen, expected);
    let gold = world.player(hero).unwrap().character.gold;
    assert_eq!(gold, u64::from(amount));
}

/// A pile under the hero is picked up in the step after the request.
#[test]
fn a_pile_in_reach_is_picked_up_at_once() {
    let Killed {
        mut shard,
        s,
        hero,
        pile: (pile, at, amount),
    } = killed_for_gold();
    let world = &mut shard.0;
    walk_to(world, s, hero, at.region, (at.x, at.z));
    send(world, s, pickup(pile));
    world.step();
    let seen = until_picked(world, s, hero, pile);
    let rotation = seen[3].1[4];
    let mut expected = vec![(0xB074, vec![1, 1])];
    expected.extend(picked_up(hero, pile, amount, rotation));
    assert_eq!(seen, expected);
}

/// A pickup asked for while the killing swing runs waits behind it (`01
/// 02`), takes over when it ends (`02 01`), and then runs.
#[test]
fn a_pickup_waits_behind_a_swing() {
    let Killed {
        mut shard,
        s,
        hero,
        pile: (pile, _, amount),
    } = killed_for_gold();
    let world = &mut shard.0;
    send(world, s, pickup(pile));
    let seen = until_picked(world, s, hero, pile);
    let answers: Vec<&[u8]> = (seen.iter())
        .filter(|f| f.0 == 0xB074)
        .map(|f| &f.1[..])
        .collect();
    assert_eq!(answers, [&[1, 2][..], &[2, 1], &[2, 0]]);
    let gold = world.player(hero).unwrap().character.gold;
    assert_eq!(gold, u64::from(amount));
}

/// With the bench's gold chance fixed (`World::fix_gold_drop`), a kill drops
/// one pile at 1000 per mille and none at 0.
#[test]
fn a_fixed_gold_chance_drops_one_pile_or_none() {
    let piles = |permille| {
        let mut shard = armed(gold_data(), hero());
        shard.0.fix_gold_drop(permille);
        let (s, _) = enter(&mut shard);
        let world = &mut shard.0;
        let mob = world.monsters().next().unwrap().0;
        send(world, s, attack(mob));
        while world.monster(mob).is_some_and(|m| m.hp > 0) {
            world.step();
        }
        world.ground_items().count()
    };
    assert_eq!((piles(1000), piles(0)), (1, 0));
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
/// slot.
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
    refdata.add_npcs("2005\t25000\t990.0\t0.0\t1419.0\r\n");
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
        Packet::InventoryOperationRequest(InventoryOperationRequest::Buy {
            tab: 0,
            slot: 5,
            quantity,
            npc_unique_id: seller,
        })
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
    let buy = InventoryOperationRequest::Buy {
        tab: 0,
        slot: 0,
        quantity: 1,
        npc_unique_id: seller,
    };
    send(world, s, Packet::InventoryOperationRequest(buy));
    let bought = Item {
        slot: 13,
        ref_id: 7488,
        count: 1,
    };
    let buyer = &world.player(hero).unwrap().character;
    assert_eq!((buyer.gold, &buyer.bag), (0, &vec![bought]));

    let here = buyer.position;
    assert!(server::teleport::start(world, hero, here));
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
