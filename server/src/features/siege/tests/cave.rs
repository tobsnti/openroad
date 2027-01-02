//! The cave of the fortress of Jangan. The Reds hold it: Hero is their master, and Kiro is one of
//! them. The Blues of Zoe are in their union, the Greens of Nemo are not, and Ada has no guild.

use packets::agent::guild::GuildDonateRequest;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::applications::{allies, answered, asks, crowd_in, joins, refused, rises};
use super::*;
use crate::features::siege::calendar::set_plan;
use crate::features::siege::cave::{Cave, Caves};
use crate::features::siege::war::{begin, end};
use crate::features::testing::steps;
use crate::features::travel::api::open;
use crate::gameworld::{Entry, GameWorld};
use crate::layer::Layer;
use crate::tick::STEPS_PER_SECOND;

pub(super) type Who = (SessionId, u32);

const EXIT: u32 = 1900;

const SHOW: SiegeAsk = SiegeAsk::Cave { fortress_id: 1 };
const OPEN: SiegeAsk = SiegeAsk::OpenCave { fortress_id: 1 };
const ENTER: SiegeAsk = SiegeAsk::EnterCave { fortress_id: 1 };
const LEAVE: SiegeAsk = SiegeAsk::LeaveCave { fortress_id: 1 };

/// The prices and the two openings a day are those of the user's data. The way out stands where
/// one comes in, and there is one copy at a time, for a minute and a half.
fn refdata() -> RefData {
    let mut refdata = super::refdata();
    let exit = npc_row(EXIT, "NPC_SIEGE_DUNGEON_TELEPORT");
    refdata.add_characters(&exit).unwrap();
    let there = format!("{EXIT}\t25000\t400.0\t0.0\t400.0\r\n");
    refdata.add_npcs(&there).unwrap();
    let exit = refdata.nests.pop().expect("it was just added");
    let entry = Entry {
        least_level: 20,
        ..Entry::default()
    };
    let world = GameWorld {
        copies: 1,
        players: 3,
        lasts: 90_000,
        lasts_empty: 90_000,
        start: Some(exit.position),
        entry,
        nests: vec![exit],
        ..GameWorld::default()
    };
    refdata.worlds.insert(61, world);
    let prices = "1\t1\t61\t2\t600000\t3000\r\n";
    refdata.add_fortress_caves(prices).unwrap();
    refdata
}

fn cast() -> (World, [Who; 5]) {
    cast_in(refdata())
}

/// Everybody has 600,000 gold, the Reds have 3,000 points and the Blues none: what the cave costs
/// once.
pub(super) fn cast_in(refdata: RefData) -> (World, [Who; 5]) {
    let (mut world, cast) = crowd_in(refdata);
    let cast: [Who; 5] = cast[..5].try_into().expect("eight came in");
    let [hero, kiro, zoe, nemo, _] = cast;
    for (who, guild) in [(hero, "Reds"), (zoe, "Blues"), (nemo, "Greens")] {
        founds(&mut world, who.0, guild);
        rises(&mut world, who);
    }
    joins(&mut world, hero.0, kiro);
    allies(&mut world, hero.0, zoe);
    assert!(give(&mut world, 1, hero.1));
    for (_, uid) in cast {
        world.player_mut(uid).unwrap().character.gold = 600_000;
    }
    donates(&mut world, hero);
    drop_frames(&mut world, &cast);
    (world, cast)
}

/// The master gives his guild 3,000 points.
pub(super) fn donates(world: &mut World, (session, uid): Who) {
    let character = &mut world.player_mut(uid).unwrap().character;
    character.skill_points = 3_000;
    send(world, session, GuildDonateRequest { amount: 3_000 });
}

pub(super) fn points(world: &World, uid: u32) -> u32 {
    let guild = world.guild_of(uid).expect("it is in one");
    world.known_guild(guild).unwrap().points
}

/// `who` goes in; its new unique id there.
fn enters(world: &mut World, who: Who) -> u32 {
    asks(world, who.0, MANAGER, ENTER);
    let uid = arrive(world, who.0);
    let position = world.player(uid).unwrap().character.position;
    assert_eq!(position.layer, Layer::copy(61, 1));
    uid
}

