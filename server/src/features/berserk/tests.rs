//! Berserk in-process: the points, the minute they buy, what ends it, and what its level does.

use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind};
use packets::agent::ingame::{
    ActionKind, CharacterPointsUpdate, DamageValue, EntitySpeedUpdate, HitEffect,
    HwanActionRequest, HwanLevelUpdate, MovementRequest, ObjectActionUpdate, BODY_STATE_STEALTH,
    BODY_STATE_UNTOUCHABLE,
};
use packets::agent::party::PartySetup;
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};
use packets::Packet;

use super::api::set_level;
use super::level::Levels;
use super::points::{points, Gauge, Points};
use crate::boosts::Value;
use crate::features::combat::api::kill;
use crate::features::testing::fight::{arena, armed, attack, over};
use crate::features::testing::{
    character, found_party, frames, loading, on_store, opcodes, own_record, row, send, shard,
    steps, teleport, wire, REGION,
};
use crate::refdata::{RefData, PARTY};
use crate::registrar::Registrar;
use crate::sight;
use crate::store::{AccountId, Character, Item};
use crate::world::{SessionId, World};

/// Of the [`arena`]: a normal monster and a unique one.
const MANGNYANG: u32 = 1933;
const TIGER: u32 = 1954;

/// ITEM_EVENT_HWAN_POTION, a Berserk potion (TypeIDs 3/3/1/8) of the user's data, of
/// which Hero holds three in the first slot of its bag, and the type word of its use.
const POTION: u32 = 24993;
const OF_POTION: u16 = 0x40EC;

/// Hero with a sword and Bystander, who sees it; their sessions and uids.
fn two() -> (World, [(SessionId, u32); 2]) {
    let hero = armed(character("Hero", 969.0, 1419.0));
    let cast = vec![hero, character("Bystander", 969.0, 1419.0)];
    let (world, cast) = shard(arena(""), |_| {}, cast);
    (world, [cast[0], cast[1]])
}

