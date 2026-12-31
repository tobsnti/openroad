//! What the battle aide of the fortress of Jangan has done to its structures.

use packets::agent::guild::GuildDonateRequest;
use packets::agent::siege_request::{BuildTime, SiegeAsk, SiegeDone, SiegeResponse};

use super::applications::{answered, asks, crowd_in, joins, refused};
use super::build::{stands, BARS_PLACE, CAMP_PLACE, GATE_PLACE};
use super::helpers::all_hired;
use super::structures::{fortress, structure, BARRICADE, GATE, INSIDE, LIGHTNING_TOWERS, TOWER};
use super::war::war_in;
use super::*;
use crate::features::siege::hold;
use crate::features::siege::structures::{build, build_up, destroy, list, place_of, Works};
use crate::features::siege::war::{begin, end};

const AIDE: u32 = 19500;
const TOWER_PLACE: u32 = 85;

fn refdata() -> RefData {
    let mut refdata = fortress();
    let aide = npc_row(AIDE, "NPC_CH_FORTRESS_BATTLEAIDE1");
    refdata.add_characters(&aide).unwrap();
    let there = format!("{AIDE}\t{INSIDE}\t952.0\t0.0\t960.0\r\n");
    refdata.add_npcs(&there).unwrap();
    refdata
}

/// Hero, whose Reds hold the fortress, Kiro, one of them without a post, and Zoe, who is in no
/// guild, by the aide.
fn reds() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast) = crowd_in(refdata());
    let [hero, kiro, zoe] = [cast[0], cast[1], cast[2]];
    founds(&mut world, hero.0, "Reds");
    joins(&mut world, hero.0, kiro);
    assert!(give(&mut world, 1, hero.1));
    all_hired(&mut world);
    let cast = [hero, kiro, zoe].map(|who| (who.0, goes_in(&mut world, who)));
    drop_frames(&mut world, &cast);
    (world, cast)
}

fn builds_up(place: u32, choice: u8) -> SiegeAsk {
    let fortress_id = 1;
    SiegeAsk::Upgrade {
        fortress_id,
        place,
        choice,
    }
}

fn repairs(fortress_id: u32, place: u32) -> SiegeAsk {
    SiegeAsk::Repair { fortress_id, place }
}

fn done(done: SiegeDone) -> (u16, Vec<u8>) {
    answered(SiegeResponse::Done(done))
}

