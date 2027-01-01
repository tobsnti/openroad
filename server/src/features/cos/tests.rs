mod bag;
mod battle;
mod border;
mod captive;
mod cure;
mod fetch;
mod follow;
mod growth;
mod hunger;
mod mercenary;
mod name;
mod pets;
mod potion;
mod rent;
mod transport;

use std::collections::BTreeSet;
use std::path::Path;

use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind};
use packets::agent::ingame::{LogoutRequest, LOGOUT_MODE_EXIT};

use super::scroll::may_call;
use crate::features::combat::api::{engage, kill};
use crate::features::movement::api::sit;
use crate::features::murder::testing::guilty;
use crate::features::testing::scene::{itemdata, Scene};
use crate::features::testing::transport::add_transport;
use crate::features::testing::{
    character, depart, enter, frames, horse_row, opcodes, row, send, shard, steps, teleport, HORSE,
    REGION,
};
use crate::features::travel::api::{start_scroll, Destination};
use crate::outfit;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::tick::STEPS_PER_SECOND;

/// ITEM_COS_C_HORSE1, and scrolls that call by the user's level and a
/// transporter: their refs, levels, and what stands beside `Param1` and `Param2`
/// in the user's itemdata.
const SCROLLS: [(u32, &str, &str, &str); 3] = [
    (2137, "10", "COS_C_HORSE1", "xxx"),
    (
        22932,
        "5",
        "COS_C_OSTRICH",
        "5,10,20,30,45,60,75,90,105,120",
    ),
    (2143, "20", "COS_T_COW1", "xxx"),
];
/// The slots the scrolls lie in, three of each.
const HORSE_SCROLL: u8 = 0x17;
const OSTRICH_SCROLL: u8 = 0x18;
const TRANSPORT_SCROLL: u8 = 0x19;

fn refdata() -> RefData {
    let mut refdata = itemdata();
    let scrolls = SCROLLS.map(|(id, level, name, levels)| {
        let id = id.to_string();
        let type_ids = [(9, "3"), (10, "3"), (11, "3"), (12, "2")];
        let rest = [(1, &*id), (33, level), (119, name), (121, levels)];
        row(161, &[&type_ids[..], &rest[..]].concat())
    });
    refdata.add_items(&scrolls.join("\n")).unwrap();
    let ostriches = [("23230", "COS_C_OSTRICH_5"), ("23231", "COS_C_OSTRICH_10")];
    let ostriches = ostriches.map(|(id, name)| {
        let type_ids = [(9, "1"), (10, "2"), (11, "3"), (12, "1")];
        row(
            105,
            &[&type_ids[..], &[(1, id), (2, name), (59, "726")][..]].concat(),
        )
    });
    refdata.add_characters(&horse_row()).unwrap();
    refdata.add_characters(&ostriches.join("\n")).unwrap();
    add_transport(&mut refdata, "99");
    refdata
}

/// Hero with the scrolls, and Ada beside.
fn scene() -> Scene {
    let slots = [HORSE_SCROLL, OSTRICH_SCROLL, TRANSPORT_SCROLL];
    let scrolls = slots.into_iter().zip(SCROLLS);
    let hero = Character {
        bag: scrolls.map(|(slot, s)| Item::new(slot, s.0, 3)).collect(),
        ..character("Hero", 969.0, 1419.0)
    };
    let cast = vec![hero, character("Ada", 979.0, 1419.0)];
    let (world, who) = shard(refdata(), |_| {}, cast);
    Scene { world, who }
}

/// [`scene`] with Hero in the saddle, and the unique id of his horse.
fn riding() -> (Scene, u32) {
    let mut scene = scene();
    let horse = scene.world.next_uid() + 1;
    play(&mut scene, horse, CALL);
    (scene, horse)
}

/// `script` with the unique id `horse` for `{horse}`.
fn named(horse: u32, script: &str) -> String {
    script.replace("{horse}", &format!("{:08X}", horse.swap_bytes()))
}

fn play(scene: &mut Scene, horse: u32, script: &str) {
    scene.play(&named(horse, script));
}

