//! The transports: who calls one and gets on it, where it goes, and where its goods fall.

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::{MovementRequest, BODY_STATE_GM_INVINCIBLE, BODY_STATE_NONE};
use packets::agent::pet::{CosKind, PetMountRequest, PetTerminateRequest, TransportSellRequest};
use packets::agent::prelude::{SelectEntityRequest, TalkRequest};

use super::super::scroll::may_call;
use super::super::transport::{call, send_away};
use super::pets::play;
use crate::companion::Task;
use crate::features::combat::api::{choose, engage, kill, strike};
use crate::features::movement::api::dismount;
use crate::features::progress::api::gain;
use crate::features::testing::fight::{hide, lair, learn_one, HIDING, MANGNYANG};
use crate::features::testing::scene::{itemdata, Scene, TRADE_GOOD};
use crate::features::testing::transport::{
    add_cow, add_transport, call_transport, load, transport_is_out, COW, COW_SCROLL, SUITS,
};
use crate::features::testing::{
    character, enter, frames, npc_row, on_store, opcodes, record, row, send, shard, steps,
    teleport, unnumbered, REGION,
};
use crate::outfit::SUIT_SLOT;
use crate::placed::{Dropped, STABLE};
use crate::refdata::RefData;
use crate::store::{Character, Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

fn refdata() -> RefData {
    let mut refdata = itemdata();
    add_transport(&mut refdata, "99");
    refdata
}

/// Hero, a trader.
fn hero() -> Character {
    Character {
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        ..character("Hero", 969.0, 1419.0)
    }
}

/// Hero, and Ada beside.
fn scene() -> Scene {
    let cast = vec![hero(), character("Ada", 979.0, 1419.0)];
    let (world, who) = shard(refdata(), |_| {}, cast);
    Scene { world, who }
}

/// [`scene`] with Hero's transport beside him, which carries `goods`, and its unique id.
fn scene_with(goods: Vec<Item>) -> (Scene, u32) {
    let mut scene = scene();
    let transport = transport_is_out(&mut scene.world, scene.who[0], goods);
    let ada = scene.who[1].0;
    frames(&mut scene.world, ada);
    (scene, transport)
}

fn goods() -> Vec<Item> {
    vec![Item::new(0, TRADE_GOOD, 30), Item::new(5, TRADE_GOOD, 7)]
}

/// How many goods lie on the ground, by their stacks. Anybody may have them.
fn on_ground(world: &World) -> Vec<u16> {
    let stacks = world.ground_items().map(|(_, lies)| match lies.what {
        Dropped::Item(item) if item.ref_id == TRADE_GOOD && lies.owner.is_none() => item.count,
        _ => panic!("nothing else fell"),
    });
    let mut stacks: Vec<u16> = stacks.collect();
    stacks.sort_unstable();
    stacks
}

/// Hero's suit does not come off as long as his transport is out.
#[test]
fn a_transport_keeps_its_owner_in_the_suit() {
    let (mut scene, _) = scene_with(Vec::new());
    scene.play("A> 7034 00 08 20 0000\nA< B034 02 5A18");
}

/// A Mangnyang that attacks of itself goes for Hero's transport, which stands nearer than
/// he does, but not while he is invincible.
#[test]
fn a_monster_goes_for_a_transport() {
    type Body = fn(&World, u32) -> u8;
    let bodies: [(Body, bool); 2] = [
        (|_, _| BODY_STATE_NONE, true),
        (|_, _| BODY_STATE_GM_INVINCIBLE, false),
    ];
    for (body, struck) in bodies {
        let mut refdata = lair(MANGNYANG, "0");
        add_transport(&mut refdata, "99");
        let tactics = &mut refdata.nests[0].tactics;
        (tactics.sight, tactics.aggressive) = (100.0, true);
        let (mut world, who) = shard(refdata, |r| r.dimension("body", body), vec![hero()]);
        let cow = transport_is_out(&mut world, who[0], Vec::new());
        world.companion_mut(cow).unwrap().position.x = 975.0;
        steps(&mut world, 10 * STEPS_PER_SECOND);
        assert_eq!(world.companion(cow).unwrap().hp < 1000, struck);
    }
}

/// A Mangnyang strikes Hero's transport, and he goes 100 units on: it follows him. One
/// that has an attack, as two of the user's have, strikes back until he is away.
#[test]
fn a_struck_transport_goes_on_after_its_owner() {
    for attack in ["0", "160"] {
        let mut refdata = lair(MANGNYANG, "0");
        add_transport(&mut refdata, "99");
        add_cow(&mut refdata, "99", attack);
        let (mut world, who) = shard(refdata, |_| {}, vec![hero()]);
        let cow = transport_is_out(&mut world, who[0], Vec::new());
        let mob = world.monsters().next().unwrap().0;
        let bite = choose(&mut world, mob, 0.0).unwrap();
        strike(&mut world, mob, cow, bite);
        let task = world.companion(cow).unwrap().task;
        assert_eq!(task == Task::Fights(mob), attack != "0");

        let there = vec![1, 0xA8, 0x61, 0x2D, 4, 0, 0, 0x8B, 5];
        world.receive(who[0].0, 0x7021, there.into());
        steps(&mut world, 10 * STEPS_PER_SECOND);
        let at = world.companion(cow).unwrap().position;
        assert!(at.x > 1039.0, "with the attack {attack} it is at {}", at.x);
    }
}

/// Whoever sees a transport is not told that it came or went when its owner gets off and
/// on. On its own legs it follows.
#[test]
fn a_transport_stays_where_its_owner_gets_off() {
    let mut scene = scene();
    let (uid, ada) = (scene.who[0].1, scene.who[1].0);
    let cow = call_transport(&mut scene.world, scene.who[0]);
    let shown = record(&mut scene.world, ada, cow).kind;
    let SpawnKind::Cos {
        kind, owner_uid, ..
    } = shown
    else {
        panic!("a transport is a COS");
    };
    assert_eq!((kind, owner_uid), (CosKind::Transport, Some(uid)));
    let get_off = "
        A> 70CB 00 {pet}
        A< 30D0 {A} 00008041 00004842
        A< B0CB 01 {A} 00 {pet}
        B< 30D0 {A} 00008041 00004842
        B< B0CB 01 {A} 00 {pet}
    ";
    play(&mut scene, cow, get_off);

    let walk = "
        A> 7021 01 A861 2D04 0000 8B05
        A< B021 {A} 01 A861 2D04 0000 8B05 00
        B< B021 {A} 01 A861 2D04 0000 8B05 00
    ";
    play(&mut scene, cow, walk);
    steps(&mut scene.world, 10 * STEPS_PER_SECOND);
    let hero = scene.who[0].0;
    let there = scene.world.companion(cow).unwrap().position;
    assert!(there.x > 1039.0, "it stands at {}", there.x);
    let get_on = PetMountRequest {
        mount_state: 1,
        cos_unique_id: cow,
    };
    send(&mut scene.world, hero, get_on);
    assert_eq!(scene.world.mount(uid).unwrap().uid, cow);
    assert!(scene.world.companion(cow).is_none());
    assert_eq!(scene.character(0).position.x, there.x);
    let seen = opcodes(&frames(&mut scene.world, ada));
    assert!(!seen.contains(&0x3015) && !seen.contains(&0x3016));
}

/// As its owner on foot does: past the first leg, until something else is asked for.
#[test]
fn a_transport_goes_on_in_a_direction() {
    let mut scene = scene();
    let cow = call_transport(&mut scene.world, scene.who[0]);
    let ada = scene.who[1].0;
    frames(&mut scene.world, ada);
    let north = "
        A> 70C5 {pet} 01 00 01 0040
        A< B021 {pet} 00 01 0040 01 A861 DA25 00000000 6E37
        B< B021 {pet} 00 01 0040 01 A861 DA25 00000000 6E37
    ";
    play(&mut scene, cow, north);
    // At 36 units a second from 1419, a leg would end at 3339, and a region does at 1920.
    steps(&mut scene.world, 60 * STEPS_PER_SECOND);
    let at = scene.character(0).position;
    assert_eq!((at.region, at.x), (REGION + 0x100, 969.0));
    assert!((at.z - 1659.0).abs() < 0.1, "{at:?}");
}

/// A thief calls one only where characters may fight.
#[test]
fn a_transport_is_for_a_trader_or_a_thief_who_has_none() {
    for (battlefield, thief) in [(0, Err(0x1895)), (1, Ok(()))] {
        let mut refdata = refdata();
        refdata
            .add_regions(&format!("{REGION}\t0\t0\tx\tx\t{battlefield}\t1\t-1\n"))
            .unwrap();
        let (world, who) = shard(refdata, |_| {}, vec![hero()]);
        let mut scene = Scene { world, who };
        let who = scene.who[0];
        let called_in = |scene: &mut Scene, suit: Option<u32>| {
            let suit = suit.map(|suit| Item::one(SUIT_SLOT, suit));
            scene.character_mut(0).equipment = suit.into_iter().collect();
            may_call(&scene.world, who.1, COW_SCROLL)
        };
        let in_suits = SUITS.map(|suit| called_in(&mut scene, Some(suit)));
        assert_eq!(in_suits, [Ok(()), thief, Err(0x1849)]);
        assert_eq!(called_in(&mut scene, None), Err(0x1849));
        transport_is_out(&mut scene.world, who, vec![]);
        assert_eq!(called_in(&mut scene, None), Err(0x185C));
    }
}

/// Each of the reasons is asked before those that hold already.
#[test]
fn who_does_not_get_on_is_told_why() {
    let (mut scene, cow) = scene_with(vec![]);
    let refused = |scene: &mut Scene, named: &str, code: &str| {
        let script = format!("A> 70CB 01 {named}\nA< B0CB 02 {code}");
        play(scene, cow, &script);
    };
    scene.character_mut(0).position.x += 31.0;
    refused(&mut scene, "{pet}", "0400");
    scene.character_mut(0).equipment = vec![Item::one(SUIT_SLOT, SUITS[2])];
    refused(&mut scene, "{pet}", "0A00");
    refused(&mut scene, "{A}", "0700");
    refused(&mut scene, "00000000", "0300");
    let uid = scene.who[0].1;
    engage(&mut scene.world, uid);
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    refused(&mut scene, "{pet}", "0B00");
}

/// The hidden neither get on one nor call one [F OpenVSRO, e404152d5].
#[test]
fn the_hidden_do_not_ride() {
    let mut refdata = refdata();
    let hiding = learn_one(&mut refdata, HIDING, false);
    let hero = Character {
        skills: vec![hiding],
        ..hero()
    };
    let (world, who) = shard(refdata, |_| {}, vec![hero]);
    let mut scene = Scene { world, who };
    let (session, uid) = scene.who[0];
    let cow = transport_is_out(&mut scene.world, (session, uid), vec![]);
    hide(&mut scene.world, session);
    assert_eq!(may_call(&scene.world, uid, COW_SCROLL), Err(0x187A));
    frames(&mut scene.world, session);
    play(&mut scene, cow, "A> 70CB 01 {pet}\nA< B0CB 02 0C00");
}

#[test]
fn an_owner_puts_the_goods_in_order() {
    let (mut scene, cow) = scene_with(goods());
    let script = "
        A> 7034 10 {pet} 05 13 0700
        A< B034 01 10 {pet} 05 13 0700
        A> 7034 10 {pet} 13 14 0700
        A< B034 02 0618
    ";
    play(&mut scene, cow, script);
    let slots = scene.world.cargo(scene.who[0].1).unwrap().items.iter();
    assert_eq!(slots.map(|item| item.slot).collect::<Vec<_>>(), [0, 19]);
}

/// From further away it gets one step far, and is told once. Back to its transport it may
/// go [F OpenVSRO, e404152d5].
#[test]
fn nobody_gets_further_than_1000_from_its_transport() {
    let (mut scene, cow) = scene_with(vec![]);
    let hero = scene.who[0].0;
    let walks = |scene: &mut Scene, by: f32| {
        let Position { region, x, z, .. } = scene.character(0).position;
        let (x, y, z) = ((x + by) as i32, 0, z as i32);
        let there = MovementRequest::ToLocation { region, x, y, z };
        send(&mut scene.world, hero, there);
        steps(&mut scene.world, STEPS_PER_SECOND);
        let told = frames(&mut scene.world, hero);
        told.into_iter()
            .filter(|(opcode, _)| *opcode == 0x30E7)
            .count()
    };
    scene.world.companion_mut(cow).unwrap().position.x -= 1200.0;
    let here = scene.character(0).position.x;
    assert_eq!(walks(&mut scene, 20.0), 1);
    let held = scene.character(0).position.x;
    assert!(held - here < 2.0);
    assert_eq!(walks(&mut scene, -20.0), 0);
    assert!(held - scene.character(0).position.x > 19.0);
}

/// So the original reckons them [F OpenVSRO, e404152d5] on a cow, which is a rare one: by
/// the pieces and by the least gold that a monster drops at the highest level of the owner,
/// 60 and 95 here.
#[test]
fn goods_count_by_their_number_and_the_level_of_the_owner() {
    let mut scene = scene();
    let uid = scene.who[0].1;
    transport_is_out(&mut scene.world, scene.who[0], Vec::new());
    let mut counts = |level: u8, pieces: u16| {
        let owner = scene.world.player_mut(uid).unwrap();
        owner.character.max_level = level;
        let goods = (pieces > 0).then(|| Item::new(0, TRADE_GOOD, pieces));
        load(&mut scene.world, uid, goods.as_slice());
        let cargo = scene.world.cargo(uid).unwrap();
        (cargo.scale, cargo.stage())
    };
    assert_eq!(counts(10, 0), (0, 0));
    assert_eq!(counts(10, 1), (3, 1));
    assert_eq!(counts(10, 200), (696, 2));
    assert_eq!(counts(20, 200), (442, 1));
    assert_eq!(counts(20, 1000), (2211, 5));
}

/// The original reckons them so [F OpenVSRO, e404152d5]: for a horse, a cow, which is a
/// rare one, and a rhinoceros of the silk shop, by the highest level of the owner.
#[test]
fn a_bag_has_slots_by_the_level_of_the_owner() {
    let mut refdata = refdata();
    for (id, name, silk) in [("2184", "COS_T_HORSE1", "0"), ("23268", "COS_T_RHINO", "1")] {
        let is = [(1, id), (2, name), (7, silk), (15, "1"), (59, "100")];
        let has = [(9, "1"), (10, "2"), (11, "3"), (12, "2"), (61, "177")];
        refdata
            .add_characters(&row(105, &[is, has].concat()))
            .unwrap();
    }
    refdata.add_level_gold("50\t200\t400\n140\t515\t1000");
    let (mut world, who) = shard(refdata, |_| {}, vec![character("Hero", 969.0, 1419.0)]);
    let uid = who[0].1;
    for (level, slots) in [
        (10, [15, 20, 21]),
        (50, [51, 69, 72]),
        (140, [133, 99, 177]),
    ] {
        world.player_mut(uid).unwrap().character.max_level = level;
        let sizes = [2184, COW, 23268].map(|transport| {
            call(&mut world, uid, transport, 100);
            let size = world.cargo(uid).unwrap().size;
            send_away(&mut world, uid);
            size
        });
        assert_eq!(sizes, slots, "at level {level}");
    }
}

/// Hero rises from level 10 to 20, and his cow carries 32 stacks instead of 20: he is told
/// (0x30C9 2), and what lies in its bag stays there. Without more slots he is told nothing.
#[test]
fn a_bag_grows_with_its_owner() {
    let mut refdata = refdata();
    let levels = (10..30).map(|level| format!("{level}\t1\t1\t0\t0\t24"));
    let levels: Vec<String> = levels.collect();
    refdata.add_levels(&levels.join("\r\n")).unwrap();
    let (mut world, who) = shard(refdata, |_| {}, vec![hero()]);
    let (session, uid) = who[0];
    let cow = transport_is_out(&mut world, who[0], goods());
    let mut rises = |levels: u32| {
        gain(&mut world, uid, uid, levels, 0);
        let told = frames(&mut world, session).into_iter();
        let bags = told.filter(|(opcode, _)| *opcode == 0x30C9);
        let bags: Vec<_> = bags.map(|(_, body)| body).collect();
        (bags, world.cargo(uid).unwrap().items.len())
    };
    let grown = [&cow.to_le_bytes()[..], &[2, 32, 0]].concat();
    assert_eq!(rises(10), (vec![grown], 2));
    assert_eq!(rises(1), (vec![], 2));
}

/// It stands beside its owner or is under it.
#[test]
fn the_goods_of_a_transport_that_is_sent_away_fall() {
    for ridden in [false, true] {
        let (mut scene, cow) = scene_with(goods());
        let (hero, uid) = scene.who[0];
        let get_on = PetMountRequest {
            mount_state: 1,
            cos_unique_id: cow,
        };
        if ridden {
            send(&mut scene.world, hero, get_on);
        }
        assert_eq!(scene.world.rides(uid), ridden);
        send(
            &mut scene.world,
            hero,
            PetTerminateRequest { unique_id: cow },
        );
        let told = frames(&mut scene.world, hero);
        assert_eq!(told.last(), Some(&(0xB0C6, vec![1])));
        assert_eq!(on_ground(&scene.world), [7, 30]);
        assert!(scene.world.cargo(uid).is_none() && !scene.world.rides(uid));
        assert!(scene.world.companion(cow).is_none());
    }
}

/// One that is empty, for the price in the user's data. Each of the reasons not to is
/// asked before those that hold already.
#[test]
fn a_stable_buys_a_transport_from_who_has_its_menu_open() {
    let mut refdata = refdata();
    refdata
        .add_characters(&npc_row(2007, "NPC_CH_HORSE"))
        .unwrap();
    let place = "2007\t25000\t980.0\t0.0\t1419.0\r\n";
    refdata.add_npcs(place).unwrap();
    let is = [(1, "2184"), (2, "COS_T_HORSE1"), (59, "100"), (61, "33")];
    let type_ids = [(9, "1"), (10, "2"), (11, "3"), (12, "2")];
    let unsalable = row(105, &[is, type_ids].concat());
    refdata.add_characters(&unsalable).unwrap();
    let trader = Character {
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, who) = shard(refdata, |_| {}, vec![trader]);
    let (hero, uid) = who[0];
    let (stable, _) = world.npcs().next().unwrap();
    let sells = |world: &mut World, kind: u8| {
        let npc_unique_id = stable;
        let sale = TransportSellRequest {
            npc_unique_id,
            kind,
        };
        send(world, hero, sale);
        frames(world, hero)
    };
    let refused = |code: u16| [(0xB0C7, [&[2][..], &code.to_le_bytes()].concat())];

    let cow = transport_is_out(&mut world, who[0], vec![]);
    assert_eq!(sells(&mut world, 3), [], "without a menu");
    send(&mut world, hero, SelectEntityRequest { unique_id: stable });
    let menu = TalkRequest {
        unique_id: stable,
        talk_flag: STABLE,
    };
    send(&mut world, hero, menu);
    frames(&mut world, hero);
    let get_on = PetMountRequest {
        mount_state: 1,
        cos_unique_id: cow,
    };
    send(&mut world, hero, get_on);
    frames(&mut world, hero);
    assert_eq!(sells(&mut world, 3), refused(0x4409));
    load(&mut world, uid, &goods());
    assert_eq!(sells(&mut world, 3), refused(0x440B));
    assert_eq!(sells(&mut world, 2), refused(5));

    world.cargo_mut(uid).unwrap().clear();
    let get_off = PetMountRequest {
        mount_state: 0,
        cos_unique_id: cow,
    };
    send(&mut world, hero, get_off);
    let sold = sells(&mut world, 3);
    assert_eq!(sold.last(), Some(&(0xB0C7, vec![1, 3])));
    assert_eq!(world.player(uid).unwrap().character.gold, 1080);
    assert_eq!(sells(&mut world, 3), refused(5));
    call(&mut world, uid, 2184, 100);
    frames(&mut world, hero);
    assert_eq!(sells(&mut world, 3), refused(0x440A));
}

#[test]
fn the_goods_of_a_dead_transport_fall() {
    let (mut scene, cow) = scene_with(goods());
    scene.world.companion_mut(cow).unwrap().hp = 0;
    steps(&mut scene.world, 1);
    assert_eq!(on_ground(&scene.world), [7, 30]);
    assert!(scene.world.cargo(scene.who[0].1).is_none());
}

/// The fight takes a mount without HP from under its rider.
#[test]
fn the_goods_of_a_transport_that_dies_under_its_rider_fall() {
    let mut scene = scene();
    let uid = scene.who[0].1;
    call_transport(&mut scene.world, scene.who[0]);
    load(&mut scene.world, uid, &goods());
    dismount(&mut scene.world, uid);
    steps(&mut scene.world, 1);
    assert_eq!(on_ground(&scene.world), [7, 30]);
    assert!(scene.world.cargo(uid).is_none());
}

/// A monster strikes when the dead of the step are gone already, so an owner may leave
/// before anybody sees to its transport.
#[test]
fn a_transport_that_just_died_does_not_come_along() {
    for on_foot in [true, false] {
        let mut scene = scene();
        let (hero, uid) = scene.who[0];
        if on_foot {
            let cow = transport_is_out(&mut scene.world, scene.who[0], goods());
            scene.world.companion_mut(cow).unwrap().hp = 0;
        } else {
            call_transport(&mut scene.world, scene.who[0]);
            load(&mut scene.world, uid, &goods());
            dismount(&mut scene.world, uid);
        }
        scene.world.disconnect(hero);
        assert_eq!(on_ground(&scene.world), [7, 30]);
        steps(&mut scene.world, 1);
        let (_, uid) = enter(&mut scene.world, "Hero");
        assert!(!scene.world.rides(uid));
    }
}

/// It is under its owner there, as hurt as it was.
#[test]
fn a_transport_goes_where_its_owner_goes() {
    let (mut scene, cow) = scene_with(goods());
    let hero = scene.who[0].0;
    scene.world.companion_mut(cow).unwrap().hp = 600;
    let came_along = |world: &World, uid| {
        let mount = world.mount(uid).unwrap();
        assert_eq!((mount.ref_id, mount.hp), (COW, 600));
        let cargo = world.cargo(uid).unwrap();
        assert_eq!(cargo.pet, mount.uid);
        assert_eq!(unnumbered(cargo.items), goods());
    };
    let uid = teleport(&mut scene.world, hero, 1000.0, 1419.0);
    came_along(&scene.world, uid);
    scene.world.disconnect(hero);
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let (_, uid) = enter(&mut world, "Hero");
    came_along(&world, uid);
}

/// Its owner falls off, and if that one leaves so, it dies too [F OpenVSRO, e404152d5].
#[test]
fn a_transport_does_not_outlive_an_owner_who_leaves_dead() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    let cow = call_transport(&mut scene.world, (hero, uid));
    load(&mut scene.world, uid, &goods());
    kill(&mut scene.world, uid);
    assert!(scene.world.companion(cow).is_some());
    assert_eq!(on_ground(&scene.world), Vec::<u16>::new());
    scene.world.disconnect(hero);
    assert_eq!(on_ground(&scene.world), [7, 30]);
    assert!(scene.world.companion(cow).is_none());
}
