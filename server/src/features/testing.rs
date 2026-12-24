//! A world with characters in the game, for the tests of the modules.

pub(crate) mod fight;
pub(crate) mod gold;

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;

use super::npc::api::start_teleport;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{AccountId, Character, MemoryStore, Position, Storage};
use crate::world::{SessionId, World};

/// The region the characters stand in.
pub(crate) const REGION: u16 = 25000;

/// The model of the characters, a player's (type ids 1/1).
const MODEL: u32 = 1907;

/// A table row: `values` at their columns, 0 elsewhere.
pub(crate) fn row(width: usize, values: &[(usize, &str)]) -> String {
    let mut row = vec!["0"; width];
    for (at, value) in values {
        row[*at] = value;
    }
    row.join("\t")
}

/// The characterdata row of model `id`: its type ids behind the first, and its
/// walk and run speeds.
pub(crate) fn model_row(id: u32, tid: [u32; 3], speeds: [u32; 2]) -> String {
    let mut row = vec![0; 60];
    row[1] = id;
    row[9..12].copy_from_slice(&tid);
    row[46..48].copy_from_slice(&speeds);
    let row: Vec<String> = row.iter().map(u32::to_string).collect();
    row.join("\t")
}

/// A level 10 character at (`x`, `z`) of [`REGION`]. Its 20 STR and INT make
/// 239 maximum HP and MP, and it enters with both full.
pub(crate) fn character(name: &str, x: f32, z: f32) -> Character {
    Character {
        id: 0,
        name: name.to_owned(),
        ref_id: MODEL,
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

/// A world with everything the server can do, and with what `extra` registers
/// for the test, in which the characters of `cast` are in the game. Each has
/// an account of its own: the first has JID 1 and the store's id 1, the next 2.
/// What their clients were sent on the way in is dropped.
pub(crate) fn shard(
    mut refdata: RefData,
    extra: impl FnOnce(&mut Registrar),
    cast: Vec<Character>,
) -> (World, Vec<(SessionId, u32)>) {
    refdata.add_characters(&model_row(MODEL, [1, 1, 0], [16, 50]));
    let mut registrar = Registrar::default();
    super::register(&mut registrar);
    extra(&mut registrar);
    let store = Arc::new(MemoryStore::default());
    let mut world = World::with(registrar, store, refdata, 1);
    let cast = (1..).zip(cast);
    let entered: Vec<(SessionId, u32)> = cast
        .map(|(id, c)| enter(&mut world, Character { id, ..c }))
        .collect();
    for (session, _) in &entered {
        world.take_frames(*session);
    }
    world.take_events();
    (world, entered)
}

/// `character` comes into the game with the account of its own id; its
/// session and its unique id.
pub(crate) fn enter(world: &mut World, character: Character) -> (SessionId, u32) {
    let session = loading(world, character);
    world.receive(session, 0x3012, Bytes::new());
    let uid = world.uid(session).expect("the character is in the game");
    (session, uid)
}

/// [`enter`] up to where the client loads the world: it was sent the
/// character's record and has not answered 0x3012 yet.
pub(crate) fn loading(world: &mut World, character: Character) -> SessionId {
    let (account, name) = (AccountId(character.id), character.name.clone());
    let token = world
        .admit(account, &name, vec![character], Storage::default())
        .expect("the account has no session");
    let session = world.connect();
    let login = AgentLoginRequest {
        token,
        username: name.clone(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(world, session, login);
    world.receive(session, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: name,
    };
    send(world, session, join);
    session
}

/// The character of `session` teleports to (`x`, `z`) of [`REGION`]; its new
/// unique id.
pub(crate) fn teleport(world: &mut World, session: SessionId, x: f32, z: f32) -> u32 {
    let uid = world.uid(session).expect("the character is in the game");
    assert!(start_teleport(world, uid, character("", x, z).position));
    arrive(world, session)
}

/// The client of `session` loads the place its character teleports to, and the
/// character comes back; its new unique id.
pub(crate) fn arrive(world: &mut World, session: SessionId) -> u32 {
    world.receive(session, 0x34B6, Bytes::new());
    world.receive(session, 0x3012, Bytes::new());
    world.uid(session).expect("the character came back")
}

/// `packet` from the client of `session`.
pub(crate) fn send(world: &mut World, session: SessionId, packet: impl Into<Packet>) {
    let (opcode, body) = packet.into().into_serialize();
    world.receive(session, opcode, body);
}

/// What the client of `session` was sent since the last call.
pub(crate) fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let frames = world.take_frames(session).into_iter();
    frames.map(|f| (f.opcode, f.body.to_vec())).collect()
}

/// The frame `packet` travels in.
pub(crate) fn wire(packet: impl Into<Packet>) -> (u16, Vec<u8>) {
    let (opcode, body) = packet.into().into_serialize();
    (opcode, body.to_vec())
}

pub(crate) fn opcodes(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

/// `n` steps go by.
pub(crate) fn steps(world: &mut World, n: u64) {
    for _ in 0..n {
        world.step();
    }
}