fn character_of(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// The character is of the level and has so much gold, and its guild gets so many points.
fn has(world: &mut World, (session, uid): (SessionId, u32), level: u8, gold: u64, points: u32) {
    let character = character_of(world, uid);
    (character.level, character.gold) = (level, gold);
    character.skill_points = points;
    send(world, session, GuildDonateRequest { amount: points });
}

#[test]
fn the_aide_serves_only_the_guild_of_the_fortress() {
    let (mut world, [hero, _, zoe]) = reds();
    assert_eq!(asks(&mut world, hero.0, AIDE, SiegeAsk::Works), []);
    let why = asks(&mut world, zoe.0, AIDE, SiegeAsk::Works);
    assert_eq!(why, refused(9, 3));
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5]. Kiro asks first, and then Hero, the master of his guild.
#[test]
fn a_structure_is_not_built_up_for_the_first_thing_that_is_wrong() {
    let (mut world, [hero, kiro, _]) = reds();
    let why = |world: &mut World, place, choice| {
        let ask = builds_up(place, choice);
        asks(world, kiro.0, AIDE, ask)
    };
    assert_eq!(why(&mut world, 999, 4), refused(11, 3));
    assert_eq!(why(&mut world, BARS_PLACE, 4), refused(11, 0x2822));
    assert_eq!(why(&mut world, CAMP_PLACE, 4), refused(11, 0x2822));
    begin(&mut world, 60);
    assert_eq!(why(&mut world, TOWER_PLACE, 4), refused(11, 0x2818));
    end(&mut world);
    assert_eq!(why(&mut world, TOWER_PLACE, 4), refused(11, 0x2824));
    let elsewhere = SiegeAsk::Upgrade {
        fortress_id: 6,
        place: TOWER_PLACE,
        choice: 3,
    };
    let elsewhere = asks(&mut world, kiro.0, AIDE, elsewhere);
    assert_eq!(elsewhere, refused(11, 0x2823));
    let tower = structure(&world, TOWER);
    world.monster_mut(tower).unwrap().hp -= 1;
    assert_eq!(why(&mut world, TOWER_PLACE, 3), refused(11, 0x2839));
    world.monster_mut(tower).unwrap().hp += 1;
    assert_eq!(why(&mut world, TOWER_PLACE, 3), refused(11, 3));
    assert_eq!(why(&mut world, TOWER_PLACE, 0), refused(11, 0x2833));

    let why = |world: &mut World| asks(world, hero.0, AIDE, builds_up(TOWER_PLACE, 0));
    assert_eq!(why(&mut world), refused(11, 0x2834));
    character_of(&mut world, hero.1).level = 40;
    character_of(&mut world, hero.1).gold = 9_999;
    assert_eq!(why(&mut world), refused(11, 0x2835));
    character_of(&mut world, hero.1).gold = 10_000;
    assert_eq!(why(&mut world), refused(11, 0x2836));
}

#[test]
fn a_structure_is_built_up_step_by_step_and_stays_so() {
    let (mut world, [hero, ..]) = reds();
    let [second, third] = LIGHTNING_TOWERS;
    has(&mut world, hero, 40, 10_000, 1_000);
    let told = asks(&mut world, hero.0, AIDE, builds_up(TOWER_PLACE, 0));
    let built = SiegeDone::Upgraded {
        fortress_id: 1,
        place: TOWER_PLACE,
        choice: 0,
    };
    let list = update(list(&world, 1));
    assert_eq!(told[told.len() - 2..], [done(built), list]);
    assert_eq!(stands(&world, TOWER_PLACE), Some((second, 640_000, 0)));
    assert_eq!(character_of(&mut world, hero.1).gold, 0);
    let guild = world.guild_of(hero.1).unwrap();
    assert_eq!(world.known_guild(guild).unwrap().points, 0);

    has(&mut world, hero, 60, 20_000, 2_000);
    let too_soon = asks(&mut world, hero.0, AIDE, builds_up(TOWER_PLACE, 0));
    assert_eq!(too_soon, refused(11, 0x2837));
    let works = &mut world.state_mut::<Works>().0;
    works.get_mut(TOWER_PLACE).unwrap().since = 0;
    asks(&mut world, hero.0, AIDE, builds_up(TOWER_PLACE, 0));
    assert_eq!(stands(&world, TOWER_PLACE), Some((third, 936_000, 0)));
    world.step();
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(stands(&world, TOWER_PLACE), Some((third, 936_000, 0)));
}

/// The tower stands since a time that is yet to come, so that none of it has gone.
#[test]
fn the_aide_says_how_long_each_structure_has_yet_to_stand() {
    let (mut world, [hero, ..]) = reds();
    let tower = place_of(&world, TOWER_PLACE).unwrap().clone();
    build_up(&mut world, &tower, LIGHTNING_TOWERS[0]);
    let works = &mut world.state_mut::<Works>().0;
    works.get_mut(TOWER_PLACE).unwrap().since = 1 << 40;
    let mut times = |fortress_id| {
        let ask = SiegeAsk::BuildTimes { fortress_id };
        asks(&mut world, hero.0, AIDE, ask)
    };
    assert_eq!(times(3), refused(24, 3));
    let all = [(84, 0), (TOWER_PLACE, 20_160), (GATE_PLACE, 0), (127, 0)];
    let all = all.map(|(place, minutes)| BuildTime { place, minutes });
    let all = SiegeDone::BuildTimes {
        fortress_id: 1,
        times: all.into(),
    };
    assert_eq!(times(1), [done(all)]);
}

/// A HP costs one gold.
#[test]
fn a_structure_is_repaired_for_gold_even_from_ruins() {
    let (mut world, [hero, ..]) = reds();
    let asks_for = |world: &mut World, ask| asks(world, hero.0, AIDE, ask);
    begin(&mut world, 60);
    assert_eq!(asks_for(&mut world, repairs(1, 999)), refused(12, 0x2818));
    end(&mut world);
    assert_eq!(asks_for(&mut world, repairs(1, 999)), refused(12, 3));
    let elsewhere = repairs(6, GATE_PLACE);
    assert_eq!(asks_for(&mut world, elsewhere), refused(12, 0x2826));
    let empty = repairs(1, BARS_PLACE);
    assert_eq!(asks_for(&mut world, empty), refused(12, 3));
    let gate = repairs(1, GATE_PLACE);
    assert_eq!(asks_for(&mut world, gate.clone()), refused(12, 0x2831));

    let uid = structure(&world, GATE);
    for (hp, price) in [(900_000, 36_000), (0, 935_999)] {
        world.monster_mut(uid).unwrap().hp = hp;
        if hp == 0 {
            destroy(&mut world, uid);
        }
        character_of(&mut world, hero.1).gold = price - 1;
        let why = asks_for(&mut world, gate.clone());
        assert_eq!(why, refused(12, 0x2830));
        character_of(&mut world, hero.1).gold = price;
        let whole = SiegeDone::Repaired {
            fortress_id: 1,
            place: GATE_PLACE,
            hp: 936_000,
        };
        let told = asks_for(&mut world, gate.clone());
        assert_eq!(told.last(), Some(&done(whole)));
        assert_eq!(character_of(&mut world, hero.1).gold, 0);
        assert_eq!(stands(&world, GATE_PLACE), Some((GATE, 936_000, 0)));
        let gate = world.monster(uid).unwrap().structure.unwrap();
        assert_eq!(gate.state, 0);
    }
}

#[test]
fn the_aide_has_a_barricade_built() {
    let (mut world, [hero, ..]) = reds();
    let mut builds = |fortress_id, place| {
        let ask = SiegeAsk::Build { fortress_id, place };
        asks(&mut world, hero.0, AIDE, ask)
    };
    assert_eq!(builds(1, 999), refused(10, 3));
    assert_eq!(builds(1, TOWER_PLACE), refused(10, 0x281F));
    assert_eq!(builds(6, BARS_PLACE), refused(10, 0x2820));
    let built = SiegeDone::Built {
        fortress_id: 1,
        place: BARS_PLACE,
    };
    assert_eq!(builds(1, BARS_PLACE).last(), Some(&done(built)));
    assert_eq!(builds(1, BARS_PLACE), refused(10, 0x18F4));
    let guild = world.guild_of(hero.1).unwrap();
    let bars = Some((BARRICADE, 80_000, guild));
    assert_eq!(stands(&world, BARS_PLACE), bars);
}

/// The Reds have held the fortress, and in the next war the Blues take it.
#[test]
fn what_a_war_leaves_stays_so_unless_the_fortress_has_a_new_holder() {
    let (mut world, [hero, kiro, ..]) = war_in(refdata());
    let [reds, blues] = [hero, kiro].map(|who| world.guild_of(who.1).unwrap());
    let [gate, tower] = [GATE, TOWER].map(|id| structure(&world, id));
    world.monster_mut(gate).unwrap().hp = 5;
    world.monster_mut(tower).unwrap().hp = 0;
    destroy(&mut world, tower);
    let bars = place_of(&world, BARS_PLACE).unwrap().clone();
    build(&mut world, &bars, reds);
    end(&mut world);
    world.step();
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let places = [GATE_PLACE, TOWER_PLACE, BARS_PLACE];
    let there = places.map(|place| stands(&world, place));
    assert_eq!(there, [Some((GATE, 5, 0)), Some((TOWER, 0, 0)), None]);

    begin(&mut world, 60);
    hold(&mut world, 1, blues);
    end(&mut world);
    let there = places.map(|place| stands(&world, place));
    let whole = [Some((GATE, 936_000, 0)), Some((TOWER, 464_000, 0)), None];
    assert_eq!(there, whole);
}
