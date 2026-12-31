//! Who works in the fortress of Jangan for the Reds, who hold it: nobody, until Hero, their master,
//! hires them.

use packets::agent::guild::GuildDonateRequest;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::applications::{answered, asks, crowd_in, joins, refused};
use super::structures::{fortress, INSIDE};
use super::*;
use crate::features::siege::helpers::{Helpers, Hired};
use crate::features::siege::war::{begin, end};

/// The manager in the fortress. The one of the other tests stands in the town.
const INNER_MANAGER: u32 = 19503;
const SMITH: u32 = 19501;
const TRAINER: u32 = 19502;

const NOTHING: [u8; 0] = [];

fn refdata() -> RefData {
    let mut refdata = fortress();
    for (npc, name) in [
        (INNER_MANAGER, "NPC_CH_FORTRESS_MANAGER2"),
        (SMITH, "NPC_CH_FORTRESS_SMITH1"),
        (TRAINER, "NPC_CH_FORTRESS_TRAINER1"),
    ] {
        refdata.add_characters(&npc_row(npc, name)).unwrap();
        let there = format!("{npc}\t{INSIDE}\t952.0\t0.0\t960.0\r\n");
        refdata.add_npcs(&there).unwrap();
    }
    refdata
}

/// The Reds have hired everybody.
pub(super) fn all_hired(world: &mut World) {
    world.state_mut::<Helpers>().0.insert(1, Hired(7));
}

fn hired(world: &World) -> Option<u8> {
    let hired = world.state::<Helpers>().0.get(1);
    hired.map(|hired| hired.0)
}

/// Hero, Kiro, one of the Reds, and Zoe, the master of the Blues. Hero has the gold for two
/// helpers, and the Reds have the points.
fn reds() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast) = crowd_in(refdata());
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    founds(&mut world, hero.0, "Reds");
    founds(&mut world, zoe.0, "Blues");
    joins(&mut world, hero.0, kiro);
    assert!(give(&mut world, 1, hero.1));
    let cast = [hero, kiro, zoe].map(|who| (who.0, goes_in(&mut world, who)));
    let character = &mut world.player_mut(cast[0].1).unwrap().character;
    (character.gold, character.skill_points) = (60_000, 6_000);
    send(&mut world, cast[0].0, GuildDonateRequest { amount: 6_000 });
    drop_frames(&mut world, &cast);
    (world, cast)
}

fn hires(hired: u8) -> SiegeAsk {
    let fortress_id = 1;
    SiegeAsk::HireHelpers { fortress_id, hired }
}

/// The options that an NPC shows somebody who selects it.
fn shown(world: &mut World, session: SessionId, ref_id: u32) -> Vec<u8> {
    let target = npc(world, ref_id);
    world.take_frames(session);
    select(world, session, target);
    let (_, answer) = frames(world, session).remove(0);
    answer[7..7 + usize::from(answer[6])].to_vec()
}

#[test]
fn a_helper_works_for_the_guild_that_has_hired_him() {
    let (mut world, [hero, kiro, zoe]) = reds();
    let order = SiegeAsk::Forge { fortress_id: 1 };
    assert_eq!(shown(&mut world, hero.0, SMITH), NOTHING);
    let refusal = asks(&mut world, hero.0, SMITH, order);
    assert_eq!(refusal, refused(13, 3));

    let told_first = asks(&mut world, hero.0, INNER_MANAGER, hires(2));
    let done = answered(SiegeResponse::Done(SiegeDone::HelpersHired { hired: 2 }));
    let news = update(SiegeUpdate::Helpers {
        fortress_id: 1,
        hired: 2,
    });
    assert_eq!(told_first[told_first.len() - 2..], [done, news.clone()]);
    assert_eq!(told(&mut world, kiro.0), [news]);
    assert_eq!(told(&mut world, zoe.0), []);
    assert_eq!(world.player(hero.1).unwrap().character.gold, 30_000);
    let guild = world.known_guild(world.guild_of(hero.1).unwrap());
    assert_eq!(guild.unwrap().points, 3_000);

    for who in [hero, kiro] {
        assert_eq!(shown(&mut world, who.0, SMITH), [0x04, 0x1A]);
        assert_eq!(shown(&mut world, who.0, TRAINER), NOTHING);
        assert_eq!(shown(&mut world, who.0, INNER_MANAGER), [0x17]);
    }
    for npc in [SMITH, INNER_MANAGER] {
        assert_eq!(shown(&mut world, zoe.0, npc), NOTHING);
    }
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5]. Kiro asks first, and then Hero, the master of his guild.
#[test]
fn helpers_are_refused_for_the_first_thing_that_is_wrong() {
    let (mut world, [hero, kiro, _]) = reds();
    let elsewhere = SiegeAsk::HireHelpers {
        fortress_id: 3,
        hired: 2,
    };
    let why =
        |world: &mut World, who: (SessionId, u32), ask| asks(world, who.0, INNER_MANAGER, ask);
    assert!(begin(&mut world, 1000));
    let told = why(&mut world, kiro, elsewhere.clone());
    assert_eq!(told, refused(4, 0x2818));
    assert!(end(&mut world));
    assert_eq!(why(&mut world, kiro, elsewhere), refused(4, 3));
    assert_eq!(why(&mut world, kiro, hires(2)), refused(4, 0x2807));
    for nobody in [0, 8] {
        assert_eq!(why(&mut world, hero, hires(nobody)), refused(4, 3));
    }
    why(&mut world, hero, hires(2));
    assert_eq!(why(&mut world, hero, hires(3)), refused(4, 0x2809));
    let gold = |world: &mut World, gold| {
        world.player_mut(hero.1).unwrap().character.gold = gold;
    };
    gold(&mut world, 29_999);
    assert_eq!(why(&mut world, hero, hires(1)), refused(4, 0x280F));
    gold(&mut world, 60_000);
    why(&mut world, hero, hires(1));
    assert_eq!(why(&mut world, hero, hires(4)), refused(4, 0x280E));
    assert_eq!(hired(&world), Some(3));
}

#[test]
fn helpers_stay_through_a_war_that_the_guild_wins() {
    let (mut world, [hero, _, zoe]) = reds();
    asks(&mut world, hero.0, INNER_MANAGER, hires(4));
    assert!(begin(&mut world, 1000));
    assert!(end(&mut world));
    let shows = SiegeAsk::Helpers { fortress_id: 1 };
    let told = asks(&mut world, hero.0, INNER_MANAGER, shows);
    let its = SiegeDone::Helpers { hired: 4 };
    assert_eq!(told, [answered(SiegeResponse::Done(its))]);

    // The end of the war has taken her to the town.
    let zoe = arrive(&mut world, zoe.0);
    assert!(give(&mut world, 1, zoe));
    assert_eq!(hired(&world), None);
}

#[test]
fn helpers_outlast_the_server() {
    let (mut world, [hero, ..]) = reds();
    asks(&mut world, hero.0, INNER_MANAGER, hires(2));
    world.step();
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(hired(&world), Some(2));
}
