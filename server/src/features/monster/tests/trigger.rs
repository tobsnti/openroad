//! What a copy of a world does when its monsters are dead, each copy on its own.

use std::path::Path;

use packets::agent::ingame::NoticeUpdate;

use super::hero;
use super::life::die;
use crate::features::testing::fight::{arena, MANGNYANG};
use crate::features::testing::{
    arrive, character, empty_shard, frames, opcodes, row, shard, steps, wire, REGION,
};
use crate::features::travel::api::{open, start_teleport};
use crate::gameworld::GameWorld;
use crate::ground::Ground;
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::trigger::{Condition, Deed, Event, Trigger, Whom};
use crate::walk::distance;
use crate::world::{SessionId, World};

const GATE: &str = "POS_STRUCTURE_GOD_BIG_GATE_TOGUI_1";

/// World 63 with `triggers`, and with three nests of one Mangnyang each: 1 and 2 of hive 675, and
/// 3 of hive 676, which sleeps. [`GATE`] is there too.
fn village(triggers: Vec<Trigger>) -> RefData {
    let mut refdata = arena(&MANGNYANG.repeat(3));
    let mut nests = std::mem::take(&mut refdata.nests);
    for (id, nest) in (1..).zip(&mut nests) {
        (nest.id, nest.hive_id, nest.once) = (id, 675, true);
    }
    (nests[2].hive_id, nests[2].asleep) = (676, true);
    let world = GameWorld {
        copies: 2,
        players: 2,
        start: Some(hero().position),
        nests,
        ..GameWorld::default()
    };
    refdata.worlds.insert(63, world);
    refdata.triggers.insert(63, triggers);
    let building = [(0, "1"), (1, "36513"), (2, "STORE_EVENTZONE_DEFAULT")];
    let building = row(58, &building);
    refdata.add_teleports(["", "", &building]).unwrap();
    refdata.doors.push((236, GATE.to_owned()));
    let land = format!("{REGION}\t0\t0\tGOD_TOGUI\tx\t1\t1\t-1\n");
    refdata.add_regions(&land).unwrap();
    let ground = Ground::flat(REGION, 0.0, Vec::new());
    refdata.ground = ground.with_named(GATE, hero().position);
    refdata
}

fn tell(key: &str, whom: Whom) -> Deed {
    Deed::Tell {
        place: 1,
        key: key.to_owned(),
        whom,
    }
}

/// When hive 675 is dead, nest 3 wakes, [`GATE`] opens, and everybody is told.
fn wave() -> Trigger {
    Trigger {
        on: Event::Kills,
        asks: vec![Condition::HiveIsDead(675)],
        repeats: false,
        deeds: vec![
            Deed::Wake(3),
            Deed::Switch {
                door: GATE.to_owned(),
                is_open: true,
            },
            tell("OPEN", Whom::All),
        ],
    }
}

/// The notice (0x300C) of [`tell`].
fn told(key: &str) -> (u16, Vec<u8>) {
    wire(NoticeUpdate::TextAt {
        place: 1,
        key: key.to_owned(),
    })
}

/// What of the doors and the texts the client of `session` was sent since the last call.
fn news(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let mut sent = frames(world, session);
    sent.retain(|(opcode, _)| [0x300C, 0x351E].contains(opcode));
    sent
}

/// The character `uid` comes into `layer`; its new unique id.
fn go_in(world: &mut World, (session, uid): (SessionId, u32), layer: Layer) -> u32 {
    let there = hero().position.in_layer(layer);
    assert!(start_teleport(world, uid, there));
    arrive(world, session)
}

/// The monsters that live in `layer`.
fn alive(world: &World, layer: Layer) -> Vec<u32> {
    let monsters = world.monsters();
    let here = monsters.filter(|(_, m)| m.hp > 0 && m.position.layer == layer);
    here.map(|(uid, _)| uid).collect()
}