/// [`two`] with the three Berserk potions in Hero's bag.
fn drinker() -> (World, [(SessionId, u32); 2]) {
    let mut refdata = arena("");
    let named = [(0, "1"), (1, "24993"), (2, "ITEM_EVENT_HWAN_POTION")];
    let kind = [(9, "3"), (10, "3"), (11, "1"), (12, "8")];
    refdata
        .add_items(&row(161, &[&named[..], &kind].concat()))
        .unwrap();
    let hero = Character {
        bag: vec![Item::new(13, POTION, 3)],
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let (world, cast) = shard(
        refdata,
        |_| {},
        vec![hero, character("Bystander", 969.0, 1419.0)],
    );
    (world, [cast[0], cast[1]])
}

/// Hero drinks a potion; what it is sent.
fn drink(world: &mut World, hero: SessionId) -> Vec<(u16, Vec<u8>)> {
    send(
        world,
        hero,
        ItemUseRequest::Simple {
            slot: 13,
            type_id: OF_POTION,
        },
    );
    frames(world, hero)
}

/// [`two`] with Hero in berserk.
fn raging() -> (World, [(SessionId, u32); 2]) {
    let (mut world, cast) = two();
    give(&mut world, 5);
    send(&mut world, cast[0].0, HwanActionRequest::berserk());
    for (session, _) in cast {
        world.take_frames(session);
    }
    (world, cast)
}

/// Hero, the first of the store, has `points` points.
fn give(world: &mut World, points: u8) {
    world.act(|world| {
        world.state_mut::<Points>().0.insert(1, Gauge { points });
    });
}

/// A quest gives the berserk of the character `uid` this `level`.
fn rise(world: &mut World, uid: u32, level: u8) {
    world.act(|world| world.gave_berserk_level(uid, level));
}

/// Hero and Bystander in a party of this `setup` and `far` from each other. The berserk of each has
/// this `level`, and both are in it.
fn side_by_side(setup: u8, level: u8, far: f32) -> (World, [(SessionId, u32); 2]) {
    let (mut world, mut cast) = two();
    found_party(&mut world, &cast, setup);
    cast[1].1 = teleport(&mut world, cast[1].0, 969.0 + far, 1419.0);
    for (session, uid) in cast {
        if level > 0 {
            rise(&mut world, uid, level);
        }
        let character = world.player(uid).unwrap().character.id;
        world.act(|world| {
            let gauges = &mut world.state_mut::<Points>().0;
            gauges.insert(character, Gauge { points: 5 });
        });
        send(&mut world, session, HwanActionRequest::berserk());
    }
    for (session, _) in cast {
        world.take_frames(session);
    }
    (world, cast)
}

/// The last hit of the character `uid` kills a monster of `kind` beside it.
fn killed(world: &mut World, uid: u32, kind: u32) -> u32 {
    killed_as(world, uid, kind, 0)
}

/// [`killed`] with `party` in the monster's rarity.
fn killed_as(world: &mut World, uid: u32, kind: u32, party: u8) -> u32 {
    let beside = world.player(uid).unwrap().character.position;
    let prey = world.place_monster(kind, beside).unwrap();
    let monster = world.monster_mut(prey).unwrap();
    monster.hurt(uid, 1);
    monster.data.rarity |= party;
    world.act(|world| world.killed(uid, prey));
    prey
}

/// What the client of `session` was told of the points (0x304E, kind 4), of
/// speeds, of lives and bodies (0x30BF, kinds 0 and 4), of levels, and why it was refused.
fn told(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let sent = frames(world, session).into_iter();
    let concerns = |f: &(u16, Vec<u8>)| match f.0 {
        0x304E => f.1[0] == 4,
        0x30BF => matches!(f.1[4], 0 | 4),
        opcode => matches!(opcode, 0x30D0 | 0x30DF | 0xB0A7),
    };
    sent.filter(concerns).collect()
}

fn gauge(amount: u8, source: u32) -> (u16, Vec<u8>) {
    wire(Packet::CharacterPointsUpdate(
        CharacterPointsUpdate::Berserk { amount, source },
    ))
}

fn speeds(unique_id: u32, walk_speed: f32, run_speed: f32) -> (u16, Vec<u8>) {
    wire(Packet::EntitySpeedUpdate(EntitySpeedUpdate {
        unique_id,
        walk_speed,
        run_speed,
    }))
}

fn state(uid: u32, rest: &[u8]) -> (u16, Vec<u8>) {
    (0x30BF, [&uid.to_le_bytes()[..], rest].concat())
}

fn refused(code: u8) -> (u16, Vec<u8>) {
    (0xB0A7, vec![2, code, 0])
}

/// The chance is 7 % nine levels up, and the draw makes it 8.5 %. The killer
/// alone is told.
#[test]
fn some_kills_give_a_point_until_there_are_five() {
    let (mut world, [(hero, uid), (bystander, _)]) = two();
    let mut given = Vec::new();
    for nth in 1..=400 {
        let prey = killed(&mut world, uid, MANGNYANG);
        let sent = told(&mut world, hero).into_iter();
        given.extend(sent.map(|frame| (nth, prey, frame)));
    }
    let frames = given.iter().map(|(_, _, frame)| frame.clone());
    let gauges = (1..=5).zip(&given).map(|(n, (_, prey, _))| gauge(n, *prey));
    assert!(frames.eq(gauges), "{given:?}");
    assert!((20..150).contains(&given[4].0), "{given:?}");
    assert_eq!(told(&mut world, bystander), []);
}

/// Hero and Bystander, who is 1048 units away, are in a party. Both get the
/// points of Hero's kill, but only where the party shares its EXP and the prey
/// is a party monster. It is a unique one, for these always give five.
#[test]
fn a_party_monster_gives_points_to_the_whole_party() {
    let shares = PartySetup::EXP_SHARED;
    for (setup, party, both) in [(shares, PARTY, true), (0, PARTY, false), (shares, 0, false)] {
        let (mut world, cast) = two();
        let [(hero, uid), (bystander, _)] = cast;
        found_party(&mut world, &cast, setup);
        teleport(&mut world, bystander, 1900.0, 1900.0);
        world.take_frames(bystander);
        let prey = killed_as(&mut world, uid, TIGER, party);
        assert_eq!(told(&mut world, hero), [gauge(5, prey)]);
        let other = told(&mut world, bystander);
        assert_eq!(other, vec![gauge(5, prey); usize::from(both)]);
    }
}

/// Whoever sees Hero is told of the start and the end, Hero of its points too.
/// Five points buy one berserk.
#[test]
fn five_points_buy_a_minute() {
    let (mut world, [(hero, uid), (bystander, _)]) = two();
    let tiger = killed(&mut world, uid, TIGER);
    assert_eq!(told(&mut world, hero), [gauge(5, tiger)]);

    send(&mut world, hero, HwanActionRequest::berserk());
    let started = [speeds(uid, 32.0, 100.0), state(uid, &[4, 1, 0])];
    let sent = told(&mut world, hero);
    assert_eq!((&sent[0], &sent[1..]), (&gauge(0, 0), &started[..]));
    assert_eq!(told(&mut world, bystander), started);

    killed(&mut world, uid, TIGER);
    steps(&mut world, 1799);
    assert_eq!(told(&mut world, hero), []);
    world.step();
    let ended = [speeds(uid, 16.0, 50.0), state(uid, &[4, 0])];
    assert_eq!(told(&mut world, hero), ended);
    assert_eq!(told(&mut world, bystander), ended);

    send(&mut world, hero, HwanActionRequest::berserk());
    assert_eq!(told(&mut world, hero), [refused(1)]);
}

#[test]
fn a_request_is_refused_with_the_originals_code() {
    let ask = |world: &mut World, session, action| {
        send(world, session, HwanActionRequest { action });
        told(world, session)
    };
    let (mut world, [(hero, _), _]) = two();
    give(&mut world, 4);
    assert_eq!(ask(&mut world, hero, 1), [refused(1)], "too few points");
    assert_eq!(
        ask(&mut world, hero, 0),
        [refused(3)],
        "there is none to end"
    );
    give(&mut world, 5);
    ask(&mut world, hero, 1);
    give(&mut world, 5);
    assert_eq!(ask(&mut world, hero, 1), [refused(3)], "in berserk already");

    type Body = fn(&World, u32) -> u8;
    let bodies: [(Body, u8); 2] = [
        (|_, _| BODY_STATE_UNTOUCHABLE, 4),
        (|_, _| BODY_STATE_STEALTH, 5),
    ];
    for (body, code) in bodies {
        let cast = vec![character("Hero", 969.0, 1419.0)];
        let look = |r: &mut Registrar| r.dimension("body", body);
        let (mut world, cast) = shard(RefData::default(), look, cast);
        give(&mut world, 5);
        assert_eq!(ask(&mut world, cast[0].0, 1), [refused(code)]);
    }
}

#[test]
fn a_walk_goes_on_twice_as_fast() {
    let (mut world, [(hero, uid), _]) = two();
    give(&mut world, 5);
    let east = MovementRequest::ToLocation {
        region: REGION,
        x: 1469,
        y: 0,
        z: 1419,
    };
    send(&mut world, hero, east);
    let x = |world: &World| world.player(uid).unwrap().character.position.x;
    steps(&mut world, 30);
    assert_eq!(x(&world), 1019.0);
    send(&mut world, hero, HwanActionRequest::berserk());
    steps(&mut world, 30);
    assert_eq!(x(&world), 1119.0);
}

/// Every hit is marked, and does twice what it does otherwise: 3, or 6 to 7 for
/// a critical one.
#[test]
fn it_strikes_twice_as_hard() {
    let (mut world, [(hero, uid), _]) = raging();
    let beside = world.player(uid).unwrap().character.position;
    let target = world.place_monster(MANGNYANG, beside).unwrap();
    sight::monster_returned(&mut world, target);
    send(&mut world, hero, attack(target));
    let mut hits = Vec::new();
    for (_, packet) in over(&mut world, hero, 200) {
        if let Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Attack { damage: Some(d) },
            ..
        }) = packet
        {
            hits.extend(d.entities[0].hits.clone());
        }
    }
    let values = hits.iter().filter_map(|hit| match hit.effect {
        HitEffect::Damage { value, .. } => Some(value),
        _ => None,
    });
    let values: Vec<DamageValue> = values.collect();
    assert!(!values.is_empty());
    for value in values {
        let span = if value.is_critical() { 12..=15 } else { 6..=7 };
        assert!(span.contains(&value.amount), "{value:?}");
        assert_ne!(value.kind & DamageValue::BERSERK, 0);
    }
}

