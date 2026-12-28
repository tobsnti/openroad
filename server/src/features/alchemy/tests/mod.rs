//! What comes of a fuse, and what keeps it from running. Three refusals were
//! captured; no capture has a fuse that ran, so the rest of what is expected here
//! is the original's [F OpenVSRO, 3fd41c714].

mod apart;
mod assimilation;
mod charges;
mod costume;
mod disjoin;
mod magic;
mod stones;
mod tablet;

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::alchemy::{AlchemyReinforceRequest, ALCHEMY_TYPE_ELIXIR};
use packets::agent::ingame::{CelestialUpdate, ServerTime};
use packets::{Packet, S2c};

use super::fuse::chance;
use crate::features::combat::api::kill;
use crate::features::testing::scene::{item, with_bag, Scene};
use crate::features::testing::{enter, frames, on_store, row, send, shard, steps, unnumbered};
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{Event, Reason, World};

const POTION: u32 = 4;
const BLADE: u32 = 107;
const WEAK_ELIXIR: u32 = 3675;
/// For weapons.
const ELIXIR: u32 = 3679;
const ARMOUR_ELIXIR: u32 = 3681;
/// For equipment of the first degree, as all of it here is.
const POWDER: u32 = 3683;
const POWDER_2: u32 = 3684;
const TRADER_SUIT: u32 = 8986;
/// A piece of European armour.
const ROBE: u32 = 11623;
/// An avatar of the item mall.
const NASRUN: u32 = 24405;
/// An avatar that takes no elixirs.
const EVENT_NASRUN: u32 = 24413;
const NASRUN_ELIXIR: u32 = 24417;
const MAGIC_CUBE: u32 = 24663;
const ADVANCED_ELIXIR: u32 = 25873;

/// These items in the user's itemdata: ref, type ids, `CashItem`, `Dur_L`, `Dur_U`
/// and `Param1` to `Param5`.
const ITEMS: &str = "
    4      3 3 1 1   0  0 0    0 0 0 0 0
    107    3 1 6 3   0  69 84  -1 -1 -1 -1 -1
    3675   3 3 10 1  0  0 0    100663296 420744970 168430090 168101125 0
    3679   3 3 10 1  0  0 0    100663296 841489939 286331153 286002188 0
    3681   3 3 10 1  0  0 0    16909056 841489939 286331153 286002188 151653120
    3683   3 3 10 2  0  0 0    1 840832008 134678022 101057538 -1
    3684   3 3 10 2  0  0 0    2 840832008 134678022 101057538 -1
    8986   3 1 7 1   0  0 0    0 1 -1 -1 -1
    11623  3 1 9 3   0  32 49  -1 -1 -1 -1 -1
    24405  3 1 14 1  1  0 0    2419200 1 -1 -1 -1
    24413  3 1 14 1  0  0 0    604800 0 -1 -1 -1
    24417  3 3 10 1  0  0 0    234881024 1346780210 673061145 421075225 0
    24663  3 2 3 1   1  0 0    100663296 -1 -1 -1 0
    25873  3 3 10 4  0  0 0    100663296 -1 -1 -1 0
";

/// Each can have nine blue values, as almost all equipment can.
fn refdata() -> RefData {
    let columns = [1, 9, 10, 11, 12, 7, 63, 64, 118, 120, 122, 124, 126];
    let all = [(61, "1"), (158, "9")];
    with_items(RefData::default(), ITEMS, &columns, &all)
}

/// `refdata` with `stones`: of each the ref, `TypeID4`, and of `Param1`, the text by it
/// and `Param4` the degree, the value it is for and the chance.
fn with_stones(refdata: RefData, stones: &str) -> RefData {
    let kind = [(9, "3"), (10, "3"), (11, "11")];
    with_items(refdata, stones, &[1, 12, 118, 119, 124], &kind)
}

/// `refdata` with a row for each line of `items`, which has the values of `columns`,
/// and `all` in every row.
fn with_items(
    mut refdata: RefData,
    items: &str,
    columns: &[usize],
    all: &[(usize, &str)],
) -> RefData {
    for line in items.trim().lines() {
        let values = columns.iter().copied().zip(line.split_whitespace());
        let values: Vec<_> = values.chain(all.iter().copied()).collect();
        refdata.add_items(&row(161, &values)).unwrap();
    }
    refdata
}

