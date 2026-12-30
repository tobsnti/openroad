//! A world with characters in the game, for the tests of the modules.

pub(crate) mod client;
pub(crate) mod fight;
pub(crate) mod gold;
pub(crate) mod scene;
pub(crate) mod transport;

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::character_data::{parse_character_info, ParsedCharacterInfo};
use packets::agent::entity_spawn::{parse_single_spawn, SpawnedEntity};
use packets::agent::ingame::PartyInviteRequest;
use packets::agent::party::PartyCreationRequest;
use packets::agent::pet::COS_HGP_FULL;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, LobbyCharacter};
use packets::Packet;

use super::combat::api::unspare;
use super::travel::api::start_teleport;
use crate::companion::{Companion, Task};
use crate::persist::ask_account;
use crate::persist::rows::{Row, Value};
use crate::persist::tables::ITEM_LOG;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Character, Item, MemoryStore, Position, Store};
use crate::world::{SessionId, World};

/// The region the characters stand in.
pub(crate) const REGION: u16 = 25000;

/// The model of the characters, a player's (type ids 1/1).
pub(crate) const MODEL: u32 = 1907;

/// A European's, of which the user's characterdata has none.
pub(crate) const EUROPEAN: u32 = 14717;

/// A table row: `values` at their columns, 0 elsewhere.
pub(crate) fn row(width: usize, values: &[(usize, &str)]) -> String {
    let mut row = vec!["0"; width];
    for (at, value) in values {
        row[*at] = value;
    }
    row.join("\t")
}

/// The characterdata row of model `id`: its type ids behind the first, and its
/// walk and run speeds. One that is knocked down lies for 3 s, as in the user's rows.
/// Only [`EUROPEAN`] is from Europe.
pub(crate) fn model_row(id: u32, tid: [u32; 3], speeds: [u32; 2]) -> String {
    let mut row = vec![0; 105];
    row[1] = id;
    row[9..12].copy_from_slice(&tid);
    row[14] = u32::from(id == EUROPEAN);
    row[46..48].copy_from_slice(&speeds);
    row[81..83].copy_from_slice(&[3, 3000]);
    let row: Vec<String> = row.iter().map(u32::to_string).collect();
    row.join("\t")
}

/// The characterdata row of the NPC model `id` with its code name.
pub(crate) fn npc_row(id: u32, name: &str) -> String {
    let row = model_row(id, [1, 2, 2], [0, 0]);
    let mut row: Vec<&str> = row.split('\t').collect();
    row[2] = name;
    row.join("\t")
}

/// COS_C_HORSE1 of the user's characterdata.
pub(crate) const HORSE: u32 = 2191;

/// The characterdata row of [`HORSE`]: it walks 45 and runs 90 units a second,
/// and has 983 HP, a PAR of 20 % and an ER of 65.
pub(crate) fn horse_row() -> String {
    let type_ids = [(9, "1"), (10, "2"), (11, "3"), (12, "1")];
    let rest = [
        (1, "2191"),
        (2, "COS_C_HORSE1"),
        (46, "45"),
        (47, "90"),
        (59, "983"),
        (73, "20"),
        (75, "65"),
    ];
    row(105, &[&type_ids[..], &rest[..]].concat())
}

/// COS_P_WOLF_001 of the user's characterdata, a growth pet: it walks 50 and runs
/// 75 units a second, has 360 HP, and attacks with the skill 3824 alone.
pub(crate) const WOLF: u32 = 6106;
/// COS_P_RABBIT, a grab pet: it walks 50 and runs 120 units a second and has 109
/// HP.
pub(crate) const RABBIT: u32 = 10369;

/// The characterdata rows of [`WOLF`] at levels 1 and 2 and of [`RABBIT`].
pub(crate) fn pet_rows() -> String {
    let rows = [
        ["6106", "COS_P_WOLF_001", "3", "75", "3", "1", "360", "3824"],
        ["6107", "COS_P_WOLF_002", "3", "75", "3", "2", "441", "3825"],
        ["10369", "COS_P_RABBIT", "4", "120", "6", "1", "109", "0"],
    ];
    let rows = rows.map(|[id, name, kind, run, radius, level, hp, skill]| {
        let type_ids = [(9, "1"), (10, "2"), (11, "3"), (12, kind)];
        let speeds = [(46, "50"), (47, run), (6, "COS_P_WOLF_002")];
        let rest = [(1, id), (2, name), (50, radius), (57, level), (59, hp)];
        let fight = [(71, "8"), (75, "27"), (77, "27"), (78, "2"), (83, skill)];
        row(
            105,
            &[&type_ids[..], &speeds[..], &rest[..], &fight[..]].concat(),
        )
    });
    rows.join("\n")
}