#[test]
fn who_comes_later_sees_it_and_its_level() {
    let (mut world, [(_, uid), (bystander, _)]) = raging();
    rise(&mut world, uid, 2);
    teleport(&mut world, bystander, 979.0, 1419.0);
    let shown = frames(&mut world, bystander).into_iter();
    let record = shown.filter(|f| f.0 == 0x3015).last().expect("Hero").1;
    let tables = world.refdata().spawn_tables();
    let (shown, _) = parse_single_spawn(&record, &tables).unwrap();
    let state = shown.state.unwrap();
    assert_eq!((shown.unique_id, state.body_state), (uid, 1));
    assert_eq!((state.walk_speed, state.run_speed), (32.0, 100.0));
    let SpawnKind::Player { bytes, .. } = shown.kind else {
        panic!("Hero is a character");
    };
    assert_eq!(bytes.berserk_level, 2);
}

#[test]
fn a_death_ends_it() {
    let (mut world, [(hero, uid), _]) = raging();
    kill(&mut world, uid);
    world.step();
    let ended = [
        state(uid, &[0, 2]),
        speeds(uid, 16.0, 50.0),
        state(uid, &[4, 0]),
    ];
    assert_eq!(told(&mut world, hero), ended);
}

#[test]
fn a_leaving_ends_it() {
    let (mut world, [(hero, old), (bystander, _)]) = raging();
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    let speed = world.player(uid).unwrap().run_speed;
    assert_eq!((world.body_state(uid), speed), (0, 50.0));
    let ended = [
        speeds(old, 16.0, 50.0),
        state(old, &[4, 0]),
        state(uid, &[4, BODY_STATE_UNTOUCHABLE]),
    ];
    assert_eq!(told(&mut world, bystander), ended);

    give(&mut world, 5);
    send(&mut world, hero, HwanActionRequest::berserk());
    told(&mut world, bystander);
    world.disconnect(hero);
    let ended = [speeds(uid, 16.0, 50.0), state(uid, &[4, 0])];
    assert_eq!(told(&mut world, bystander), ended);
    steps(&mut world, 1800);
    assert_eq!(told(&mut world, bystander), []);
}

