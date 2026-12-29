//! Academies in-process: a founder and two who may join, by a keeper of a warehouse, and
//! what their clients send and get.

mod apply;
mod board;
mod founding;
mod graduate;
mod honor;
mod invite;
mod leave;
mod notice;
mod presence;
mod savings;
mod spend;
mod stored;

use packets::agent::academy::{
    AcademyCreationRequest, AcademyDisbandRequest, AcademyExpelRequest, ACADEMY_APPRENTICE,
    ACADEMY_GUARDIAN,
};
use packets::agent::ingame::AcademyInviteRequest;

use super::penalty::{Barred, Penalties, DAY};
use super::roster::{self, academy, academy_mut, Academies, Member};
use crate::clock::{civil_time, unix_now};
use crate::features::testing::client::{answer, drop_frames, gold, refusal, select, text};
use crate::features::testing::{self, character, npc_row, on_store, send, shard};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Character;
use crate::world::{SessionId, World};

/// A keeper of the warehouse of Jangan by the characters.
const NPCPOS: &str = "2013\t25000\t990.0\t0.0\t1419.0\r\n";

/// The characters by their ids in the store, from 1 on: the name, the level, the role in an
/// academy, and where they stand.
const CAST: [(&str, u8, u8, i16); 3] = [
    ("Hero", 60, 0, 969),
    ("Kiro", 20, 2, 975),
    ("Rin", 45, 1, 980),
];

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&npc_row(2013, "NPC_CH_WAREHOUSE_M"))
        .unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    spend::add_store(&mut refdata);
    refdata
}

/// The [`CAST`] with 600000 gold each. All see each other and the keeper, whose unique id is
/// the last value.
fn town() -> (World, [(SessionId, u32); 3], u32) {
    town_with(|_| {})
}

/// [`town`] with what `extra` registers.
fn town_with(extra: fn(&mut Registrar)) -> (World, [(SessionId, u32); 3], u32) {
    let rich = |(name, level, _, x): (&str, u8, u8, i16)| Character {
        level,
        max_level: level,
        gold: 600_000,
        ..character(name, x.into(), 1419.0)
    };
    let (world, entered) = shard(refdata(), extra, Vec::from(CAST.map(rich)));
    let keeper = keeper(&world);
    (world, entered.try_into().expect("three came in"), keeper)
}

fn keeper(world: &World) -> u32 {
    world.npcs().next().unwrap().0
}

/// 0x7470 from `session`: found an academy at `npc`. The original client only selects the
/// NPC before [F OpenVSRO, e404152d5].
fn found(world: &mut World, session: SessionId, npc: u32) {
    send(
        world,
        session,
        AcademyCreationRequest { npc_unique_id: npc },
    );
}

/// 0x7471 from `session`: end its academy.
fn disband(world: &mut World, session: SessionId) {
    send(world, session, AcademyDisbandRequest);
}

/// 0x7472 from `session`: ask `target` into the academy.
fn invite(world: &mut World, session: SessionId, target: u32) {
    send(world, session, AcademyInviteRequest { unique_id: target });
}

/// 0x7473 from `session`: throw `name` out.
fn expel(world: &mut World, session: SessionId, name: &str) {
    let member_name = name.to_owned();
    send(world, session, AcademyExpelRequest { member_name });
}

/// [`town`], where Hero has founded academy 1. What the clients were sent of it is dropped.
fn alone() -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = town();
    select(&mut world, cast[0].0, npc);
    found(&mut world, cast[0].0, npc);
    drop_frames(&mut world, &cast);
    (world, cast, npc)
}

/// [`two`] with Rin as a guardian. The first day of both members is over.
fn three() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast, _) = two();
    comes(&mut world, cast[0].0, cast[2]);
    days_go_by(&mut world, 1);
    drop_frames(&mut world, &cast);
    (world, cast)
}

/// [`alone`] with Kiro as an apprentice.
fn two() -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = alone();
    comes(&mut world, cast[0].0, cast[1]);
    drop_frames(&mut world, &cast);
    (world, cast, npc)
}

/// The character `who` says yes to the leader.
fn comes(world: &mut World, leader: SessionId, who: (SessionId, u32)) {
    invite(world, leader, who.1);
    answer(world, who.0, &[1, 1]);
}

/// Members with the role `role` come in, until there are `room`.
fn fill(world: &mut World, role: u8, room: usize) {
    let members = &mut academy_mut(world, 1).members;
    let there = members.iter().filter(|m| m.role == role).count();
    let leader = members[0].clone();
    members.extend((there..room).map(|n| Member {
        character: 100 * u32::from(role) + n as u32,
        role,
        ..leader.clone()
    }));
}

