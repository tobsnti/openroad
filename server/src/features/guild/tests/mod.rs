//! Guilds in-process: three characters by the NPC for guilds, and what their
//! clients send and get.

mod founding;
mod letters;
mod master;
mod members;
mod notice;
mod points;
mod presence;
mod storage;
mod stored;
mod union;

use bytes::Bytes;
use packets::agent::guild::{
    GuildCreateRequest, GuildDisbandRequest, GuildKickRequest, GuildMember, GUILD_CLASS_MEMBER,
};
use packets::agent::ingame::GuildInviteRequest;
use packets::agent::prelude::{ChatRequest, SelectEntityRequest};

use crate::features::guild::roster;
use crate::features::testing::{self, character, npc_row, on_store, send, shard};
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// The general of Jangan, who is there for guilds, by the characters.
const NPCPOS: &str = "2021\t25000\t990.0\t0.0\t1419.0\r\n";

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&npc_row(2021, "NPC_CH_GENARAL_SP"))
        .unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    storage::add_items(&mut refdata);
    refdata
}

/// Hero, Kiro and Rin at level 20 with 600000 gold each, whose ids in the store
/// are 1 to 3. All see each other and the general, whose unique id is the last
/// value.
fn town() -> (World, [(SessionId, u32); 3], u32) {
    let rich = |name, x| Character {
        level: 20,
        max_level: 20,
        gold: 600_000,
        ..character(name, x, 1419.0)
    };
    let cast = vec![rich("Hero", 969.0), rich("Kiro", 975.0), rich("Rin", 980.0)];
    let (world, entered) = shard(refdata(), |_| {}, cast);
    let general = general(&world);
    (world, entered.try_into().expect("three came in"), general)
}

fn general(world: &World) -> u32 {
    world.npcs().next().unwrap().0
}

/// 0x7045 from `session`: select `npc`. The original client asks the NPC for
/// nothing more before it founds or disbands a guild [F OpenVSRO, e404152d5].
fn select(world: &mut World, session: SessionId, npc: u32) {
    send(world, session, SelectEntityRequest { unique_id: npc });
}

/// 0x70F0 from `session`: found the guild `name` at `npc`.
fn found(world: &mut World, session: SessionId, npc: u32, name: &str) {
    let name = name.to_owned();
    let request = GuildCreateRequest {
        npc_unique_id: npc,
        name,
    };
    send(world, session, request);
}

/// 0x70F1 from `session`: disband its guild at `npc`.
fn disband(world: &mut World, session: SessionId, npc: u32) {
    let request = GuildDisbandRequest { npc_unique_id: npc };
    send(world, session, request);
}

/// [`town`], where Hero has founded guild 1, `OpenRoad`. What the clients were
/// sent of it is dropped.
fn guild() -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = town();
    select(&mut world, cast[0].0, npc);
    found(&mut world, cast[0].0, npc, "OpenRoad");
    drop_frames(&mut world, &cast);
    (world, cast, npc)
}

/// What the clients were sent so far is dropped.
fn drop_frames(world: &mut World, cast: &[(SessionId, u32)]) {
    for (session, _) in cast {
        world.take_frames(*session);
    }
}

/// 0x70F3 from `session`: ask `target` into the guild.
fn invite(world: &mut World, session: SessionId, target: u32) {
    send(world, session, GuildInviteRequest { unique_id: target });
}

/// 0x3080 from `session`: the answer `body`.
fn answer(world: &mut World, session: SessionId, body: &[u8]) {
    world.receive(session, 0x3080, Bytes::copy_from_slice(body));
}

/// 0x70F4 from `session`: throw `name` out.
fn expel(world: &mut World, session: SessionId, name: &str) {
    let member_name = name.to_owned();
    send(world, session, GuildKickRequest { member_name });
}

/// 0x7025 from `session`: `message` to the channel `chat_type`, the client's third
/// line.
fn say(world: &mut World, session: SessionId, chat_type: u8, message: &str) {
    let line = ChatRequest {
        chat_type,
        chat_index: 3,
        receiver: None,
        message: message.to_owned(),
    };
    send(world, session, line);
}

/// The chat frames `session` was sent.
fn chat(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    frames.retain(|(opcode, _)| [0xB025, 0x3026].contains(opcode));
    frames
}

