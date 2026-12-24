//! A teleport in-process: the character leaves, its client resets and loads
//! it again at the destination under a new unique id.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::character_data::{parse_character_info, ItemClass, ItemClassResolver};
use packets::agent::entity_spawn::parse_single_spawn;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, MovementRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Store};
use server::world::{Event, Phase, Reason, SessionId, World};
use sro_textdata::characterdata::CharacterData;
use sro_textdata::spawn::SpawnTables;

const REGION: u16 = 25000;

/// The smith at the start point and a warehouse two regions east, by the
/// destination.
const NPCPOS: &str = "2003\t25000\t332.73001\t0.0\t1406.7\r\n\
                      2013\t25002\t120.0\t0.0\t120.0\r\n";

fn character(name: &str, x: f32) -> Character {
    Character {
        id: 0,
        name: name.to_owned(),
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
        hp: 239,
        mp: 239,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: REGION,
            x,
            y: 0.0,
            z: 1419.0,
            heading: 0x4000,
        },
        return_point: 2094,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
    }
}

/// The characterdata rows: the player model (1907, type ids 1/1, with its
/// speeds) and the two NPCs' models (1/2/2).
fn model_rows() -> String {
    let model = |id: &str, tid: [&str; 3], speeds: (&str, &str)| {
        let mut row = vec![String::from("0"); 105];
        (row[1], row[9], row[10], row[11]) =
            (id.into(), tid[0].into(), tid[1].into(), tid[2].into());
        (row[46], row[47]) = (speeds.0.into(), speeds.1.into());
        row.join("\t")
    };
    [
        model("1907", ["1", "1", "0"], ("16", "50")),
        model("2003", ["1", "2", "2"], ("0", "0")),
        model("2013", ["1", "2", "2"], ("0", "0")),
    ]
    .join("\n")
}

/// Two accounts, `a` with Hero and `b` with Bystander next to it, in a world
/// of [`model_rows`] and [`NPCPOS`].
fn world() -> (World, Arc<MemoryStore>) {
    let mut refdata = RefData::default();
    refdata.add_characters(&model_rows()).unwrap();
    refdata.add_npcs(NPCPOS).unwrap();

    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![character("Hero", 969.0)]);
    store.add_account("b", "b", vec![character("Bystander", 979.0)]);
    let store = Arc::new(store);
    (World::seeded(store.clone(), refdata, 19), store)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

/// `name` of account `user` in the game; what its client was sent and what
/// was reported so far is dropped.
fn enter(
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
    world.receive(s, 0x3012, Bytes::new());
    world.take_frames(s);
    world.take_events();
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("{name} is in the game");
    };
    (s, uid)
}

fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Bytes)> {
    let frames = world.take_frames(session).into_iter();
    frames.map(|f| (f.opcode, f.body)).collect()
}