/// The frames of 2026-08-18 10:49 at the vSRO server [V capture, peer vSRO],
/// with the places and ids of this world. What a second client is sent no
/// capture shows [U]. Every x and z is in two halves, because in one piece it
/// looks like an address to `scripts/check_re_addresses.py`.
const CALL: &str = "
    A> 704C 17 EC11
    A< B04C 01 17 0200 EC11
    A< 305C {A} 59080000
    A< 3015 8F080000 {horse} A861 0040 7244 00000000 0060 B144 0000
            00 01 00 0000 01 00 00 00 00003442 0000B442 0000C842 00 00 01
    A< 30BF {horse} 01 03
    A< 30C8 {horse} 8F080000 D7030000 D7030000 00
    A< 30D0 {horse} 00003442 0000B442
    A< B0CB 01 {A} 01 {horse}
    B< 305C {A} 59080000
    B< 3015 8F080000 {horse} A861 0040 7244 00000000 0060 B144 0000
            00 01 00 0000 01 00 00 00 00003442 0000B442 0000C842 00 00 01
    B< 30BF {horse} 01 03
    B< 30D0 {horse} 00003442 0000B442
    B< B0CB 01 {A} 01 {horse}
";

/// The horse walks and turns for its rider. Out of the saddle, Hero is as fast
/// as before, and the horse is gone.
#[test]
fn a_scroll_calls_a_horse_that_is_ridden_until_its_rider_gets_off() {
    let (mut scene, horse) = riding();
    let ride = "
        A> 70C5 {horse} 01 01 A861 C304 0000 8B05
        A< B021 {horse} 01 A861 C304 0000 8B05 00
        B< B021 {horse} 01 A861 C304 0000 8B05 00
        A> 7021 01 A861 2304 0000 8B05
        A> 7024 0080
    ";
    play(&mut scene, horse, ride);
    let one_second = STEPS_PER_SECOND;
    steps(&mut scene.world, one_second);
    assert_eq!(scene.character(0).position.x, 969.0 + 90.0);
    let get_off = "
        A> 70CB 00 {horse}
        A< B023 {horse} A861 0060 8444 00000000 0060 B144 0000
        A< 30D0 {A} 00008041 00004842
        A< 3016 {horse}
        A< 30C9 {horse} 01
        A< B0CB 01 {A} 00 {horse}
        B< B023 {horse} A861 0060 8444 00000000 0060 B144 0000
        B< 30D0 {A} 00008041 00004842
        B< 3016 {horse}
        B< B0CB 01 {A} 00 {horse}
        A> 70C5 {horse} 04 0080
        A> 7024 0080
        A< B024 {A} 0080
        B< B024 {A} 0080
    ";
    play(&mut scene, horse, get_off);
}

/// Who comes near is shown the horse before the record that names it, and its
/// rider in the saddle at the horse's speeds. Whom they ride away from loses
/// both.
#[test]
fn a_rider_and_its_horse_come_and_go_together() {
    let (mut scene, horse) = riding();
    let (hero, ada) = (scene.who[0].1, scene.who[1].0);
    let world = &mut scene.world;
    scene.who[1].1 = teleport(world, ada, 1000.0, 1419.0);
    let sent = frames(world, ada);
    let tables = world.refdata().spawn_tables();
    let shown = sent.iter().filter(|frame| frame.0 == 0x3015);
    let mut shown = shown.map(|(_, body)| parse_single_spawn(body, &tables).unwrap().0);
    let [first, second] = [(); 2].map(|()| shown.next().expect("a horse and its rider"));
    assert_eq!((first.unique_id, second.unique_id), (horse, hero));
    assert_eq!(second.state.unwrap().run_speed, 90.0);
    let SpawnKind::Player {
        riding, riding_uid, ..
    } = second.kind
    else {
        panic!("Hero is a player");
    };
    assert_eq!((riding, riding_uid), (1, Some(horse)));

    frames(&mut scene.world, scene.who[0].0);
    let at = &mut scene.character_mut(0).position;
    (at.region, at.x) = (REGION + 1, 1915.0);
    let ride_away = "
        A> 70C5 {horse} 01 01 AA61 0500 0000 8B05
        A< B021 {horse} 01 AA61 0500 0000 8B05 00
        B< B021 {horse} 01 AA61 0500 0000 8B05 00
    ";
    play(&mut scene, horse, ride_away);
    steps(&mut scene.world, STEPS_PER_SECOND);
    let gone = "
        A< 3016 {B}
        B< 3016 {A}
        B< 3016 {horse}
    ";
    scene.told(&named(horse, gone), "a ride two regions on");
}

