//! What the smith and the trainer of the fortress of Jangan make for the Reds, who hold it.

use packets::agent::guild::GuildDonateRequest;
use packets::agent::siege_request::{
    ForgeCancelled, ForgeCollected, ForgeInfo, ForgeJob, ForgeOrdered, SiegeAsk, SiegeDone,
    SiegeResponse,
};

use super::applications::{answered, asks, crowd_in, joins, refused};
use super::helpers::all_hired;
use super::structures::{fortress, INSIDE};
use super::*;
use crate::features::siege::forge::{Maker, Orders};
use crate::features::siege::war::{begin, end};

const SMITH: u32 = 19501;
const TRAINER: u32 = 19502;
const BARS: u32 = 10591;
const FLAG: u32 = 10592;
const LIZARD: u32 = 19646;

/// Their rows, by what is made, for one piece: 10 gold and 4 points, done at once or after a minute.
const WARES: &str = "1\t1\t10591\t10\t4\t0\n1\t1\t10592\t10\t4\t1\n1\t1\t19646\t10\t4\t0\n";

fn refdata() -> RefData {
    let mut refdata = fortress();
    for (npc, name) in [
        (SMITH, "NPC_CH_FORTRESS_SMITH1"),
        (TRAINER, "NPC_CH_FORTRESS_TRAINER1"),
    ] {
        refdata.add_characters(&npc_row(npc, name)).unwrap();
        let there = format!("{npc}\t{INSIDE}\t952.0\t0.0\t960.0\r\n");
        refdata.add_npcs(&there).unwrap();
    }
    for (ware, kind) in [(BARS, "8"), (FLAG, "9"), (LIZARD, "2")] {
        let id = ware.to_string();
        let kinds = [(9, "3"), (10, "3"), (11, "3"), (12, kind)];
        let columns = [&[(1, id.as_str()), (57, "5")], &kinds[..]].concat();
        refdata.add_items(&row(161, &columns)).unwrap();
    }
    refdata.add_forge_wares(WARES).unwrap();
    refdata
}

/// Hero, the master of the Reds, who hold the fortress, Kiro, one of them without a post, and Zoe,
/// the master of the Blues. Hero has 100 gold and his guild 40 points.
fn reds() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast) = crowd_in(refdata());
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    founds(&mut world, hero.0, "Reds");
    founds(&mut world, zoe.0, "Blues");
    joins(&mut world, hero.0, kiro);
    assert!(give(&mut world, 1, hero.1));
    all_hired(&mut world);
    let cast = [hero, kiro, zoe].map(|who| (who.0, goes_in(&mut world, who)));
    let character = &mut world.player_mut(cast[0].1).unwrap().character;
    (character.gold, character.skill_points) = (100, 40);
    send(&mut world, cast[0].0, GuildDonateRequest { amount: 40 });
    drop_frames(&mut world, &cast);
    (world, cast)
}

fn orders(item: u32, count: u16) -> SiegeAsk {
    let fortress_id = 1;
    SiegeAsk::ForgeOrder {
        fortress_id,
        item,
        count,
    }
}

fn takes(item: u32, count: u16) -> SiegeAsk {
    let fortress_id = 1;
    SiegeAsk::ForgeCollect {
        fortress_id,
        item,
        count,
    }
}

fn done(done: SiegeDone) -> (u16, Vec<u8>) {
    answered(SiegeResponse::Done(done))
}

fn ordered(item: u32, count: u16, seconds: i64) -> ForgeOrdered {
    ForgeOrdered {
        fortress_id: 1,
        item,
        count,
        seconds,
    }
}

/// What the character has of gold, and its guild of points.
fn has(world: &World, uid: u32) -> (u64, u32) {
    let guild = world.known_guild(world.guild_of(uid).unwrap()).unwrap();
    (world.player(uid).unwrap().character.gold, guild.points)
}

/// How many pieces of an item lie in the bag of the character.
fn bag(world: &World, uid: u32, item: u32) -> Vec<u16> {
    let bag = &world.player(uid).unwrap().character.bag;
    let of_it = bag.iter().filter(|held| held.ref_id == item);
    of_it.map(|held| held.count).collect()
}

#[test]
fn an_order_is_paid_made_and_taken_in_parts() {
    let (mut world, [hero, kiro, _]) = reds();
    let told = asks(&mut world, hero.0, SMITH, orders(BARS, 7));
    let answer = done(SiegeDone::ForgeOrdered(ordered(BARS, 7, 0)));
    assert_eq!(told.last(), Some(&answer));
    assert_eq!(has(&world, hero.1), (30, 12));

    let job = ForgeJob {
        item: BARS,
        count: 7,
        finished: 1,
        seconds: 0,
    };
    let info = ForgeInfo {
        fortress_id: 1,
        job: Some(job),
    };
    let shown = asks(
        &mut world,
        kiro.0,
        SMITH,
        SiegeAsk::Forge { fortress_id: 1 },
    );
    assert_eq!(shown, [done(SiegeDone::Forge(info))]);

    // A stack holds five of them, and two are left then.
    for count in [0, 6] {
        let told = asks(&mut world, hero.0, SMITH, takes(BARS, count));
        assert_eq!(told, refused(16, 0x281B));
    }
    for (count, bags) in [(5, vec![5]), (2, vec![5, 2])] {
        let told = asks(&mut world, hero.0, SMITH, takes(BARS, count));
        let answer = done(SiegeDone::ForgeCollected(ForgeCollected {
            fortress_id: 1,
            item: BARS,
            count,
        }));
        assert_eq!(told.last(), Some(&answer));
        assert_eq!(bag(&world, hero.1, BARS), bags);
    }
    let gone = asks(&mut world, hero.0, SMITH, takes(BARS, 1));
    assert_eq!(gone, refused(16, 0x2819));
}