/// Hero and Ada are in one copy, Bob in the other. What happens in the first, happens once, and
/// Bob is told nothing of it.
#[test]
fn when_a_wave_is_dead_the_door_opens_and_the_next_one_comes() {
    let cast = ["Hero", "Ada", "Bob"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(village(vec![wave()]), |_| {}, cast.to_vec());
    let [first, second] = [(); 2].map(|()| open(&mut world, 63, 60_000, 60_000).unwrap());
    for (who, layer) in cast.iter().zip([first, first, second]) {
        go_in(&mut world, *who, layer);
    }
    let sessions: Vec<SessionId> = cast.iter().map(|(session, _)| *session).collect();
    let all_news = |world: &mut World| -> Vec<Vec<u16>> {
        let of = sessions.iter().map(|session| news(world, *session));
        of.map(|news| opcodes(&news)).collect()
    };
    all_news(&mut world);
    let wave = alive(&world, first);
    assert_eq!(wave.len(), 2);
    die(&mut world, wave[0]);
    assert!(all_news(&mut world).concat().is_empty());
    assert_eq!(alive(&world, first), [wave[1]]);
    die(&mut world, wave[1]);
    let all = [0x351E_u16, 0x300C];
    assert_eq!(all_news(&mut world), [&all[..], &all[..], &[]]);
    let [next] = alive(&world, first)[..] else {
        panic!("one comes");
    };
    assert_eq!(alive(&world, second).len(), 2);
    die(&mut world, next);
    assert!(all_news(&mut world).concat().is_empty());
    assert!(alive(&world, first).is_empty());
}

#[test]
fn a_copy_that_opens_anew_begins_anew() {
    let mut world = empty_shard(village(vec![wave()]), |_| {}, vec![]);
    let copy = Layer::copy(63, 1);
    for _ in 0..2 {
        world.open(copy);
        let wave = alive(&world, copy);
        die(&mut world, wave[0]);
        assert_eq!(alive(&world, copy), [wave[1]]);
        die(&mut world, wave[1]);
        assert_eq!(alive(&world, copy).len(), 1);
        world.close(copy);
    }
}

/// Who comes in is told how the world goes, each time, and nobody else is.
#[test]
fn who_comes_in_is_told() {
    let greeting = Trigger {
        on: Event::Enters,
        asks: vec![],
        repeats: true,
        deeds: vec![tell("KILL", Whom::Who)],
    };
    let cast = ["Hero", "Ada"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(village(vec![greeting]), |_| {}, cast.to_vec());
    let copy = open(&mut world, 63, 60_000, 60_000).unwrap();
    let [(h, _), (a, _)] = cast[..] else {
        panic!("two came in");
    };
    let hero = go_in(&mut world, cast[0], copy);
    assert_eq!(news(&mut world, h), [told("KILL")]);
    go_in(&mut world, cast[1], copy);
    assert_eq!(news(&mut world, a), [told("KILL")]);
    assert_eq!(news(&mut world, h), []);
    let hero = go_in(&mut world, (h, hero), Layer::SHARED);
    assert_eq!(news(&mut world, h), []);
    go_in(&mut world, (h, hero), copy);
    assert_eq!(news(&mut world, h), [told("KILL")]);
}

/// When a monster dies and `asked` is true, `count` elite Mangnyangs come up around each that
/// `whom` means.
fn sends(asked: Condition, count: u8, whom: Whom) -> Trigger {
    let deed = Deed::Send {
        ref_id: 1933,
        rarity: 6,
        chance: 1.0,
        count,
        whom,
    };
    Trigger {
        on: Event::Kills,
        asks: vec![asked],
        repeats: true,
        deeds: vec![deed],
    }
}

/// Hero kills a Mangnyang, and two elite ones come up around each that the deed means: nobody
/// stands more than 300 units from his. Another model's death sends none.
#[test]
fn a_dead_monster_sends_others() {
    let mangnyang = 1933;
    let cases = [
        (mangnyang, Whom::All, 4),
        (mangnyang, Whom::Anyone, 2),
        (mangnyang, Whom::Who, 2),
        (1954, Whom::All, 0),
    ];
    for (of, whom, count) in cases {
        let sends = sends(Condition::IsOf(of), 2, whom);
        let cast = ["Hero", "Ada"].map(|name| character(name, 969.0, 1419.0));
        let (mut world, cast) = shard(village(vec![sends]), |_| {}, cast.to_vec());
        let copy = open(&mut world, 63, 60_000, 60_000).unwrap();
        let [hero, _] = [0, 1].map(|at| go_in(&mut world, cast[at], copy));
        let dead = alive(&world, copy)[0];
        world.monster_mut(dead).unwrap().hp = 0;
        world.killed(hero, dead);
        let sent = world.monsters().filter(|(_, m)| m.data.rarity == 6);
        let sent: Vec<_> = sent.map(|(_, m)| m.position).collect();
        assert_eq!(sent.len(), count, "{whom:?}");
        let middle = character("", 969.0, 1419.0).position.in_layer(copy);
        assert!(sent.iter().all(|at| distance(*at, middle) <= 300.0));
    }
}

/// In the world that all share, which is world 1. The Mangnyang is an ordinary monster of level 1,
/// and Hero has level 10.
#[test]
fn what_a_dead_monster_brings_goes_by_its_level_and_its_killers() {
    let cases = [
        (Condition::HasRarity(0), 1),
        (Condition::HasRarity(1), 0),
        (Condition::HasLevel(1, 50), 1),
        (Condition::HasLevel(2, 50), 0),
        (Condition::KillerHasLevel(10, 57), 1),
        (Condition::KillerHasLevel(0, 9), 0),
    ];
    for (asked, count) in cases {
        let mut refdata = arena(MANGNYANG);
        refdata.triggers.insert(1, vec![sends(asked, 1, Whom::Who)]);
        let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
        let dead = alive(&world, Layer::SHARED)[0];
        world.monster_mut(dead).unwrap().hp = 0;
        world.killed(cast[0].1, dead);
        let sent = world.monsters().filter(|(_, m)| m.data.rarity == 6);
        assert_eq!(sent.count(), count, "{asked:?}");
    }
}

/// The seven pillars do nothing until somebody destroys them: then four to six ghosts come out,
/// and one more.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR with the tables of docs/shard-export.md"]
fn ghosts_come_out_of_a_pillar_that_is_destroyed() {
    let textdata = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
    let mut refdata = RefData::load(Path::new(&textdata)).unwrap();
    refdata.nests.clear();
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero()]);
    let (_, hero) = cast[0];
    for (pillar, ghost) in (36034..=36040).zip(36048..) {
        let here = world.player(hero).unwrap().character.position;
        let pillar = world.place_monster(pillar, here).expect("it has a row");
        world.monster_mut(pillar).unwrap().hp = 0;
        world.killed(hero, pillar);
        steps(&mut world, 2);
        let ghosts = world.monsters().filter(|(_, m)| m.ref_id == ghost);
        assert!((5..=7).contains(&ghosts.count()), "{ghost}");
    }
}