/// Whoever sees Hero is told, and so is Hero. The operator can take the level away again.
#[test]
fn a_quest_gives_it_a_level() {
    let (mut world, cast) = two();
    let unique_id = cast[0].1;
    rise(&mut world, unique_id, 2);
    world.act(|world| assert!(set_level(world, unique_id, 0)));
    let has = |level| wire(HwanLevelUpdate { unique_id, level });
    for (session, _) in cast {
        assert_eq!(told(&mut world, session), [has(2), has(0)]);
    }
    assert_eq!(stored(&mut world), [0, 0]);
}

/// The first level takes a tenth off each hit on Hero and the sixth a third and a bit, but only
/// in berserk.
#[test]
fn its_level_spares_the_character() {
    let (mut world, [(hero, uid), _]) = two();
    let taken = |world: &World| (100.0 * world.boosts(uid).taken(false)).round();
    rise(&mut world, uid, 1);
    assert_eq!(taken(&world), 100.0);
    give(&mut world, 5);
    send(&mut world, hero, HwanActionRequest::berserk());
    assert_eq!(taken(&world), 90.0);
    rise(&mut world, uid, 6);
    assert_eq!(taken(&world), 65.0);
}

/// It takes a party that shares its EXP and its items, a level of both, and no more than 20 m
/// between them. Both are told of both within a second.
#[test]
fn two_of_a_party_unite_theirs() {
    let (exp, items) = (PartySetup::EXP_SHARED, PartySetup::ITEM_SHARED);
    for (setup, level, far, united) in [
        (exp | items, 1, 200.0, true),
        (exp | items, 1, 201.0, false),
        (exp | items, 0, 10.0, false),
        (exp, 1, 10.0, false),
        (items, 1, 10.0, false),
    ] {
        let (mut world, cast) = side_by_side(setup, level, far);
        steps(&mut world, 30);
        let mut both = cast.map(|(_, uid)| state(uid, &[4, 1, 1])).to_vec();
        both.sort();
        both.truncate(if united { 2 } else { 0 });
        for (session, uid) in cast {
            let mut told = told(&mut world, session);
            told.sort();
            assert_eq!(told, both, "{setup} {level} {far}");
            let harder = world.boosts(uid).on(Value::BerserkDamage, 2.0);
            assert_eq!(harder, if united { 2.3 } else { 2.0 });
        }
    }
}