/// Has a wolf be out that the item in `slot` of `owner`'s bag called, in a world that
/// knows [`pet_rows`]. It stands where nobody sees it, so that nobody is sent anything.
pub(crate) fn pet_is_out(world: &mut World, owner: u32, slot: u8) {
    let (kind, data) = world.refdata().companion(WOLF).unwrap();
    let mut bag = world.player(owner).unwrap().character.bag.iter();
    let summoner = bag.find(|item| item.slot == slot).unwrap().serial;
    let mut position = character("", 0.0, 0.0).position;
    position.region = 1;
    world.add_companion(Companion {
        owner,
        summoner,
        ref_id: WOLF,
        kind,
        data,
        name: String::new(),
        hp: data.max_hp,
        hgp: COS_HGP_FULL,
        spared_until: 0,
        hurt_by: 0,
        position,
        walk: None,
        speed: 0.0,
        task: Task::Follows,
        rests_until: 0,
    });
}

/// A level 10 character at (`x`, `z`) of [`REGION`]. Its 20 STR and INT make
/// 239 maximum HP and MP, and it enters with both full.
pub(crate) fn character(name: &str, x: f32, z: f32) -> Character {
    let at = Position::at(REGION, x, 0.0, z);
    Character {
        level: 10,
        max_level: 10,
        hp: 239,
        mp: 239,
        ..Character::new(name, MODEL, 0x22, at)
    }
}

/// A world with everything the server can do, and with what `extra` registers
/// for the test, in which the characters of `cast` are in the game. What their
/// clients were sent on the way in is dropped.
pub(crate) fn shard(
    refdata: RefData,
    extra: impl FnOnce(&mut Registrar),
    cast: Vec<Character>,
) -> (World, Vec<(SessionId, u32)>) {
    let names: Vec<String> = cast.iter().map(|c| c.name.clone()).collect();
    let mut world = empty_shard(refdata, extra, cast);
    let names = names.iter();
    let entered: Vec<(SessionId, u32)> = names.map(|name| enter(&mut world, name)).collect();
    for (session, _) in &entered {
        world.take_frames(*session);
    }
    world.take_events();
    (world, entered)
}

/// The world of [`shard`] before anybody came into the game. The characters of
/// `cast` are in its store, each with an account of its own, of its name: the
/// first has JID 1 and the store's id 1, the next 2.
pub(crate) fn empty_shard(
    refdata: RefData,
    extra: impl FnOnce(&mut Registrar),
    cast: Vec<Character>,
) -> World {
    let mut store = MemoryStore::default();
    for character in cast {
        store.add_account(&character.name.clone(), "", vec![character]);
    }
    on_store(Arc::new(store), refdata, extra)
}

/// The world a server starts with that finds `store`, such as what an earlier
/// one left ([`World::take_store`]).
pub(crate) fn on_store(
    store: Arc<dyn Store + Send + Sync>,
    mut refdata: RefData,
    extra: impl FnOnce(&mut Registrar),
) -> World {
    for id in [MODEL, EUROPEAN] {
        let model = model_row(id, [1, 1, 0], [16, 50]);
        refdata.add_characters(&model).unwrap();
    }
    let mut registrar = Registrar::default();
    super::register(&mut registrar);
    extra(&mut registrar);
    World::with(registrar, store, refdata, 1)
}

/// The character `name` comes into the game; its session and its unique id. Whoever sees it was
/// told that it is untouchable, but it is not: the test is about something else.
pub(crate) fn enter(world: &mut World, name: &str) -> (SessionId, u32) {
    let session = loading(world, name);
    (session, loaded(world, session))
}

/// The client of `session` has loaded the world, as in [`enter`]; its character's unique id.
fn loaded(world: &mut World, session: SessionId) -> u32 {
    world.receive(session, 0x3012, Bytes::new());
    let uid = world.uid(session).expect("the character is in the game");
    unspare(world, uid);
    uid
}

/// [`enter`] up to where the client loads the world: it was sent the
/// character's record and has not answered 0x3012 yet.
pub(crate) fn loading(world: &mut World, name: &str) -> SessionId {
    let session = choosing(world, name);
    join(world, session, name);
    session
}

/// [`loading`] up to where the client was sent the characters of the account
/// `name`.
pub(crate) fn choosing(world: &mut World, name: &str) -> SessionId {
    let ticket = ticket(world, name);
    let session = log_in(world, ticket, name);
    world.receive(session, 0x7007, Bytes::from_static(&[0x02]));
    session
}

pub(crate) fn join(world: &mut World, session: SessionId, name: &str) {
    let character_name = name.to_owned();
    send(world, session, CharacterJoinRequest { character_name });
}

/// The characters the lobby's answer (0xB007) in `seen` lists.
pub(crate) fn listed(seen: &[(u16, Vec<u8>)]) -> Vec<LobbyCharacter> {
    let (opcode, body) = seen.iter().find(|f| f.0 == 0xB007).expect("a list");
    let answer = Packet::deserialize(*opcode, Bytes::copy_from_slice(body));
    let Ok(Packet::CharacterSelectionActionResponse(answer)) = answer else {
        panic!("0xB007 does not decode");
    };
    answer.characters.expect("a list on success").characters
}

/// The ticket the gateway would give out for the account `name`.
pub(crate) fn ticket(world: &mut World, name: &str) -> u32 {
    let (question, account) = ask_account(name);
    world.act(|world| world.ask(question));
    let account = account.try_recv().expect("the world has its store");
    let (account, _) = account.expect("an account of the character's name");
    let ticket = world.admit(account, name);
    ticket.expect("the account has no session")
}

