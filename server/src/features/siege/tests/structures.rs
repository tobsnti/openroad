//! What stands in the fortress of Jangan, and what is said of it. The things stand here within
//! reach of a sword of each other.

use packets::agent::entity_spawn::{
    parse_group_spawn, SpawnKind, STRUCTURE_DESTROYED, STRUCTURE_OPEN,
};

use super::*;
use crate::features::siege::structures::{renew, turn};
use crate::features::testing::empty_shard;
use crate::features::testing::fight::arena;
use crate::ground::Ground;
use crate::walk::in_world;

/// A region of the fortress (`refregion.txt`: `FORT_JA_AREA`).
pub(super) const INSIDE: u16 = 17221;
/// Where its holder comes back in a war, and where the gates before it are.
pub(super) const REVIVAL: u16 = 17735;
pub(super) const OUTSIDE: u16 = 23719;

pub(super) const HEART: u32 = 19538;
pub(super) const TOWER: u32 = 19521;
/// What it is built up to, and that again.
pub(super) const LIGHTNING_TOWERS: [u32; 2] = [19522, 19523];
pub(super) const GATE: u32 = 19504;
/// A place for a command post, and the command post.
pub(super) const POST: u32 = 19543;
pub(super) const BUILT_POST: u32 = 19544;
pub(super) const BARRICADE: u32 = 19643;

/// Of the user's data (`eventzonedata.txt`, `characterdata_20000.txt`): the number of a place, its
/// name, what stands there, the kind and the row of that, and its HP.
const PLACES: [(u32, &str, &str, &str, u32, &str); 5] = [
    (
        84,
        "FORT_STONE_01",
        "FORT_STONE_JA_01",
        "1",
        HEART,
        "936000",
    ),
    (85, "GUARD_TOWER_01", "GUARD_TOWER_01", "2", TOWER, "464000"),
    (88, "GATE_01", "BIG_GATE_JA_01", "3", GATE, "936000"),
    (109, "BARRICADE_01", "BARRICADE_05", "6", BARRICADE, "80000"),
    (127, "HEADQUARTERS_01", "HEADQUARTERS_00", "5", POST, "0"),
];

pub(super) fn inside(x: f32) -> Position {
    Position {
        region: INSIDE,
        ..character("", x, 960.0).position
    }
}