/// [`guild`] with Kiro as the second member.
fn two() -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = guild();
    invite(&mut world, cast[0].0, cast[1].1);
    answer(&mut world, cast[1].0, &[1, 1]);
    drop_frames(&mut world, &cast);
    (world, cast, npc)
}

/// The guild gets members without rights until it is full, at 15.
fn fill(world: &mut World) {
    let members = &mut roster::guild_mut(world, 1).members;
    for member_id in 101..=115 - members.len() as u32 {
        let member = members[0].clone();
        members.push(GuildMember {
            member_id,
            class: GUILD_CLASS_MEMBER,
            permissions: 0,
            ..member
        });
    }
}

/// The next server, after this one ended without a logout.
fn restart(mut world: World) -> World {
    on_store(world.take_store(), refdata(), |_| {})
}

/// The frames about gold, skill points and guilds `session` was sent. Others are
/// dropped.
fn told(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    let ours = [
        0x304E, 0x3080, 0x30FF, 0x3100, 0x3101, 0x3102, 0x34B3, 0x34B4, 0x38F5, 0xB0F0, 0xB0F1,
        0xB0F2, 0xB0F3, 0xB0F4, 0xB0F8, 0xB0F9, 0xB0FA, 0xB0FB, 0xB0FC, 0xB0FD, 0xB103, 0xB104,
        0xB258,
    ];
    frames.retain(|(opcode, _)| ours.contains(opcode));
    frames
}

/// 0x304E: the gold the character has now.
fn gold(amount: u64) -> (u16, Vec<u8>) {
    let amount = amount.to_le_bytes();
    (0x304E, [&[1][..], &amount, &[0]].concat())
}

/// The body of an answer that refuses with `code`.
fn refusal(code: u16) -> Vec<u8> {
    [&[2][..], &code.to_le_bytes()].concat()
}

fn text(text: &str) -> Vec<u8> {
    let length = (text.len() as u16).to_le_bytes();
    [&length, text.as_bytes()].concat()
}

/// The record of the character with the id `id` as a member at level 20: Hero, 1,
/// is the master, with every right and in command of a siege, the others have
/// neither.
fn as_member(id: u8, name: &str, offline: bool) -> Vec<u8> {
    let master = id == 1;
    let class = if master { 0 } else { 10 };
    let rights = if master { [0xFF; 4] } else { [0; 4] };
    let head = [&[id, 0, 0, 0][..], &text(name), &[class, 20]].concat();
    let counts = [&[0; 4][..], &rights, &[0; 12]].concat();
    let model = 1907u32.to_le_bytes();
    let tail = [u8::from(master), u8::from(offline)];
    [&head[..], &counts, &text(""), &model, &tail].concat()
}

/// The record of guild 1, `OpenRoad`, at level 1 with no points, notice, crest
/// or mercenaries, and with these members.
fn record(members: &[Vec<u8>]) -> Vec<u8> {
    let head = [&[1, 0, 0, 0][..], &text("OpenRoad"), &[1], &[0; 13]].concat();
    let members = [vec![members.len() as u8], members.concat(), vec![0]].concat();
    [head, members].concat()
}

/// The record as three frames.
fn stream(members: &[Vec<u8>]) -> [(u16, Vec<u8>); 3] {
    [
        (0x34B3, vec![]),
        (0x3101, record(members)),
        (0x34B4, vec![]),
    ]
}

/// 0x30FF: the character `uid` is in guild 1, as its master or without a part
/// in a siege.
fn tag(uid: u32, master: bool) -> (u16, Vec<u8>) {
    let head = [&uid.to_le_bytes()[..], &[1, 0, 0, 0], &text("OpenRoad")].concat();
    let tail = [&[0; 14][..], &[u8::from(master), 1]].concat();
    (0x30FF, [head, tail].concat())
}

/// 0x3100: the character `uid` is in no guild any more.
fn untag(uid: u32) -> (u16, Vec<u8>) {
    (0x3100, uid.to_le_bytes().to_vec())
}

/// 0x38F5 type 6 with one field: `mask` and its value.
fn change(member: u8, mask: u8, value: &[u8]) -> (u16, Vec<u8>) {
    (0x38F5, [&[6, member, 0, 0, 0, mask][..], value].concat())
}

/// 0x38F5: `member` is in the game, or not any more.
fn there(member: u8, there: bool) -> (u16, Vec<u8>) {
    change(member, 2, &[u8::from(!there)])
}