const A: usize = 0;

/// Ada came into the game with `bag` just now.
fn scene(bag: &[Item]) -> Scene {
    scene_of(refdata(), bag)
}

fn scene_of(refdata: RefData, bag: &[Item]) -> Scene {
    let ada = with_bag("Ada", 0, 0..0, bag);
    let (world, who) = shard(refdata, |_| {}, vec![ada]);
    Scene { world, who }
}

/// A blade, and what is sure to strengthen it.
fn sure() -> Scene {
    scene(&[item(13, BLADE, 1), item(14, ELIXIR, 2), item(20, POWDER, 1)])
}

/// The request to fuse what [`sure`] has.
const FUSE: &str = "A> 7150 02 03 03 0D 14 0E";

/// Ada has `bag` now, and what `request` makes of its slots runs.
fn run<R: Into<Packet>>(scene: &mut Scene, bag: &[Item], request: impl Fn(Vec<u8>) -> R) {
    let (session, uid) = scene.who[A];
    let world = &mut scene.world;
    world.act(|world| world.player_mut(uid).unwrap().character.bag = bag.to_vec());
    send(
        world,
        session,
        request(bag.iter().map(|item| item.slot).collect()),
    );
    steps(world, 120);
}

/// What her client was sent, but for the two clocks: so much alchemy takes longer than they
/// stay untold.
fn told(scene: &mut Scene) -> Vec<(u16, Vec<u8>)> {
    let mut told = frames(&mut scene.world, scene.who[A].0);
    told.retain(|(opcode, _)| ![CelestialUpdate::OP, ServerTime::OP].contains(opcode));
    told
}

fn elixir(slots: Vec<u8>) -> AlchemyReinforceRequest {
    AlchemyReinforceRequest::Fuse {
        alchemy_type: ALCHEMY_TYPE_ELIXIR,
        slots,
    }
}

fn fuse(scene: &mut Scene, bag: &[Item]) -> Vec<(u16, Vec<u8>)> {
    run(scene, bag, elixir);
    told(scene)
}

/// A fuse of `equipment` and `elixir` ran, and the client was told what came of
/// it: the equipment as it is now, or `None` if it is gone.
fn fused(scene: &mut Scene, equipment: Item, elixir: u32) -> Option<Item> {
    let mut told = fuse(scene, &[equipment, item(14, elixir, 1)]).into_iter();
    let left = scene.character(A).bag.first().copied();
    let ack: &[u8] = match left {
        Some(left) if left.plus > equipment.plus => &[1, 2, 1, 13],
        Some(_) => &[1, 2, 0, 13, 0],
        None => &[1, 2, 0, 13, 1],
    };
    let (opcode, body) = told.next().unwrap();
    assert!(
        opcode == 0xB150 && body.starts_with(ack),
        "{left:?}: {body:?}"
    );
    let equipment_gone = left.is_none().then_some((0xB034, vec![1, 15, 13, 4]));
    let gone = equipment_gone
        .into_iter()
        .chain([(0xB034, vec![1, 15, 14, 4])]);
    assert!(told.eq(gone));
    left
}