/// [`refdata`] with the fortress of Jangan, the teleporter of its town, one before it, one in it
/// and that of its holder, and a sword to fight with.
pub(super) fn fortress() -> RefData {
    let mut refdata = town_data(arena(""));
    // Of the user's data (`teleportdata.txt`, `teleportlink.txt`, `teleportbuilding.txt`). Blanks
    // follow the first name there.
    let gates = "1\t1\tGATE_CH   \t2094\tSN\t25000\t969\t0\t1369\t150\t1\t0\t1\n\
                 1\t46\tGATE_CH_FORT_GATE1\t23269\tSN\t23719\t465\t145\t363\t200\t0\t0\t1\n\
                 1\t49\tGATE_JA_FORT_GATE1\t22902\tSN\t17221\t812\t31\t677\t200\t0\t0\t2\n\
                 1\t54\tGATE_JA_REVIVAL_GATE\t22907\tSN\t17735\t795\t0\t1407\t300\t0\t0\t2\n";
    let leads_in = format!("1\t46\t49\t0\t0\t0\t0\t2{}\n", "\t0".repeat(14));
    let buildings = [("23269", "1"), ("22902", "1"), ("22907", "2")];
    let buildings = buildings.map(|(id, kind)| row(58, &[(0, "1"), (1, id), (12, kind)]));
    let buildings = buildings.join("\n");
    refdata
        .add_teleports([gates, &leads_in, &buildings])
        .unwrap();
    for region in [INSIDE, REVIVAL] {
        refdata
            .add_regions(&format!("{region}\t0\t0\tFORT_JA_AREA\tx\t1\t1\t-1\n"))
            .unwrap();
    }
    let mut zones = String::new();
    for (x, (place, name, object, kind, id, hp)) in (950_u16..).zip(PLACES) {
        let (id, object) = (id.to_string(), format!("STRUCTURE_{object}"));
        let what = [(1, &*id), (2, &*object), (59, hp), (71, "320")];
        let kinds = [(9, "1"), (10, "2"), (11, "5"), (12, kind)];
        let costs = [(23, "1"), (94, "10000"), (95, "1000"), (96, "0")];
        let structure = row(105, &[what, kinds, costs].concat());
        refdata.add_characters(&structure).unwrap();
        let name = format!("STRUCTURE_POS_JA_{name}");
        let zone = [&*place.to_string(), &name, "x", kind, "0\t0\t0\t0", &object].join("\t");
        zones += &format!("1\t{zone}\tINS_FORT_JA\tx\tx\tx\n");
        refdata.ground = refdata.ground.with_named(&name, inside(x.into()));
    }
    // What a command post and a tower are built up to, with the level that takes and the minutes
    // until the next step.
    for (id, object, kind, hp, level, minutes) in [
        (BUILT_POST, "HEADQUARTERS_01", "5", "300000", "0", "0"),
        (
            LIGHTNING_TOWERS[0],
            "LIGHTNING_TOWER_02",
            "2",
            "640000",
            "40",
            "20160",
        ),
        (
            LIGHTNING_TOWERS[1],
            "LIGHTNING_TOWER_03",
            "2",
            "936000",
            "60",
            "0",
        ),
    ] {
        let (id, object) = (id.to_string(), format!("STRUCTURE_{object}"));
        let what = [(1, &*id), (2, &*object), (59, hp), (71, "320")];
        let kinds = [(9, "1"), (10, "2"), (11, "5"), (12, kind)];
        let costs = [(33, level), (94, "20000"), (95, "2000"), (96, minutes)];
        let structure = row(105, &[what, kinds, costs].concat());
        refdata.add_characters(&structure).unwrap();
    }
    let worlds = "2\tINS_FORT_JA\t0\t1\t300\tGROUP_FORTRESS_JANGAN\t\n";
    let settings = "GROUP_FORTRESS_JANGAN\tREF_SIEGE_FORTRESS\tSTRING\tFORTRESS_JANGAN\t\n\
        GROUP_FORTRESS_JANGAN\tREF_REGION_BIND_ASSOC_SERVER\tSTRING\tFORT_JA_AREA\t\n";
    let upgrades = [
        ("HEADQUARTERS_00", "HEADQUARTERS_00", "HEADQUARTERS_01"),
        ("GUARD_TOWER_01", "GUARD_TOWER_01", "LIGHTNING_TOWER_02"),
        ("LIGHTNING_TOWER_02", "GUARD_TOWER_01", "LIGHTNING_TOWER_03"),
    ];
    let upgrades = upgrades.map(|(object, first, next)| {
        let [object, first, next] = [object, first, next].map(|name| format!("STRUCTURE_{name}"));
        format!("1\t{object}\t{first}\t{next}\txxx\txxx\txxx\t\n")
    });
    let tables = [&zones, worlds, settings, &upgrades.concat()];
    refdata.add_siege_places(tables).unwrap();
    refdata
}

/// [`fortress`] on flat land with no more than the gate and the tower, each on a floor of 40 by
/// 40 units: the gate around 500 and the tower around 700.
pub(super) fn built() -> RefData {
    let mut ground = Ground::flat(INSIDE, 0.0, Vec::new());
    for (name, x) in [("GATE_01", 500.0), ("GUARD_TOWER_01", 700.0)] {
        ground = ground.with_floor(inside(x), 0.0, 0);
        ground = ground.with_named_floor(&format!("STRUCTURE_POS_JA_{name}"), inside(x));
    }
    let mut refdata = fortress();
    refdata.ground = ground;
    refdata
}