/// The scroll is not used up. In turn: a fight, a murder, a job missing, a dungeon, a
/// change of the cape and of the suit, a character that sits, a working return scroll
/// and a level too low; each is asked before those that hold already. Then the saddle.
#[test]
fn a_scroll_that_calls_nothing_says_why_and_is_kept() {
    let refused = |scene: &mut Scene, slot: u8, code: &str| {
        for (session, _) in scene.who.clone() {
            frames(&mut scene.world, session);
        }
        let before = scene.held();
        scene.play(&format!("A> 704C {slot:02X} EC11\nA< B04C 02 {code}"));
        assert_eq!(scene.held(), before);
    };
    let mut scene = scene();
    let uid = scene.who[0].1;
    scene.character_mut(0).level = 20;
    engage(&mut scene.world, uid);
    refused(&mut scene, HORSE_SCROLL, "7818");
    guilty(&mut scene.world, uid, 1);
    refused(&mut scene, HORSE_SCROLL, "7618");
    refused(&mut scene, TRANSPORT_SCROLL, "4918");
    scene.character_mut(0).position.region = 0x8001;
    refused(&mut scene, TRANSPORT_SCROLL, "7918");
    for (change, code) in [(outfit::CAPE, "AD18"), (outfit::SUIT, "9D18")] {
        outfit::break_off(&mut scene.world, uid);
        outfit::begin(&mut scene.world, uid, change, |_, _| {});
        refused(&mut scene, TRANSPORT_SCROLL, code);
    }
    sit(&mut scene.world, uid);
    refused(&mut scene, TRANSPORT_SCROLL, "0500");
    for (to, code) in [
        (Destination::Point(8), "0500"),
        (Destination::ReturnPoint, "6918"),
    ] {
        start_scroll(&mut scene.world, uid, 60_000, to);
        refused(&mut scene, TRANSPORT_SCROLL, code);
    }
    scene.character_mut(0).level = 9;
    refused(&mut scene, TRANSPORT_SCROLL, "6C18");

    let (mut scene, _) = riding();
    scene.character_mut(0).level = 20;
    refused(&mut scene, TRANSPORT_SCROLL, "5C18");
}

#[test]
fn who_logs_out_calls_nothing() {
    let mut scene = scene();
    let hero = scene.who[0].0;
    let mode = LOGOUT_MODE_EXIT;
    send(&mut scene.world, hero, LogoutRequest { mode });
    frames(&mut scene.world, hero);
    scene.play("A> 704C 17 EC11\nA< B04C 02 6B18");
}

/// Hero is of level 10, and 20 is not reached.
#[test]
fn a_scroll_with_levels_calls_the_highest_one_reached() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    scene
        .world
        .receive(hero, 0x704C, vec![OSTRICH_SCROLL, 0xEC, 0x11].into());
    let mount = scene.world.mount(uid);
    assert_eq!(mount.map(|mount| mount.ref_id), Some(23231));
}

/// The 24 scrolls for mounts in the user's data find a model at every level they
/// may be used at. Of the other 20 of their kind 19 call transporters and one, that
/// for a monster, calls nothing here.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
fn the_users_scrolls_find_their_mounts() {
    let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
    let refdata = RefData::load(Path::new(&dir)).unwrap();
    let scrolls = refdata.items().0.iter();
    let scrolls = scrolls.filter(|(_, row)| row.type_ids() == Some((3, 3, 3, 2)));
    let scrolls: Vec<(u32, u32)> = scrolls
        .map(|(id, row)| (*id as u32, row.required_level().unwrap_or(1)))
        .collect();
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let uid = cast[0].1;
    let (mut mounts, mut transporters) = (BTreeSet::new(), BTreeSet::new());
    let mut nothing = BTreeSet::new();
    for level in 1..=140 {
        world.player_mut(uid).unwrap().character.level = level;
        for (scroll, _) in scrolls.iter().filter(|(_, least)| *least <= level.into()) {
            match may_call(&world, uid, *scroll) {
                Ok(()) => mounts.insert(*scroll),
                Err(0x1849) => transporters.insert(*scroll),
                Err(5) => nothing.insert(*scroll),
                other => panic!("{scroll} at level {level}: {other:?}"),
            };
        }
    }
    assert_eq!(
        (mounts.len(), transporters.len(), nothing.len()),
        (24, 19, 1)
    );
    assert!(mounts.is_disjoint(&transporters));
}