/// The fuse runs on the fourth beat of the timer that started when Ada came into
/// the game, not four seconds after the request.
#[test]
fn an_elixir_and_powder_strengthen_a_blade() {
    let mut scene = sure();
    steps(&mut scene.world, 10);
    scene.play(FUSE);
    steps(&mut scene.world, 109);
    scene.told("", "119 steps");
    steps(&mut scene.world, 1);
    scene.told(
        "
        A< 3040 0E 08 0100
        A< B150 01 02 01 0D 00000000 6B000000 01 0000000000000000 45000000 00 0100 0200
        A< B034 01 0F 14 04
        ",
        "120 steps",
    );
    let blade = Item {
        plus: 1,
        ..item(13, BLADE, 1)
    };
    let left = scene.held();
    assert_eq!(unnumbered(&left[A].0), [blade, item(14, ELIXIR, 1)]);

    // The store has it all too.
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

#[test]
fn the_chance_falls_with_the_plus() {
    let refdata = refdata();
    let row = |ref_id| refdata.item(ref_id).unwrap();
    let chances = |elixir, powder: Option<u32>, luck| -> Vec<u8> {
        let chance = |plus| chance(row(elixir), powder.map(row), plus, || luck, 0);
        (0..=12).chain([249]).map(chance).collect()
    };
    let alone = [50, 40, 30, 19, 17, 17, 17, 17, 17, 12, 12, 12, 12, 12];
    assert_eq!(chances(ELIXIR, None, false), alone);
    let with_powder = [100, 70, 50, 27, 25, 24, 23, 23, 23, 18, 16, 14, 14, 14];
    assert_eq!(chances(ELIXIR, Some(POWDER), false), with_powder);
    let with_luck = [100, 75, 55, 32, 30, 29, 28, 28, 28, 23, 21, 19, 19, 19];
    assert_eq!(chances(ELIXIR, Some(POWDER), true), with_luck);
    // The weak elixir has 5 from +9 on, but no chance is below 10. The Nasrun
    // one has 80 at +0 and the powder 50.
    assert_eq!(chances(WEAK_ELIXIR, None, false)[7..], [10; 7]);
    assert_eq!(chances(WEAK_ELIXIR, None, true)[9..], [10; 5]);
    assert_eq!(chances(NASRUN_ELIXIR, Some(POWDER), false)[0], 100);
}

/// A failure takes all of the plus. From +5 on half of the failures take the item
/// with it, but never one of the item mall, and all others some of its durability.
#[test]
fn what_a_failure_costs() {
    let mut scene = scene(&[]);
    let mut outcomes = |ref_id, elixir, plus| {
        let equipment = Item {
            plus,
            ..item(13, ref_id, 1)
        };
        let mut outcomes = BTreeMap::new();
        for _ in 0..200 {
            let left = fused(&mut scene, equipment, elixir);
            let left = left.map(|left| (left.plus, left.max_durability_cut > 0));
            *outcomes.entry(left).or_insert(0) += 1;
        }
        outcomes.into_iter().unzip::<_, _, Vec<_>, Vec<_>>()
    };
    let (left, _) = outcomes(BLADE, ELIXIR, 4);
    assert_eq!(left, [Some((0, false)), Some((5, false))]);
    let (left, times) = outcomes(NASRUN, NASRUN_ELIXIR, 5);
    assert_eq!(left, [Some((0, false)), Some((6, false))], "{times:?}");
    let (left, times) = outcomes(BLADE, ELIXIR, 5);
    assert_eq!(left, [None, Some((0, true)), Some((6, false))]);
    // 17 in a hundred succeed.
    let near = |times: i32, expected: i32| (times - expected).abs() < 25;
    assert!(
        near(times[0], 83) && near(times[1], 83) && near(times[2], 34),
        "{times:?}"
    );
}

/// The blade that a failure on +5 spares loses 36 to 49 percent of its 69 points
/// for good. Its record names the loss and has the points that are left.
#[test]
fn a_spared_blade_lost_durability_for_good() {
    let mut scene = scene(&[]);
    let blade = Item {
        plus: 5,
        ..item(13, BLADE, 1)
    };
    let mut losses = BTreeSet::new();
    for _ in 0..1000 {
        run(&mut scene, &[blade, item(14, ELIXIR, 1)], elixir);
        let left = scene.character(A).bag.first();
        let percent = left.map_or(0, |left| left.max_durability_cut);
        if percent == 0 {
            frames(&mut scene.world, scene.who[A].0);
            continue;
        }
        let points = 69 - 69 * u32::from(percent) / 100;
        let told = format!(
            "
            A< B150 01 02 00 0D 00 00000000 6B000000 00 0000000000000000 {points:02X}000000 01 03000000 {percent:02X}000000 0100 0200
            A< B034 01 0F 0E 04
            "
        );
        scene.told(&told, "a failure");
        losses.insert(percent);
        if losses.len() == 14 {
            break;
        }
    }
    assert!(losses.into_iter().eq(36..=49));

    // The store has the loss of the last one too.
    let left = scene.held();
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

/// The first three refusals and the silence at the end were captured
/// [V capture, peer vSRO].
#[test]
fn what_is_refused_at_once() {
    let mut scene = scene(&[
        item(13, BLADE, 1),
        item(14, ELIXIR, 1),
        item(15, ELIXIR, 1),
        item(16, POTION, 1),
        item(17, ADVANCED_ELIXIR, 1),
        item(18, MAGIC_CUBE, 1),
        item(19, TRADER_SUIT, 1),
        item(20, EVENT_NASRUN, 1),
        Item {
            plus: 250,
            ..item(21, BLADE, 1)
        },
    ]);
    for (slots, code) in [
        ("00", "1354"),
        ("01 0C", "1454"),
        ("01 46", "0300"),
        ("01 70", "1454"),
        ("02 0E 0D", "0854"),
        ("02 13 0E", "0854"),
        ("02 14 0E", "0F54"),
        ("02 15 0E", "0F54"),
        ("02 0D 10", "1054"),
        ("02 0D 11", "1054"),
        ("02 0D 12", "0754"),
        ("03 0D 0E 0F", "1254"),
        ("02 0D 0D", "1254"),
    ] {
        scene.play(&format!("A> 7150 02 03 {slots}\nA< B150 02 {code}"));
    }
    scene.play("A> 7150 02 06 01 46");
}

/// Whether the items go together shows when the fuse runs. If they do not,
/// nothing is used up.
#[test]
fn what_is_refused_when_it_runs() {
    let mut scene = scene(&[]);
    let blade = item(13, BLADE, 1);
    let others = [
        (vec![blade], 0x5407_u16),
        (vec![blade, item(14, ARMOUR_ELIXIR, 1)], 0x5409),
        (
            vec![blade, item(14, ELIXIR, 1), item(15, POWDER_2, 1)],
            0x540A,
        ),
    ];
    for (bag, code) in others {
        let [low, high] = code.to_le_bytes();
        assert_eq!(fuse(&mut scene, &bag), [(0xB150, vec![2, low, high])]);
        assert_eq!(unnumbered(&scene.character(A).bag), bag);
    }
    // The elixir names the European kinds of armour in its `Param5`.
    assert!(fused(&mut scene, item(13, ROBE, 1), ARMOUR_ELIXIR).is_some());
}

#[test]
fn a_fuse_can_be_dropped_until_its_third_beat() {
    let mut scene = sure();
    scene.play("A> 7150 01");
    scene.play(FUSE);
    steps(&mut scene.world, 89);
    scene.play(
        "
        A> 7150 01
        A< B150 01 01
        ",
    );
    steps(&mut scene.world, 121);
    scene.told("", "a dropped fuse");

    scene.play(FUSE);
    steps(&mut scene.world, 90);
    scene.play("A> 7150 01");
    steps(&mut scene.world, 30);
    assert_eq!(scene.character(A).bag[0].plus, 1);
}

#[test]
fn a_second_fuse_is_refused_and_drops_the_first() {
    let mut scene = sure();
    scene.play(FUSE);
    scene.play(&format!("{FUSE}\nA< B150 02 1254"));
    steps(&mut scene.world, 120);
    scene.told("", "both");
}

#[test]
fn who_dies_drops_its_fuse() {
    let mut scene = sure();
    let (session, uid) = scene.who[A];
    let held = scene.held();
    scene.play(FUSE);
    steps(&mut scene.world, 100);
    scene.world.act(|world| assert!(kill(world, uid)));
    let told = frames(&mut scene.world, session);
    assert!(told.contains(&(0xB150, vec![1, 1])));
    steps(&mut scene.world, 20);
    assert_eq!(scene.held(), held);
}

/// Whether what lies in slot 14 can be moved.
fn moves(scene: &mut Scene) -> bool {
    let session = scene.who[A].0;
    scene.world.take_events();
    let there = bytes::Bytes::from_static(&[0, 14, 30, 1, 0]);
    scene.world.receive(session, 0x7034, there);
    let refused = Event::Rejected {
        session,
        opcode: 0x7034,
        len: 5,
        reason: Reason::Forbidden,
    };
    scene.world.take_events() != [refused]
}

/// Until the fuse ran, its items cannot be moved.
#[test]
fn the_items_of_a_fuse_stay_where_they_are() {
    let mut scene = sure();
    scene.play(FUSE);
    assert!(!moves(&mut scene));
    steps(&mut scene.world, 120);
    assert!(moves(&mut scene));
}