fn shows(created: u8, counter: Option<u8>, entry: u8) -> [(u16, Vec<u8>); 1] {
    let cave = SiegeDone::Cave {
        created,
        open: counter.is_some().into(),
        counter,
        entry,
    };
    [answered(SiegeResponse::Done(cave))]
}

fn state(world: &mut World) -> &mut Cave {
    let caves = &mut world.state_mut::<Caves>().0;
    caves.get_mut(1).expect("it was open before")
}

/// Longer than the cave is there.
fn passes(world: &mut World) {
    steps(world, 92 * STEPS_PER_SECOND);
}

#[test]
fn the_guild_of_a_fortress_opens_its_cave_twice_a_day() {
    let (mut world, [hero, kiro, zoe, nemo, _]) = cast();
    assert_eq!(asks(&mut world, hero.0, MANAGER, SHOW), shows(0, None, 0));
    for created in [1, 2] {
        let opened = update(SiegeUpdate::CaveOpened);
        let done = answered(SiegeResponse::Done(SiegeDone::CaveOpened));
        let told_first = asks(&mut world, hero.0, MANAGER, OPEN);
        assert_eq!(told_first, [done, opened.clone()]);
        for ally in [kiro, zoe] {
            assert_eq!(told(&mut world, ally.0), [opened.clone()]);
            let shown = asks(&mut world, ally.0, MANAGER, SHOW);
            assert_eq!(shown, shows(created, Some(0), 0));
        }
        let again = asks(&mut world, hero.0, MANAGER, OPEN);
        assert_eq!(again, refused(30, 0x2844));

        passes(&mut world);
        let closed = update(SiegeUpdate::CaveClosed);
        for who in [hero, kiro, zoe] {
            assert_eq!(told(&mut world, who.0), [closed.clone()]);
        }
        let shown = asks(&mut world, hero.0, MANAGER, SHOW);
        assert_eq!(shown, shows(created, None, 0));
    }
    assert_eq!(told(&mut world, nemo.0), []);
    let third = asks(&mut world, hero.0, MANAGER, OPEN);
    assert_eq!(third, refused(30, 0x2843));

    state(&mut world).day -= 1;
    assert_eq!(asks(&mut world, hero.0, MANAGER, SHOW), shows(0, None, 0));
    asks(&mut world, hero.0, MANAGER, OPEN);
    let shown = asks(&mut world, hero.0, MANAGER, SHOW);
    assert_eq!(shown, shows(1, Some(0), 0));
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5].
#[test]
fn a_cave_is_not_opened_for_the_first_thing_that_is_wrong() {
    let (mut world, [hero, kiro, zoe, _, ada]) = cast();
    assert!(give(&mut world, 6, hero.1));
    assert!(begin(&mut world, 1000));
    let why = |world: &mut World, who: Who, fortress_id| {
        let ask = SiegeAsk::OpenCave { fortress_id };
        asks(world, who.0, MANAGER, ask)
    };
    assert_eq!(why(&mut world, ada, 3), refused(30, 3));
    assert_eq!(why(&mut world, ada, 6), refused(30, 0x280B));
    assert_eq!(why(&mut world, zoe, 6), refused(30, 0x2806));
    assert_eq!(why(&mut world, kiro, 6), refused(30, 0x283E));
    assert_eq!(why(&mut world, hero, 6), refused(30, 0x2842));
    assert_eq!(why(&mut world, hero, 1), refused(30, 0x284B));
    assert!(end(&mut world));
    let war_at = |world: &mut World, time| {
        let plan = format!("war\tThu\t{time}\t60");
        set_plan(world, plan.parse().unwrap());
    };
    war_at(&mut world, "09:30");
    let near = why(&mut world, hero, 1);
    assert_eq!(near, refused(30, 0x284B), "it begins in 30 minutes");
    war_at(&mut world, "09:31");
    assert!(open(&mut world, 61, 90_000, 90_000).is_some());
    assert_eq!(why(&mut world, hero, 1), refused(30, 0x2845));
    assert_eq!(asks(&mut world, hero.0, MANAGER, SHOW), shows(0, None, 0));
}