fn opcodes(frames: &[(u16, Bytes)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

/// The server holds no items here, so the reader never asks for a class.
struct NoItems;

impl ItemClassResolver for NoItems {
    fn item_class(&self, _: u32) -> ItemClass {
        ItemClass::Unknown
    }
}

fn uid_of(world: &World, ref_id: u32) -> u32 {
    world.npcs().find(|(_, n)| n.ref_id == ref_id).unwrap().0
}

/// Hero teleports two regions east. Its client is sent the empty state board
/// (0x30D2), is told the smith is gone (one despawn group), then 0x34B5 with
/// the region, and nothing else until
/// it reset: a walk in between is not answered. After 0x34B6 comes the
/// record at the destination under a new uid, after 0x3012 the values and
/// the warehouse there; the old uid is gone.
#[test]
fn a_teleport_reloads_the_character_at_the_destination_under_a_new_uid() {
    let mut shard = world();
    let (s, hero) = enter(&mut shard, "a", "Hero");
    let world = &mut shard.0;
    let destination = Position {
        region: REGION + 2,
        x: 100.0,
        y: 0.0,
        z: 100.0,
        heading: 0,
    };
    assert!(server::teleport::start(world, hero, destination));
    let left = frames(world, s);
    assert_eq!(opcodes(&left), [0x30D2, 0x3017, 0x3019, 0x3018, 0x34B5]);
    assert_eq!(&left[0].1[..], &[0, 0, 0, 0]);
    assert_eq!(
        (left[1].1[0], &left[2].1[..]),
        (2, &uid_of(world, 2003).to_le_bytes()[..])
    );
    assert_eq!(&left[4].1[..], &(REGION + 2).to_le_bytes());
    assert!(matches!(world.phase(s), Some(Phase::Teleporting { uid, .. }) if uid == hero));

    let walk = MovementRequest::ToLocation {
        region: REGION + 2,
        x: 110,
        y: 0,
        z: 100,
    };
    send(world, s, Packet::MovementRequest(walk));
    assert!(frames(world, s).is_empty());
    let unanswered = Event::Rejected {
        session: s,
        opcode: 0x7021,
        len: 9,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [unanswered]);

    world.receive(s, 0x34B6, Bytes::new());
    let loaded = frames(world, s);
    assert_eq!(opcodes(&loaded), [0x34A5, 0x3013, 0x34A6, 0x3020]);
    let Some(Phase::Joining { uid: again, .. }) = world.phase(s) else {
        panic!("the client loads the world");
    };
    assert_ne!(again, hero);
    assert_eq!(loaded[3].1[..4], again.to_le_bytes());
    let info = parse_character_info(&loaded[1].1, Some(again), &NoItems);
    assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
    let at = info
        .spawn
        .map(|p| (p.unique_id, p.region, p.x, p.z, p.heading));
    assert_eq!(at, Some((again, REGION + 2, 100.0, 100.0, 0x4000)));

    world.receive(s, 0x3012, Bytes::new());
    let seen = frames(world, s);
    assert_eq!(opcodes(&seen), [0x303D, 0x3017, 0x3019, 0x3018]);
    assert_eq!(seen[1].1[0], 1);
    assert_eq!(seen[2].1[4..8], uid_of(world, 2013).to_le_bytes());
    assert_eq!(
        world.take_events(),
        [Event::Joined {
            session: s,
            uid: again
        }]
    );
    assert!(world.player(hero).is_none());
    let moved = world.player(again).unwrap().character.position;
    assert_eq!((moved.region, moved.x, moved.z), (REGION + 2, 100.0, 100.0));
}

/// Bystander stands next to Hero. When Hero teleports within the region, the
/// Bystander's client is told Hero's old uid is gone (0x3016), and after
/// Hero's 0x3012 it is shown Hero under the new uid (0x3015).
#[test]
fn a_bystander_sees_the_old_uid_go_and_the_new_one_come() {
    let mut shard = world();
    let (s, hero) = enter(&mut shard, "a", "Hero");
    let (b, _) = enter(&mut shard, "b", "Bystander");
    let world = &mut shard.0;
    frames(world, s);
    let destination = Position {
        region: REGION,
        x: 969.0,
        y: 0.0,
        z: 600.0,
        heading: 0,
    };
    assert!(server::teleport::start(world, hero, destination));
    assert_eq!(
        frames(world, b),
        [(0x3016, Bytes::copy_from_slice(&hero.to_le_bytes()))]
    );
    world.receive(s, 0x34B6, Bytes::new());
    world.receive(s, 0x3012, Bytes::new());
    let Some(Phase::Game { uid: again, .. }) = world.phase(s) else {
        panic!("Hero is in the game again");
    };
    let shown = frames(world, b);
    assert_eq!(opcodes(&shown), [0x3015]);
    let characters = CharacterData::parse_shard(&model_rows()).unwrap();
    let tables = SpawnTables {
        characters: Some(&characters),
        items: None,
        gates: None,
    };
    let (entity, _) = parse_single_spawn(&shown[0].1, &tables).unwrap();
    assert_eq!(entity.unique_id, again);
}