/// The academy and its members are there for `days` days more.
fn days_go_by(world: &mut World, days: u64) {
    let academy = academy_mut(world, 1);
    academy.founded -= days * DAY;
    for member in &mut academy.members {
        member.joined -= days * DAY;
    }
}

/// For how many days, the last one begun, the character with the id `id` may not do `what`.
fn days_left(world: &World, id: u32, what: Barred) -> u64 {
    let penalty = world.state::<Penalties>().0.get(id);
    let ends = penalty.map_or(0, |penalty| penalty.ends[what as usize]);
    ends.saturating_sub(unix_now()).div_ceil(DAY)
}

/// The next server, after this one ended without a logout.
fn restart(mut world: World) -> World {
    on_store(world.take_store(), refdata(), |_| {})
}

/// The frames about gold, goods, EXP and academies `session` was sent. Others are dropped.
fn told(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = testing::frames(world, session);
    let ours = [
        0x304E, 0x3056, 0x3080, 0x3C80, 0x3C81, 0x3C82, 0x3C86, 0x3C87, 0x747E, 0xB034, 0xB470,
        0xB471, 0xB472, 0xB473, 0xB474, 0xB475, 0xB476, 0xB477, 0xB47E, 0xB483,
    ];
    frames.retain(|(opcode, _)| ours.contains(opcode));
    frames
}

/// When something was, as the records have it.
fn date(unix_seconds: u64) -> Vec<u8> {
    let parts = civil_time(unix_seconds).map(|part| (part as u16).to_le_bytes());
    [&parts.concat()[..], &[0; 4]].concat()
}

/// The town at `x`: the world 1 and its layer 1, the region, and the coordinates.
fn place(x: i16) -> Vec<u8> {
    let at = [x, 0, 1419].map(i16::to_le_bytes).concat();
    [&[1, 0, 1, 0][..], &25000u16.to_le_bytes(), &at].concat()
}

/// How a member is in a record.
#[derive(Clone, Copy, PartialEq)]
enum Seen {
    /// In the game, and in the academy too, as all know.
    There,
    /// In the game, which the members are not told yet.
    Coming,
    /// Not in the game since the server started, or not known to be.
    Away,
}

/// The record of the character with the id `id` as a member of academy 1.
fn as_member(world: &World, id: u8, seen: Seen) -> Vec<u8> {
    let (name, level, role, x) = CAST[usize::from(id) - 1];
    let mut members = academy(world, 1).members.iter();
    let member = members.find(|m| m.character == u32::from(id));
    let joined = date(member.expect("it is a member").joined);
    let head = [&[1, 0, 0, 0, id, 0, 0, 0][..], &1907u32.to_le_bytes()].concat();
    let since = [&[role, level][..], &joined, &[level, level, 0, 0, 0, 0]].concat();
    let (at, shown) = match seen {
        Seen::Away => (vec![0; 12], text("")),
        _ => (place(x), text(name)),
    };
    let offline = [u8::from(seen != Seen::There)];
    [&head[..], &text(name), &since, &offline, &at, &shown].concat()
}

/// The record of academy 1 without a notice and a rank, and with these members.
fn record(world: &World, members: &[Vec<u8>]) -> Vec<u8> {
    let founded = date(academy(world, 1).founded);
    let head = [&[1, 0, 0, 0][..], &founded, &[5, 0, 0, 0, 0]].concat();
    [&head[..], &[members.len() as u8], &members.concat()].concat()
}

/// 0x3C80: what of the kind `kind` happened.
fn update(kind: u8, rest: &[u8]) -> (u16, Vec<u8>) {
    (0x3C80, [&[kind], rest].concat())
}

/// 0x3C80 type 3: `member` is gone, for `reason`.
fn gone(member: u8, reason: u8) -> (u16, Vec<u8>) {
    update(3, &[member, 0, 0, 0, reason])
}

/// 0x3C80 type 5 with one field of `member`: `what` and its value.
fn change(member: u8, what: u8, value: u8) -> (u16, Vec<u8>) {
    update(5, &[member, 0, 0, 0, what, value])
}

/// 0x3C80 type 5 with the honor points of `member`.
fn honor(member: u8, points: u8) -> (u16, Vec<u8>) {
    update(5, &[member, 0, 0, 0, 3, points, 0, 0, 0])
}

/// 0x3C80: `member` is in the game, or not any more.
fn there(member: u8, there: bool) -> (u16, Vec<u8>) {
    change(member, 1, u8::from(!there))
}

/// 0x3C80 type 13: `member`, with `name` over its head, is at `x`.
fn moved(member: u8, name: &str, x: i16) -> (u16, Vec<u8>) {
    update(
        13,
        &[&[member, 0, 0, 0][..], &text(name), &place(x)].concat(),
    )
}
