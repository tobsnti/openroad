//! Who hears of the holders of the fortresses, with two characters by the NPC for guilds.

mod applications;
mod blessing;
mod bound;
mod build;
mod cave;
mod deeds;
mod flags;
mod forge;
mod greeting;
mod guards;
mod helpers;
mod officers;
mod portal;
mod ranks;
mod reward;
mod rise;
mod structures;
mod taxes;
mod tools;
mod upgrade;
mod war;
mod winch;

use packets::agent::guild::GuildCreateRequest;
use packets::Packet;

use super::applications::apply;
use super::{defends, give, FortressStatus, SessionId, SiegeUpdate, World};
use crate::features::testing::client::{drop_frames, select};
use crate::features::testing::fight::armed;
use crate::features::testing::{arrive, row, teleport, wire};
use crate::features::testing::{character, enter, frames, npc, npc_row, on_store, send, shard};
use crate::features::travel::api::start_teleport;
use crate::refdata::RefData;
use crate::store::{Character, Position};

/// The general of Jangan, who is there for guilds.
const GENERAL: u32 = 2021;
/// The official of its fortress. The one of the bandits' is not in this world.
const OFFICIAL: u32 = 19498;
/// The manager of its fortress.
const MANAGER: u32 = 19499;

/// The fortresses of Jangan and of the bandits, each with places for four.
fn refdata() -> RefData {
    town_data(RefData::default())
}

fn town_data(mut refdata: RefData) -> RefData {
    let of_jangan = "NPC_CH_FORTRESS_OFFICIAL";
    for (npc, name) in [
        (GENERAL, "NPC_CH_GENARAL_SP"),
        (OFFICIAL, of_jangan),
        (MANAGER, "NPC_CH_FORTRESS_MANAGER1"),
    ] {
        refdata.add_characters(&npc_row(npc, name)).unwrap();
        let there = format!("{npc}\t25000\t990.0\t0.0\t1419.0\r\n");
        refdata.add_npcs(&there).unwrap();
    }
    let rest = "0\t4\t30\t25\t63\t1000000\t0";
    let row = |id, name, official| {
        format!("1\t{id}\tFORTRESS_{name}\t?\tSN\tGATE_CH\t{rest}\t{official}\r\n")
    };
    let rows = [row(1, "JANGAN", of_jangan), row(6, "BIJEOKDAN", "0")].concat();
    refdata.add_fortresses(&rows).unwrap();
    refdata
}

/// Who can found a guild.
fn rich(name: &str, x: f32) -> Character {
    Character {
        level: 20,
        max_level: 20,
        gold: 600_000,
        ..character(name, x, 1419.0)
    }
}

/// The character of `session`, by the general, founds the guild `name`.
fn founds(world: &mut World, session: SessionId, name: &str) {
    let npc_unique_id = npc(world, GENERAL);
    select(world, session, npc_unique_id);
    let name = name.to_owned();
    let founds = GuildCreateRequest {
        npc_unique_id,
        name,
    };
    send(world, session, founds);
}

/// Hero, Kiro and Zoe, whose guilds are the Reds, the Blues and the Greens, and Nemo, who is in
/// none, in the fortress of Jangan by its things. The Reds hold it, and the others have applied
/// for the war for it.
fn siege() -> (World, [(SessionId, u32); 4]) {
    siege_in(structures::fortress())
}

fn siege_in(refdata: RefData) -> (World, [(SessionId, u32); 4]) {
    let cast = ["Hero", "Kiro", "Zoe", "Nemo"].map(|name| armed(rich(name, 980.0)));
    let (mut world, entered) = shard(refdata, |_| {}, cast.into());
    let cast: [(SessionId, u32); 4] = entered.try_into().expect("four came in");
    for ((session, _), guild) in cast.iter().zip(["Reds", "Blues", "Greens"]) {
        founds(&mut world, *session, guild);
    }
    assert!(give(&mut world, 1, cast[0].1));
    for (_, uid) in &cast[1..3] {
        assert!(apply(&mut world, 1, *uid));
    }
    let cast = cast.map(|who| (who.0, goes_in(&mut world, who)));
    drop_frames(&mut world, &cast);
    (world, cast)
}