#[test]
fn a_united_one_goes_on_alone() {
    let shared = PartySetup::EXP_SHARED | PartySetup::ITEM_SHARED;
    let (mut world, [(hero, uid), (_, other)]) = side_by_side(shared, 1, 10.0);
    steps(&mut world, 30);
    told(&mut world, hero);
    kill(&mut world, other);
    steps(&mut world, 30);
    let alone = state(uid, &[4, 1, 0]);
    assert_eq!(told(&mut world, hero).last(), Some(&alone));
}

/// The points and the level in Hero's record (0x3013) after the server ended and another one
/// started.
fn stored(world: &mut World) -> [u8; 2] {
    let mut world = on_store(world.take_store(), arena(""), |_| {});
    let hero = loading(&mut world, "Hero");
    let sent = frames(&mut world, hero);
    let stats = own_record(&world, &sent).stats.unwrap();
    [stats.berserk_points, stats.berserk_level]
}

/// Of two levels the later one counts, even if it is the lower one.
#[test]
fn the_points_and_the_level_outlive_the_server() {
    let (mut world, [(_, uid), _]) = two();
    killed(&mut world, uid, TIGER);
    assert_eq!(stored(&mut world), [5, 0]);
    let (mut world, [(_, uid), _]) = raging();
    rise(&mut world, uid, 3);
    rise(&mut world, uid, 2);
    assert_eq!(stored(&mut world), [0, 2]);
}

/// The store would refuse to erase it with a row left.
#[test]
fn an_erased_character_leaves_nothing() {
    let (mut world, [(hero, uid), _]) = two();
    killed(&mut world, uid, TIGER);
    rise(&mut world, uid, 1);
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(hero);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), arena(""), |_| {});
    assert_eq!(world.state::<Points>().0.iter().count(), 0);
    assert_eq!(world.state::<Levels>().0.iter().count(), 0);
}

/// A potion fills the gauge to five, and Hero alone is told, with no monster as the
/// source. With a full gauge it is used up all the same, and nothing is told of
/// the gauge.
#[test]
fn a_potion_fills_the_gauge() {
    let (mut world, [(hero, uid), (bystander, _)]) = drinker();
    give(&mut world, 2);
    let sent = drink(&mut world, hero);
    assert_eq!(opcodes(&sent), [0xB04C, 0x305C, 0x304E]);
    assert_eq!(sent[2], gauge(5, 0));
    assert_eq!(points(&world, 1), 5);
    assert_eq!(opcodes(&frames(&mut world, bystander)), [0x305C]);

    assert_eq!(opcodes(&drink(&mut world, hero)), [0xB04C, 0x305C]);
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(bag[0].count, 1);
}

/// In berserk a potion is refused, and kept.
#[test]
fn a_potion_is_refused_in_berserk() {
    let (mut world, [(hero, uid), _]) = drinker();
    give(&mut world, 5);
    send(&mut world, hero, HwanActionRequest::berserk());
    frames(&mut world, hero);
    let error = ItemUseResponse::Error { code: 0x18CE };
    assert_eq!(
        drink(&mut world, hero),
        [wire(Packet::ItemUseResponse(error))]
    );
    assert_eq!(points(&world, 1), 0);
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(bag[0].count, 3);
}
