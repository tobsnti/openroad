//! The posts that Hero, the master of the Reds, gives to Kiro and Zoe, who are members.

use packets::agent::guild::{GuildMemberChange, GuildUpdate};
use packets::agent::guild_war::{
    SiegeAuthorityUpdate, SiegeAuthorityUpdateAck, SiegeAuthorityUpdateRequest, SiegePost,
};
use packets::agent::ingame::GuildInviteRequest;

use super::*;
use crate::features::siege::war::begin;
use crate::features::testing::client::answer;

const DEPUTY: u8 = 2;
const PRODUCTION: u8 = 8;
const TRAINING: u8 = 16;

const HERO: u32 = 1;
const KIRO: u32 = 2;
const ZOE: u32 = 3;

/// Hero, Kiro and Zoe of the Reds, and Nemo, whose guild is the Blues.
fn guilds() -> (World, [(SessionId, u32); 4]) {
    let cast = ["Hero", "Kiro", "Zoe", "Nemo"].map(|name| rich(name, 970.0));
    let (mut world, entered) = shard(refdata(), |_| {}, cast.into());
    let cast: [(SessionId, u32); 4] = entered.try_into().expect("four came in");
    founds(&mut world, cast[0].0, "Reds");
    founds(&mut world, cast[3].0, "Blues");
    for (member, unique_id) in &cast[1..3] {
        let unique_id = *unique_id;
        send(&mut world, cast[0].0, GuildInviteRequest { unique_id });
        answer(&mut world, *member, &[1, 1]);
    }
    drop_frames(&mut world, &cast);
    (world, cast)
}

/// `session` gives the character `char_id` this post, and what its client is told then.
fn gives(
    world: &mut World,
    session: SessionId,
    char_id: u32,
    authority: u8,
) -> Vec<(u16, Vec<u8>)> {
    let request = SiegeAuthorityUpdateRequest { char_id, authority };
    send(world, session, request);
    frames(world, session)
}

fn answered(outcome: Result<SiegePost, u16>) -> (u16, Vec<u8>) {
    let answer = SiegeAuthorityUpdateAck::of(outcome);
    wire(Packet::SiegeAuthorityUpdateAck(answer))
}

/// That Kiro has this post now, as the guild hears it and as whoever sees him does.
fn kiro_has(authority: u8) -> [(u16, Vec<u8>); 2] {
    let change = GuildUpdate::Member {
        member_id: KIRO,
        change: GuildMemberChange::post(authority),
    };
    let shown = SiegeAuthorityUpdate {
        guild_id: 1,
        name: "Kiro".to_owned(),
        authority,
    };
    [
        wire(Packet::GuildUpdate(change)),
        wire(Packet::SiegeAuthorityUpdate(shown)),
    ]
}

#[test]
fn the_master_gives_a_member_a_post_and_takes_it_away() {
    let (mut world, [(hero, _), (kiro, _), _, (nemo, _)]) = guilds();
    for authority in [DEPUTY, 0] {
        let post = SiegePost {
            guild_id: 1,
            char_id: KIRO,
            authority,
        };
        let [guild, all] = kiro_has(authority);
        let told = gives(&mut world, hero, KIRO, authority);
        assert_eq!(told, [answered(Ok(post)), guild.clone(), all.clone()]);
        assert_eq!(frames(&mut world, kiro), [guild, all.clone()]);
        assert_eq!(frames(&mut world, nemo), [all]);
    }
}

#[test]
fn why_a_member_gets_no_post() {
    let (mut world, [(hero, hero_uid), (kiro, _), ..]) = guilds();
    give(&mut world, 1, hero_uid);
    gives(&mut world, hero, ZOE, PRODUCTION);
    let refusals = [
        (kiro, ZOE, DEPUTY, 0x4C1E),
        (hero, 9, DEPUTY, 3),
        (hero, KIRO, 64, 2),
        (hero, KIRO, 0, 0x4C5C),
        (hero, KIRO, 1, 0x4C58),
        (hero, HERO, 0, 0x4C58),
        (hero, ZOE, DEPUTY, 0x4C5A),
        (hero, KIRO, PRODUCTION, 0x4C59),
    ];
    for (session, char_id, post, code) in refusals {
        world.take_frames(session);
        let told = gives(&mut world, session, char_id, post);
        assert_eq!(told, [answered(Err(code))], "{char_id} {post}");
    }
    assert!(begin(&mut world, 60));
    world.take_frames(hero);
    let told = gives(&mut world, hero, KIRO, DEPUTY);
    assert_eq!(told, [answered(Err(0x4C5D))]);
}

/// The guild of Nemo takes the fortress. A deputy stays one.
#[test]
fn a_guild_has_administrators_as_long_as_it_holds_a_fortress() {
    let (mut world, cast) = guilds();
    let [(hero, hero_uid), (kiro, _), _, (_, nemo_uid)] = cast;
    let refused = [answered(Err(0x4C5B))];
    assert_eq!(gives(&mut world, hero, KIRO, TRAINING), refused);
    give(&mut world, 1, hero_uid);
    gives(&mut world, hero, KIRO, TRAINING);
    gives(&mut world, hero, ZOE, DEPUTY);
    world.take_frames(kiro);
    give(&mut world, 1, nemo_uid);
    let mut told = frames(&mut world, kiro);
    told.retain(|(opcode, _)| *opcode != 0x385F);
    assert_eq!(told, kiro_has(0));
    assert_eq!(posts(&world), [1, 0, DEPUTY]);
}

/// The posts of the Reds.
fn posts(world: &World) -> Vec<u8> {
    let reds = world.known_guild(1).expect("the Reds are a guild");
    reds.members.iter().map(|m| m.fortress_position).collect()
}

#[test]
fn a_post_stays_when_the_server_starts_again() {
    let (mut world, [(hero, _), ..]) = guilds();
    gives(&mut world, hero, KIRO, DEPUTY);
    world.step();
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(posts(&world), [1, DEPUTY, 0]);
}