/// The character comes to the things of the fortress; its new unique id.
fn goes_in(world: &mut World, (session, uid): (SessionId, u32)) -> u32 {
    assert!(start_teleport(world, uid, structures::inside(952.0)));
    arrive(world, session)
}

/// Hero, who has founded the guild Reds, and Kiro, who is in none.
fn town() -> (World, [(SessionId, u32); 2]) {
    let cast = vec![rich("Hero", 969.0), rich("Kiro", 975.0)];
    let (mut world, entered) = shard(refdata(), |_| {}, cast);
    let cast: [(SessionId, u32); 2] = entered.try_into().expect("two came in");
    founds(&mut world, cast[0].0, "Reds");
    assert!(world.guild_of(cast[0].1).is_some());
    drop_frames(&mut world, &cast);
    (world, cast)
}

/// What `session` was told of the fortresses since the last time.
fn told(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut frames = frames(world, session);
    frames.retain(|(opcode, _)| *opcode == 0x385F);
    frames
}

fn update(update: SiegeUpdate) -> (u16, Vec<u8>) {
    wire(Packet::SiegeUpdate(update))
}

/// All fortresses, that of Jangan held by Hero's guild if `held`, as somebody hears whose guild
/// holds `own_fortress`.
fn list(held: bool, own_fortress: u32) -> (u16, Vec<u8>) {
    let nobodys = |fortress_id| FortressStatus {
        fortress_id,
        ..FortressStatus::default()
    };
    let reds = FortressStatus {
        guild: "Reds".to_owned(),
        guild_id: 1,
        master: "Hero".to_owned(),
        ..nobodys(1)
    };
    let jangan = if held { reds } else { nobodys(1) };
    update(SiegeUpdate::Fortresses {
        fortresses: vec![jangan, nobodys(6)],
        phases: 0,
        own_fortress,
    })
}

#[test]
fn everybody_hears_which_guild_takes_a_fortress() {
    let (mut world, [(hero, hero_uid), (kiro, _)]) = town();
    assert!(give(&mut world, 1, hero_uid));
    let taken = update(SiegeUpdate::Taken {
        fortress_id: 1,
        guild: "Reds".to_owned(),
        master: "Hero".to_owned(),
        greeting: String::new(),
        guild_id: 1,
        crest: 0,
        union_id: 0,
        union_crest: 0,
    });
    assert_eq!(told(&mut world, hero), [taken.clone()]);
    assert_eq!(told(&mut world, kiro), [taken]);
}

/// Kiro is in no guild, and there is no fortress 3 here.
#[test]
fn only_a_guild_takes_a_fortress_and_only_one_that_there_is() {
    let (mut world, [(hero, hero_uid), (_, kiro_uid)]) = town();
    assert!(!give(&mut world, 1, kiro_uid));
    assert!(!give(&mut world, 3, hero_uid));
    assert_eq!(told(&mut world, hero), []);
}

#[test]
fn who_comes_into_the_world_hears_who_holds_the_fortresses() {
    let (mut world, [(hero, hero_uid), (kiro, _)]) = town();
    teleport(&mut world, kiro, 975.0, 1419.0);
    assert_eq!(told(&mut world, kiro), [list(false, 0)]);
    give(&mut world, 1, hero_uid);
    world.take_frames(hero);
    teleport(&mut world, hero, 969.0, 1419.0);
    assert_eq!(told(&mut world, hero), [list(true, 1)]);
}

#[test]
fn a_fortress_stays_with_its_guild_when_the_server_starts_again() {
    let (mut world, [(_, hero_uid), _]) = town();
    give(&mut world, 1, hero_uid);
    world.step();
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), [list(true, 0)]);
}

/// Its master cannot disband it, but is gone for good.
#[test]
fn a_guild_that_is_no_more_holds_nothing() {
    let (mut world, [(_, hero_uid), (kiro, _)]) = town();
    give(&mut world, 1, hero_uid);
    let hero = world.player(hero_uid).unwrap().character.clone();
    world.erased(&hero);
    world.take_frames(kiro);
    teleport(&mut world, kiro, 975.0, 1419.0);
    assert_eq!(told(&mut world, kiro), [list(false, 0)]);
}