/// Kiro has the gold for once, and so have the Reds the points.
#[test]
fn who_has_paid_goes_into_the_cave_again_until_it_closes() {
    let (mut world, [hero, mut kiro, zoe, ..]) = cast();
    let before = world.player(kiro.1).unwrap().character.position;
    asks(&mut world, hero.0, MANAGER, OPEN);
    for times in [1, 2] {
        kiro.1 = enters(&mut world, kiro);
        assert_eq!(world.player(kiro.1).unwrap().character.gold, 0);
        assert_eq!(points(&world, kiro.1), 0);
        asks(&mut world, kiro.0, EXIT, LEAVE);
        kiro.1 = arrive(&mut world, kiro.0);
        let back = world.player(kiro.1).unwrap().character.position;
        assert_eq!(back, before);
        let shown = asks(&mut world, kiro.0, MANAGER, SHOW);
        assert_eq!(shown, shows(1, Some(times), 1));
    }
    let shown = asks(&mut world, zoe.0, MANAGER, SHOW);
    assert_eq!(shown, shows(1, Some(2), 0));

    kiro.1 = enters(&mut world, kiro);
    passes(&mut world);
    kiro.1 = arrive(&mut world, kiro.0);
    let back = world.player(kiro.1).unwrap().character.position;
    assert_eq!(back, before);
    passes(&mut world);
    asks(&mut world, hero.0, MANAGER, OPEN);
    let shown = asks(&mut world, kiro.0, MANAGER, SHOW);
    assert_eq!(shown, shows(2, Some(0), 0));
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5].
#[test]
fn nobody_goes_into_the_cave_for_the_first_thing_that_is_wrong() {
    let (mut world, [hero, kiro, zoe, nemo, ada]) = cast();
    assert!(give(&mut world, 6, hero.1));
    let why = |world: &mut World, who: Who, fortress_id| {
        let ask = SiegeAsk::EnterCave { fortress_id };
        asks(world, who.0, MANAGER, ask)
    };
    assert_eq!(why(&mut world, ada, 3), refused(31, 3));
    assert_eq!(why(&mut world, ada, 6), refused(31, 0x2806));
    assert_eq!(why(&mut world, nemo, 6), refused(31, 0x283D));
    assert_eq!(why(&mut world, zoe, 6), refused(31, 0x2842));
    assert_eq!(why(&mut world, zoe, 1), refused(31, 0x2847));

    asks(&mut world, hero.0, MANAGER, OPEN);
    assert!(begin(&mut world, 1000));
    let zoes = |world: &mut World, level, gold| {
        let character = &mut world.player_mut(zoe.1).unwrap().character;
        (character.level, character.gold) = (level, gold);
    };
    zoes(&mut world, 19, 599_999);
    let entered = |world: &mut World, times| {
        let open = state(world).open.as_mut().expect("Hero has opened it");
        open.entered = times;
    };
    entered(&mut world, 3);
    assert_eq!(why(&mut world, zoe, 1), refused(31, 0x2849));
    entered(&mut world, 2);
    assert_eq!(why(&mut world, zoe, 1), refused(31, 0x2848));
    zoes(&mut world, 20, 599_999);
    assert_eq!(why(&mut world, zoe, 1), refused(31, 0x284B));
    assert!(end(&mut world));
    assert_eq!(why(&mut world, zoe, 1), refused(31, 0x280F));
    zoes(&mut world, 20, 600_000);
    assert_eq!(why(&mut world, zoe, 1), refused(31, 0x280E));
    donates(&mut world, zoe);
    enters(&mut world, zoe);
    assert_eq!([points(&world, hero.1), points(&world, kiro.1)], [3_000; 2]);
}

#[test]
fn how_often_the_cave_was_opened_outlasts_the_server() {
    let (mut world, [hero, ..]) = cast();
    asks(&mut world, hero.0, MANAGER, OPEN);
    world.step();
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (session, _) = enter(&mut world, "Hero");
    assert_eq!(asks(&mut world, session, MANAGER, SHOW), shows(1, None, 0));
}