/// The horse has the HP it had, and a new unique id like its rider. It is gone
/// with the session that ends, and nothing of it is there at the next login.
#[test]
fn a_horse_comes_along_to_another_place_and_does_not_outlive_the_session() {
    let (mut scene, _) = riding();
    let (session, uid) = scene.who[0];
    let world = &mut scene.world;
    world.mount_mut(uid).unwrap().hp = 500;
    let uid = teleport(world, session, 1000.0, 1419.0);
    scene.who[0].1 = uid;
    let mount = world.mount(uid).expect("in the saddle");
    assert_eq!((mount.ref_id, mount.hp), (HORSE, 500));
    let sent = frames(world, session);
    let hp = sent.iter().find(|frame| frame.0 == 0x30C8).unwrap();
    assert_eq!(hp.1[8..16], [0xF4, 1, 0, 0, 0xD7, 3, 0, 0]);
    let seated = [0x3015, 0x30BF, 0x30C8, 0x30D0, 0xB0CB];
    let sent = opcodes(&sent);
    assert!(sent.windows(5).any(|five| five == seated), "{sent:04X?}");

    frames(world, scene.who[1].0);
    world.disconnect(session);
    let gone = "
        B< 30D0 {A} 00008041 00004842
        B< 3016 {horse}
        B< B0CB 01 {A} 00 {horse}
        B< 3016 {A}
    ";
    scene.told(&named(mount.uid, gone), "the end of Hero's session");
    let (session, uid) = enter(&mut scene.world, "Hero");
    assert_eq!(scene.world.mount(uid), None);
    assert!(!opcodes(&frames(&mut scene.world, session)).contains(&0xB0CB));
}

/// Who is cut off on the way to the other place does not find it at the next
/// login either.
#[test]
fn a_horse_does_not_wait_for_who_is_cut_off_on_the_way() {
    let (mut scene, _) = riding();
    let (session, uid) = scene.who[0];
    depart(&mut scene.world, uid);
    scene.world.disconnect(session);
    let (_, uid) = enter(&mut scene.world, "Hero");
    assert!(!scene.world.rides(uid));
}

/// 0x70C6 ends the ride like 0x70CB, and its sender is answered. Neither does
/// anything without a horse, or for one that is not the sender's.
#[test]
fn a_rider_sends_its_horse_away_and_nobody_elses() {
    let (mut scene, horse) = riding();
    let script = "
        B> 70C6 {horse}
        B< B0C6 02 0500
        B> 70CB 00 {horse}
        B< B0CB 02 0500
        B> 70CB 01 {horse}
        B< B0CB 02 0700
        A> 70CB 01 {horse}
        A< B0CB 02 0500
        A> 70CB 01 00000000
        A< B0CB 02 0300
        A> 70C6 {horse}
        A< 30D0 {A} 00008041 00004842
        A< 3016 {horse}
        A< 30C9 {horse} 01
        A< B0CB 01 {A} 00 {horse}
        A< B0C6 01
        B< 30D0 {A} 00008041 00004842
        B< 3016 {horse}
        B< B0CB 01 {A} 00 {horse}
        A> 70C6 {horse}
        A< B0C6 02 0500
    ";
    play(&mut scene, horse, script);
}

/// Who asks to log out keeps its horse until it leaves.
#[test]
fn who_dies_is_out_of_the_saddle() {
    let (mut scene, _) = riding();
    let (session, uid) = scene.who[0];
    scene.world.receive(session, 0x7005, vec![1].into());
    assert!(scene.world.rides(uid));
    frames(&mut scene.world, session);
    assert!(kill(&mut scene.world, uid));
    assert_eq!(scene.world.mount(uid), None);
    let sent = opcodes(&frames(&mut scene.world, session));
    assert!(
        sent.starts_with(&[0x30D0, 0x3016, 0x30C9, 0xB0CB, 0x3011]),
        "{sent:04X?}"
    );
}

/// In the saddle nobody attacks, casts or opens a stall [F OpenVSRO,
/// 3fd41c714].
#[test]
fn a_rider_neither_fights_nor_sells() {
    let (mut scene, horse) = riding();
    let script = "
        A> 7074 01 01 01 {B}
        A< B074 03 00 0440
        A> 7074 01 04 02000000 00
        A< B074 03 00 0440
        A> 70B1 0400 53686F70
        A< B0B1 02 343C
    ";
    play(&mut scene, horse, script);
}

/// 15 of 983 HP every 4 s [F OpenVSRO, 3fd41c714], up to all of them.
#[test]
fn a_horse_recovers_where_it_stands() {
    let (mut scene, horse) = riding();
    let uid = scene.who[0].1;
    let hp = |scene: &Scene| scene.world.mount(uid).unwrap().hp;
    let four_seconds = 4 * STEPS_PER_SECOND;
    scene.world.mount_mut(uid).unwrap().hp = 960;
    steps(&mut scene.world, four_seconds);
    assert_eq!(hp(&scene), 975);
    let told = "A< 3057 {horse} 1000 07 CF030000 00000000 00000000";
    scene.told(&named(horse, told), "4 s");
    steps(&mut scene.world, four_seconds);
    assert_eq!(hp(&scene), 983);
    frames(&mut scene.world, scene.who[0].0);
    steps(&mut scene.world, four_seconds);
    scene.told("", "4 s without a loss");
}