/// The worlds of the Forgotten World, each played until every nest has woken and all its monsters
/// are dead. A nest of world 79 brings up others for its dead ones, without end.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR with the tables of docs/shard-export.md"]
fn every_world_can_be_played_to_its_end() {
    let textdata = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
    let mut refdata = RefData::load(Path::new(&textdata)).unwrap();
    refdata.nests.clear();
    let mut world = empty_shard(refdata, |_| {}, vec![]);
    for id in 63..=84 {
        let copy = Layer::copy(id, 1);
        world.open(copy);
        let refdata = world.refdata();
        let nests = refdata.nests_in(copy).iter();
        // The NPCs of a world have nests too.
        let counts = nests.map(|nest| refdata.monster(nest.ref_id).map_or(0, |_| nest.count));
        let mut left: Vec<u32> = counts.collect();
        assert!(left.iter().any(|left| *left > 0));
        for _ in 0..600 * STEPS_PER_SECOND {
            for uid in alive(&world, copy) {
                let nest = world.monster(uid).unwrap().nest.unwrap();
                left[nest] = left[nest].saturating_sub(1);
                die(&mut world, uid);
            }
            if left.iter().all(|left| *left == 0) {
                break;
            }
            world.step();
        }
        assert_eq!(left.iter().sum::<u32>(), 0, "world {id}");
        world.close(copy);
    }
}