#[test]
fn an_order_is_refused_in_the_order_of_the_original() {
    let (mut world, [hero, kiro, zoe]) = reds();
    let mut why = |who: (SessionId, u32), ask| asks(&mut world, who.0, SMITH, ask);
    let of_fortress = |fortress_id| SiegeAsk::ForgeOrder {
        fortress_id,
        item: FLAG,
        count: 1,
    };
    // He works for the Reds alone, and nobody holds the fortress 6.
    assert_eq!(why(zoe, orders(BARS, 1)), refused(14, 3));
    assert_eq!(why(hero, of_fortress(9)), refused(14, 3));
    assert_eq!(why(hero, of_fortress(6)), refused(14, 0x2806));
    assert_eq!(why(kiro, orders(BARS, 1)), refused(14, 0x2817));
    assert_eq!(why(hero, orders(LIZARD, 1)), refused(14, 3));
    assert_eq!(why(hero, orders(FLAG, 21)), refused(14, 0x2816));
    assert_eq!(why(hero, orders(FLAG, 0)), refused(14, 0x2816));
    assert_eq!(why(hero, orders(FLAG, 11)), refused(14, 0x280F));
    assert_eq!(why(hero, takes(FLAG, 1)), refused(16, 0x2819));

    asks(&mut world, hero.0, SMITH, orders(FLAG, 2));
    let mut why = |who: (SessionId, u32), ask| asks(&mut world, who.0, SMITH, ask);
    assert_eq!(why(kiro, orders(BARS, 1)), refused(14, 0x280A));
    assert_eq!(why(hero, takes(BARS, 1)), refused(16, 3));
    assert_eq!(why(hero, takes(FLAG, 1)), refused(16, 0x281A));

    assert!(begin(&mut world, 1));
    assert_eq!(
        asks(&mut world, hero.0, SMITH, orders(BARS, 1)),
        refused(14, 0x2818)
    );
}

#[test]
fn a_post_in_the_guild_makes_it_cheaper() {
    let (mut world, [hero, kiro, _]) = reds();
    let (char_id, guild) = (
        world.player(kiro.1).unwrap().character.id,
        world.guild_of(kiro.1),
    );
    world.set_siege_post(guild.unwrap(), char_id, 0x08);
    world.player_mut(kiro.1).unwrap().character.gold = 0;
    drop_frames(&mut world, &[hero, kiro]);

    let told = asks(&mut world, kiro.0, SMITH, orders(FLAG, 1));
    assert_eq!(told, refused(14, 0x280F));
    let told = asks(&mut world, hero.0, SMITH, orders(FLAG, 2));
    let answer = done(SiegeDone::ForgeOrdered(ordered(FLAG, 2, 102)));
    assert_eq!(told.last(), Some(&answer));
    // 17 gold and 6.8 points.
    assert_eq!(has(&world, hero.1), (83, 34));
}

#[test]
fn the_trainer_has_an_order_of_his_own() {
    let (mut world, [hero, ..]) = reds();
    asks(&mut world, hero.0, SMITH, orders(FLAG, 1));
    let (fortress_id, item) = (1, LIZARD);
    let trains = SiegeAsk::TrainingOrder {
        fortress_id,
        item,
        count: 2,
    };
    let told = asks(&mut world, hero.0, TRAINER, trains);
    let answer = done(SiegeDone::TrainingOrdered(ordered(LIZARD, 2, 0)));
    assert_eq!(told.last(), Some(&answer));

    let cancels = SiegeAsk::TrainingCancel { fortress_id, item };
    let gone = ForgeCancelled { fortress_id, item };
    let told = asks(&mut world, hero.0, TRAINER, cancels);
    assert_eq!(told, [done(SiegeDone::TrainingCancelled(gone))]);
    assert_eq!(has(&world, hero.1), (70, 28));
    let orders = &world.state::<Orders>().0;
    assert!(orders.get((1, Maker::Trainer)).is_none());
    assert!(orders.get((1, Maker::Smith)).is_some());
}

#[test]
fn a_new_holder_finds_no_order() {
    let (mut world, [hero, _, zoe]) = reds();
    asks(&mut world, hero.0, SMITH, orders(FLAG, 1));
    assert!(begin(&mut world, 1000));
    assert!(end(&mut world));
    let has_order = |world: &World| world.state::<Orders>().0.get((1, Maker::Smith)).is_some();
    assert!(has_order(&world));

    // The end of the war has taken her to the town.
    let zoe = arrive(&mut world, zoe.0);
    assert!(give(&mut world, 1, zoe));
    assert!(!has_order(&world));
}