/// A client that has sent its login with `token` as `name`.
pub(crate) fn log_in(world: &mut World, token: u32, name: &str) -> SessionId {
    let session = world.connect();
    let login = AgentLoginRequest {
        token,
        username: name.to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(world, session, login);
    session
}

/// The characters of `members` are in a party with `setup`, which the first
/// leads: its client asks the others, and theirs say yes.
pub(crate) fn found_party(world: &mut World, members: &[(SessionId, u32)], setup: u8) {
    let (leader, _) = members[0];
    for (at, &(member, unique_id)) in members[1..].iter().enumerate() {
        match at {
            0 => send(world, leader, PartyCreationRequest { unique_id, setup }),
            _ => send(world, leader, PartyInviteRequest { unique_id }),
        }
        world.receive(member, 0x3080, Bytes::from_static(&[1, 1]));
    }
}

/// The unique id of the NPC of model `ref_id`.
pub(crate) fn npc(world: &World, ref_id: u32) -> u32 {
    world.npcs().find(|(_, n)| n.ref_id == ref_id).unwrap().0
}

/// The character of `session` teleports to (`x`, `z`) of [`REGION`]; its new
/// unique id.
pub(crate) fn teleport(world: &mut World, session: SessionId, x: f32, z: f32) -> u32 {
    let uid = world.uid(session).expect("the character is in the game");
    assert!(start_teleport(world, uid, character("", x, z).position));
    arrive(world, session)
}

/// The character `uid` teleports to where it stands, and its client has not
/// loaded the place yet ([`arrive`]).
pub(crate) fn depart(world: &mut World, uid: u32) {
    let there = world.player(uid).unwrap().character.position;
    assert!(start_teleport(world, uid, there));
}

/// The client of `session` loads the place its character teleports to, and the
/// character comes back, as in [`enter`]; its new unique id.
pub(crate) fn arrive(world: &mut World, session: SessionId) -> u32 {
    world.receive(session, 0x34B6, Bytes::new());
    loaded(world, session)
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

/// The character's own record (0x3013) in `sent` as its client reads it, whole.
pub(crate) fn own_record(world: &World, sent: &[(u16, Vec<u8>)]) -> ParsedCharacterInfo {
    let (_, body) = sent.iter().find(|f| f.0 == 0x3013).expect("a record");
    let info = parse_character_info(body, None, world.refdata().items());
    assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
    info
}

/// The frame `packet` travels in.
pub(crate) fn wire(packet: impl Into<Packet>) -> (u16, Vec<u8>) {
    let (opcode, body) = packet.into().into_serialize();
    (opcode, body.to_vec())
}

pub(crate) fn opcodes(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

/// A frame's body that opens with the unique id `uid`.
pub(crate) fn of(uid: u32, rest: &[u8]) -> Vec<u8> {
    [&uid.to_le_bytes()[..], rest].concat()
}

/// The last record (0x3015) of `uid` the client of `session` was sent since the
/// last call of [`frames`].
pub(crate) fn record(world: &mut World, session: SessionId, uid: u32) -> SpawnedEntity {
    let seen = frames(world, session).into_iter();
    let tables = world.refdata().spawn_tables();
    let records = seen.filter(|(opcode, _)| *opcode == 0x3015);
    let mut records = records.map(|(_, body)| parse_single_spawn(&body, &tables).unwrap().0);
    let record = records.rfind(|shown| shown.unique_id == uid);
    record.expect("the client is shown it")
}

/// `items` without their serial numbers: what they are, not which.
pub(crate) fn unnumbered(items: &[Item]) -> Vec<Item> {
    let items = items.iter();
    items.map(|item| Item { serial: 0, ..*item }).collect()
}

/// What [`note_items`] noted: the item, and how many more of it there were.
#[derive(Default)]
pub(crate) struct NotedItems(pub Vec<(u32, i32)>);

/// Notes what the hooks of [`Registrar::on_items`] are told.
pub(crate) fn note_items(r: &mut Registrar) {
    r.state::<NotedItems>();
    r.on_items(|world, _, ref_id, more| {
        world.state_mut::<NotedItems>().0.push((ref_id, more));
    });
}

/// The lines of the item log that name no guild, each without its change set and
/// its place in it. The store goes with them, so this is the end of `world`.
pub(crate) fn item_log(world: World) -> Vec<Row> {
    item_log_of(world, 0)
}

/// [`item_log`] of the lines that name the guild `guild`.
pub(crate) fn item_log_of(mut world: World, guild: u32) -> Vec<Row> {
    let mut lines = world.take_store().read(&ITEM_LOG, &[]).unwrap();
    lines.retain(|line| line[8] == Value::from(guild));
    lines.into_iter().map(|line| line[2..8].to_vec()).collect()
}

/// `n` steps go by.
pub(crate) fn steps(world: &mut World, n: u64) {
    for _ in 0..n {
        world.step();
    }
}
