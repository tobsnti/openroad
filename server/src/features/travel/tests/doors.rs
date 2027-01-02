//! The doors of a world, which each copy of it has on its own.

use packets::agent::entity_spawn::{parse_group_spawn, SpawnKind};

use super::super::copies::{close, open};
use super::copies::go_in;
use crate::features::testing::{
    arrive, character, frames, of, row, shard, steps, teleport, REGION,
};
use crate::gameworld::GameWorld;
use crate::ground::Ground;
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::trigger;
use crate::walk::in_world;
use crate::world::{SessionId, World};

const GATE: &str = "POS_STRUCTURE_GOD_BIG_GATE_TOGUI_1";
const WRECK: &str = "POS_STRUCTURE_GOD_BIG_GATE_WRECK_B1_1";

/// World 63 begins before [`GATE`], on whose floor of 40 by 40 units it is in the way, and may have
/// two copies. [`WRECK`] is in sight too, in another land.
fn data() -> RefData {
    let start = character("", 1800.0, 1419.0).position;
    let gate = Position { x: 1860.0, ..start };
    let wreck = Position::at(REGION + 1, 100.0, 0.0, 1419.0);
    let mut refdata = RefData::default();
    // The user's building of every door (`teleportbuilding.txt`), and the doors themselves
    // (`eventzonedata.txt:235` and `269`).
    let building = [(0, "1"), (1, "36513"), (2, "STORE_EVENTZONE_DEFAULT")];
    let building = row(58, &building);
    refdata.add_teleports(["", "", &building]).unwrap();
    let doors = [("236", GATE), ("270", WRECK)];
    let doors = doors.map(|(id, name)| {
        let door = [(0, "1"), (1, id), (2, name), (3, "OBJECT"), (9, &name[4..])];
        row(14, &door)
    });
    refdata.add_doors(&doors.join("\n")).unwrap();
    for (region, land) in [(REGION, "GOD_TOGUI"), (REGION + 1, "GOD_WRECK_IN")] {
        let region = format!("{region}\t0\t0\t{land}\tx\t1\t1\t-1\n");
        refdata.add_regions(&region).unwrap();
    }
    let ground = Ground::flat(REGION, 0.0, Vec::new()).with_floor(gate, 0.0, 0);
    refdata.ground = ground.with_named_floor(GATE, gate).with_named(WRECK, wreck);
    let world = GameWorld {
        copies: 2,
        players: 1,
        start: Some(start),
        ..GameWorld::default()
    };
    refdata.worlds.insert(63, world);
    refdata
}

/// Hero stands where world 63 of `refdata` begins.
fn village(refdata: RefData) -> (World, SessionId, u32) {
    let hero = character("Hero", 1800.0, 1419.0);
    let (world, cast) = shard(refdata, |_| {}, vec![hero]);
    (world, cast[0].0, cast[0].1)
}

/// The doors that the client of `session` was shown as its character arrived: of each its unique
/// id, its zone and whether it is open.
fn shown(world: &mut World, session: SessionId) -> Vec<(u32, u32, bool)> {
    let seen = frames(world, session);
    let mut pairs = seen.windows(2);
    let group = pairs.find(|pair| pair[0].0 == 0x3017 && pair[0].1[0] == 1);
    let [begin, records] = [0, 1].map(|at| &group.expect("something stands around")[at].1);
    let count = u16::from_le_bytes([begin[1], begin[2]]);
    let tables = world.refdata().spawn_tables();
    let shown = parse_group_spawn(records, true, count, &tables).spawns;
    let doors = shown.into_iter().filter_map(|it| match it.kind {
        SpawnKind::Door { zone, is_open } => Some((it.unique_id, zone, is_open)),
        _ => None,
    });
    doors.collect()
}

/// Whether one gets through [`GATE`] in `layer`.
fn is_free(world: &World, layer: Layer) -> bool {
    let [before, behind] = [1800.0, 1900.0].map(|x| character("", x, 1419.0).position);
    let ground = &world.refdata().ground;
    ground.way(before.in_layer(layer), in_world(behind)).is_ok()
}

/// In the layer that all share stands every door of the map, in a copy of a world those of its
/// land.
#[test]
fn a_copy_has_the_doors_of_its_land() {
    let (mut world, h, _) = village(data());
    let hero = teleport(&mut world, h, 1800.0, 1419.0);
    let zones = |shown: Vec<(u32, u32, bool)>| -> Vec<u32> {
        shown.into_iter().map(|(_, zone, _)| zone).collect()
    };
    assert_eq!(zones(shown(&mut world, h)), [236, 270]);
    let copy = open(&mut world, 63, 60_000, 60_000).unwrap();
    go_in(&mut world, hero, copy);
    arrive(&mut world, h);
    assert_eq!(zones(shown(&mut world, h)), [236]);
}

/// Who has not exported the triggers yet has nothing that would open a door.
#[test]
fn without_the_tables_of_the_triggers_the_doors_stand_open() {
    let mut refdata = data();
    refdata.add_triggers(|_| "").unwrap();
    assert_eq!(refdata.missing_triggers, trigger::FILES);
    let (mut world, h, hero) = village(refdata);
    let copy = open(&mut world, 63, 60_000, 60_000).unwrap();
    go_in(&mut world, hero, copy);
    arrive(&mut world, h);
    let (_, zone, is_open) = shown(&mut world, h)[0];
    assert_eq!((zone, is_open), (236, true));
    assert!(is_free(&world, Layer::SHARED) && is_free(&world, copy));
}

/// Who sees a door is told once that it turns. The same door of another copy does not.
#[test]
fn a_door_is_opened_and_shut_in_one_copy_alone() {
    let (mut world, h, hero) = village(data());
    let [first, second] = [(); 2].map(|()| open(&mut world, 63, 60_000, 60_000).unwrap());
    go_in(&mut world, hero, first);
    arrive(&mut world, h);
    let (door, _, is_open) = shown(&mut world, h)[0];
    assert!(!is_open);
    let free = |world: &World| [Layer::SHARED, first, second].map(|layer| is_free(world, layer));
    assert_eq!(free(&world), [false; 3]);
    for (is_open, told) in [(true, 1), (false, 0)] {
        world.switch_door(first, GATE, is_open);
        assert_eq!(frames(&mut world, h), [(0x351E, of(door, &[16, told]))]);
        assert_eq!(free(&world), [false, is_open, false]);
        world.switch_door(first, GATE, is_open);
        world.switch_door(second, GATE, false);
        assert_eq!(frames(&mut world, h), []);
    }
}

/// Who comes in later is shown a door as it is by then. In the next copy it is shut again.
#[test]
fn a_door_stays_as_it_is_until_its_copy_goes() {
    let (mut world, h, hero) = village(data());
    let copy = open(&mut world, 63, 60_000, 60_000).unwrap();
    world.switch_door(copy, GATE, true);
    go_in(&mut world, hero, copy);
    arrive(&mut world, h);
    assert!(matches!(shown(&mut world, h)[..], [(_, 236, true)]));
    close(&mut world, copy);
    steps(&mut world, STEPS_PER_SECOND);
    let hero = arrive(&mut world, h);
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(open(&mut world, 63, 60_000, 60_000), Some(copy));
    assert!(!is_free(&world, copy));
    frames(&mut world, h);
    go_in(&mut world, hero, copy);
    arrive(&mut world, h);
    assert!(matches!(shown(&mut world, h)[..], [(_, 236, false)]));
}
