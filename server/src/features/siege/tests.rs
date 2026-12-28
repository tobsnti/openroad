//! Who hears of the holders of the fortresses, with two characters by the NPC for guilds.

use packets::agent::guild::{GuildCreateRequest, GuildDisbandRequest};
use packets::Packet;

use super::*;
use crate::features::testing::client::{drop_frames, select};
use crate::features::testing::{character, enter, frames, npc, npc_row, on_store, send, shard};
use crate::features::testing::{teleport, wire};
use crate::refdata::RefData;
use crate::store::Character;

/// The general of Jangan, who is there for guilds.
const GENERAL: u32 = 2021;

/// The fortresses of Jangan and of the bandits.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let general = npc_row(GENERAL, "NPC_CH_GENARAL_SP");
    refdata.add_characters(&general).unwrap();
    let there = "2021\t25000\t990.0\t0.0\t1419.0\r\n";
    refdata.add_npcs(there).unwrap();
    let zeros = "\t0".repeat(8);
    let row = |id, name| format!("1\t{id}\tFORTRESS_{name}\t?\tSN\tGATE_CH{zeros}\r\n");
    let rows = [row(1, "JANGAN"), row(6, "BIJEOKDAN")].concat();
    refdata.add_fortresses(&rows).unwrap();
    refdata
}

/// Hero, who has founded the guild Reds, and Kiro, who is in none.
fn town() -> (World, [(SessionId, u32); 2]) {
    let rich = |name, x| Character {
        level: 20,
        max_level: 20,
        gold: 600_000,
        ..character(name, x, 1419.0)
    };
    let cast = vec![rich("Hero", 969.0), rich("Kiro", 975.0)];
    let (mut world, entered) = shard(refdata(), |_| {}, cast);
    let cast: [(SessionId, u32); 2] = entered.try_into().expect("two came in");
    let hero = cast[0].0;
    let npc_unique_id = npc(&world, GENERAL);
    select(&mut world, hero, npc_unique_id);
    let name = "Reds".to_owned();
    let founds = GuildCreateRequest {
        npc_unique_id,
        name,
    };
    send(&mut world, hero, founds);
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
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), [list(true, 0)]);
}

/// That a guild can be disbanded while it holds a fortress is ours: the original refuses it.
#[test]
fn a_guild_that_is_no_more_holds_nothing() {
    let (mut world, [(hero, hero_uid), (kiro, _)]) = town();
    give(&mut world, 1, hero_uid);
    let npc_unique_id = npc(&world, GENERAL);
    send(&mut world, hero, GuildDisbandRequest { npc_unique_id });
    world.take_frames(kiro);
    teleport(&mut world, kiro, 975.0, 1419.0);
    assert_eq!(told(&mut world, kiro), [list(false, 0)]);
}