/// The unique id of the structure `ref_id`.
pub(super) fn structure(world: &World, ref_id: u32) -> u32 {
    let mut monsters = world.monsters();
    monsters.find(|(_, m)| m.ref_id == ref_id).unwrap().0
}

/// A place for a barricade is empty until players build one [F OpenVSRO, e404152d5].
#[test]
fn what_a_fortress_has_stands_where_the_map_says() {
    let world = empty_shard(fortress(), |_| {}, Vec::new());
    let stands = world.monsters().map(|(_, monster)| {
        let place = monster.structure.expect("only structures are here").place;
        (place, monster.position.x, monster.hp)
    });
    let mut stands: Vec<_> = stands.collect();
    stands.sort_by_key(|(place, ..)| *place);
    let heart = (84, 950.0, 936_000);
    let rest = [(85, 951.0, 464_000), (88, 952.0, 936_000), (127, 954.0, 0)];
    assert_eq!(stands, [&[heart][..], &rest].concat());
}

/// Whoever stands on it may leave either way.
#[test]
fn only_an_open_or_a_destroyed_gate_lets_people_in() {
    let mut world = empty_shard(built(), |_| {}, Vec::new());
    let is_free = |world: &World, from, to| {
        let ground = &world.refdata().ground;
        ground.way(inside(from), in_world(inside(to))).is_ok()
    };
    let through = |world: &World| [500.0, 700.0].map(|x| is_free(world, x - 60.0, x + 60.0));
    assert_eq!(through(&world), [false, false]);
    assert!(is_free(&world, 500.0, 560.0));
    let [gate, tower] = [GATE, TOWER].map(|id| structure(&world, id));
    turn(&mut world, tower, STRUCTURE_DESTROYED);
    for state in [STRUCTURE_OPEN, STRUCTURE_DESTROYED] {
        turn(&mut world, gate, state);
        assert_eq!(through(&world), [true, false]);
    }
    renew(&mut world, 1);
    assert_eq!(through(&world), [false, false]);
}

#[test]
fn a_client_is_shown_a_structure_as_one() {
    let (mut world, [hero, ..]) = siege();
    let gate = structure(&world, GATE);
    goes_in(&mut world, hero);
    let seen = frames(&mut world, hero.0);
    // The first group is of what the character has left.
    let shows = |f: &(u16, Vec<u8>)| f.0 == 0x3017 && f.1[0] == 1;
    let group = seen.iter().position(shows).unwrap();
    let (count, client) = (seen[group].1[1].into(), world.refdata().spawn_tables());
    let group = parse_group_spawn(&seen[group + 1].1, true, count, &client);
    let mut shown = group.spawns.into_iter();
    let shown = shown.find(|shown| shown.unique_id == gate).unwrap();
    let whole = SpawnKind::SiegeStructure {
        hp: 936_000,
        place: 88,
        state: 0,
        guild: None,
    };
    assert_eq!(shown.kind, whole);
}

/// Whoever clicks on it then is told so (0x6008) [F OpenVSRO, e404152d5].
#[test]
fn a_gate_is_selected_until_it_is_destroyed() {
    let (mut world, [(hero, _), ..]) = siege();
    let gate = structure(&world, GATE);
    select(&mut world, hero, gate);
    let told = frames(&mut world, hero);
    let hp = [
        &[1],
        &gate.to_le_bytes()[..],
        &[1],
        &936_000_u32.to_le_bytes(),
    ]
    .concat();
    assert_eq!((told.len(), told[0].0), (1, 0xB045));
    assert!(told[0].1.starts_with(&hp), "{told:?}");
    world.monster_mut(gate).unwrap().hp = 0;
    select(&mut world, hero, gate);
    assert_eq!(frames(&mut world, hero), [(0xB045, vec![2, 0x08, 0x60])]);
}
