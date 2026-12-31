//! A transport in a fight, by itself and under its rider: the states a hit brings, the pill
//! against them, and a hit that throws it.

use packets::agent::entity_spawn::{parse_group_spawn, SpawnedEntity};
use packets::agent::ingame::{EntitySpeedUpdate, MovementRequest};
use packets::agent::pet::{PetActionRequest, PetMountRequest};
use packets::agent::prelude::{ItemUseEffect, ItemUseRequest, BARS_FLAG_BAD_STATUS};
use packets::Packet;

use super::super::ailment::bring;
use super::super::blow::{choose, strike};
use super::super::knockdown::{fall, fell, lies};
use super::ailment::{bars, FIRE, FROST, FROSTBITE};
use super::knockdown::KNOCKDOWN;
use super::stun::STUN;
use crate::companion::Task;
use crate::features::testing::fight::{lair, learn, over, MANGNYANG};
use crate::features::testing::transport::{
    add_cow, add_transport, call_transport, transport_is_out, SUITS,
};
use crate::features::testing::{
    character, frames, of, row, send, shard, steps, teleport, wire, REGION,
};
use crate::outfit::SUIT_SLOT;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// ITEM_COS_P_CURE_ALL_01, which has 36 points against each state.
const PILL: u32 = 9226;

/// Hero, a trader, with his transport and a [`PILL`], and Ada, who sees both. The transport
/// has an attack, and its row keeps off 40 percent of a fire.
struct Scene {
    world: World,
    hero: (SessionId, u32),
    ada: (SessionId, u32),
    cow: u32,
    mob: u32,
    /// What it is hit with.
    skill: u32,
}

/// Hero sits on his transport if he `rides`, or else it stands beside him.
fn scene(skill: &str, rides: bool) -> Scene {
    let mut refdata = lair(MANGNYANG, "0");
    let skill = learn(&mut refdata, skill)[0];
    add_transport(&mut refdata, "99");
    add_cow(&mut refdata, "99", "160");
    let resists = row(81, &[(0, "7"), (7, "40")]);
    let text = |file: &str| match file {
        "refobjchar.tsv" => resists.as_str(),
        _ => "3915\t7",
    };
    refdata.add_resists(text).unwrap();
    let kind = [(1, "9226"), (9, "3"), (10, "3"), (11, "2"), (12, "7")];
    let points = [118, 120, 122, 124, 126].map(|param| (param, "36"));
    let pill = row(161, &[&kind[..], &points].concat());
    refdata.add_items(&pill).unwrap();
    let hero = Character {
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        bag: vec![Item::one(13, PILL)],
        ..character("Hero", 969.0, 1419.0)
    };
    let cast = vec![hero, character("Ada", 969.0, 1449.0)];
    let (mut world, who) = shard(refdata, |_| {}, cast);
    let cow = if rides {
        call_transport(&mut world, who[0])
    } else {
        transport_is_out(&mut world, who[0], Vec::new())
    };
    let mob = world.monsters().next().expect("it is placed").0;
    frames(&mut world, who[1].0);
    Scene {
        world,
        hero: who[0],
        ada: who[1],
        cow,
        mob,
        skill,
    }
}

impl Scene {
    /// A hit of the Mangnyang brings its state.
    fn is_hit(&mut self) {
        bring(&mut self.world, self.mob, self.cow, self.skill, 1);
    }

    /// Hero rides east.
    fn rides_on(&mut self) {
        let goes = PetActionRequest::Movement {
            pet_unique_id: self.cow,
            region: REGION,
            x: 1469,
            y: 0,
            z: 1419,
        };
        send(&mut self.world, self.hero.0, goes);
    }

    /// Hero walks 100 units east.
    fn walks_on(&mut self) {
        let x = self.world.player(self.hero.1).unwrap().character.position.x;
        let goes = MovementRequest::ToLocation {
            region: REGION,
            x: x as i32 + 100,
            y: 0,
            z: 1419,
        };
        send(&mut self.world, self.hero.0, goes);
    }
}

/// Who sees it is told the fire, which burns 13.5 s of its 22.5, and its owner its HP too.
/// The fire kills it.
#[test]
fn a_transport_burns() {
    let mut scene = scene(FIRE, false);
    scene.is_hit();
    let seen = bars(&over(&mut scene.world, scene.ada.0, 500));
    let told: Vec<_> = seen
        .iter()
        .map(|(step, bars)| (*step, bars.source, bars.flag, bars.bad_status))
        .collect();
    let states = BARS_FLAG_BAD_STATUS;
    let burns = [
        (1, 0x102, states, Some(8)),
        (13 * 30 + 15, 0x100, states, Some(0)),
    ];
    assert_eq!(told, burns);

    scene.is_hit();
    steps(&mut scene.world, 63);
    scene.world.companion_mut(scene.cow).unwrap().hp = 3;
    let both = [scene.hero.0, scene.ada.0];
    for session in both {
        frames(&mut scene.world, session);
    }
    steps(&mut scene.world, 1);
    let [his, hers] = both.map(|session| frames(&mut scene.world, session));
    let empty = (0x3057, of(scene.cow, &[2, 0, 5, 0, 0, 0, 0, 8, 0, 0, 0]));
    let dead = (0x30BF, of(scene.cow, &[0, 2]));
    assert_eq!(hers, [empty.clone(), dead.clone()]);
    assert_eq!(his[..3], [empty.clone(), empty, dead]);
}

/// The pill takes 27 s off a fire, so that this one is out. It is the transport that Ada sees it
/// work on.
#[test]
fn a_pill_puts_out_a_burning_transport() {
    let mut scene = scene(FIRE, false);
    scene.is_hit();
    steps(&mut scene.world, 30);
    frames(&mut scene.world, scene.ada.0);
    let given = ItemUseRequest::WithTarget {
        slot: 13,
        type_id: 0x396C,
        target: scene.cow,
    };
    send(&mut scene.world, scene.hero.0, given);
    let told = over(&mut scene.world, scene.ada.0, 2);
    let works = ItemUseEffect {
        unique_id: scene.cow,
        ref_id: PILL,
    };
    assert!(matches!(&told[0].1, Packet::ItemUseEffect(effect) if *effect == works));
    let seen = bars(&told);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1.bad_status, Some(0));
}

/// A frostbite halves the 36 units a second at which it carries Hero, and once he is off it
/// goes after him half as fast. He himself is as fast as ever on foot.
#[test]
fn a_frostbitten_transport_is_slow_with_its_rider_and_without() {
    let mut scene = scene(FROSTBITE, true);
    let (hero, uid) = scene.hero;
    scene.rides_on();
    scene.is_hit();
    steps(&mut scene.world, 30);
    let at = scene.world.player(uid).unwrap().character.position.x;
    assert!((at - 969.0 - 18.0).abs() < 0.1, "{at}");

    let get_off = PetMountRequest {
        mount_state: 0,
        cos_unique_id: scene.cow,
    };
    send(&mut scene.world, hero, get_off);
    assert_eq!(scene.world.player(uid).unwrap().run_speed, 50.0);
    scene.walks_on();
    steps(&mut scene.world, 90);
    let cow = scene.world.companion(scene.cow).unwrap();
    let speed = cow.speed;
    assert_eq!(cow.walk.expect("it follows him").speed, speed / 2.0);

    frames(&mut scene.world, scene.ada.0);
    steps(&mut scene.world, 225 - 30 - 90);
    let told = frames(&mut scene.world, scene.ada.0);
    let whole = EntitySpeedUpdate {
        unique_id: scene.cow,
        walk_speed: 24.0,
        run_speed: speed,
    };
    assert!(told.contains(&wire(whole)));
}

/// A frozen one stops, and carries Hero nowhere until it has thawed.
#[test]
fn a_frozen_transport_carries_nobody() {
    let mut scene = scene(FROST, true);
    let goes = |scene: &mut Scene| {
        scene.rides_on();
        scene.world.player(scene.hero.1).unwrap().walk.is_some()
    };
    assert!(goes(&mut scene));
    scene.is_hit();
    let stands = |_: &u32| {
        steps(&mut scene.world, 1);
        !goes(&mut scene)
    };
    let stood = (0..300).take_while(stands).count();
    assert_eq!(stood + 1, 88 + 45);
}

/// A stunned one neither strikes back nor goes after Hero, for the 5 s of the stun.
#[test]
fn a_stunned_transport_neither_fights_nor_follows() {
    for fights in [true, false] {
        let mut scene = scene(STUN, false);
        if fights {
            let bite = choose(&mut scene.world, scene.mob, 0.0).unwrap();
            strike(&mut scene.world, scene.mob, scene.cow, bite);
            let task = scene.world.companion(scene.cow).unwrap().task;
            assert_eq!(task, Task::Fights(scene.mob));
        } else {
            scene.walks_on();
        }
        scene.is_hit();
        let stands = |_: &u32| {
            steps(&mut scene.world, 1);
            let cow = scene.world.companion(scene.cow).unwrap();
            cow.walk.is_none() && cow.rests_until <= scene.world.steps()
        };
        let stood = (0..300).take_while(stands).count();
        assert!((149..165).contains(&stood), "{fights} {stood}");
    }
}

/// The record of `uid` in the group (0x3017, 0x3019) of all that stands around, which the
/// client of `session` was sent as its character arrived.
fn grouped(world: &mut World, session: SessionId, uid: u32) -> SpawnedEntity {
    let seen = frames(world, session);
    let mut pairs = seen.windows(2);
    let group = pairs.find(|pair| pair[0].0 == 0x3017 && pair[0].1[0] == 1);
    let [begin, records] = [0, 1].map(|at| &group.expect("something stands around")[at].1);
    let count = u16::from_le_bytes([begin[1], begin[2]]);
    let tables = world.refdata().spawn_tables();
    let shown = parse_group_spawn(records, true, count, &tables).spawns;
    let mut shown = shown.into_iter();
    let own = shown.find(|shown| shown.unique_id == uid);
    own.expect("it is in the group")
}

/// Who comes later is shown in what motion one stands, and at what pace it acts.
#[test]
fn who_comes_later_is_shown_the_state_of_a_transport() {
    for (state, motion, pace) in [(STUN, 9, 100.0), (FROST, 10, 100.0), (FROSTBITE, 0, 200.0)] {
        let mut scene = scene(state, false);
        scene.is_hit();
        let ada = scene.ada.0;
        teleport(&mut scene.world, ada, 969.0, 1449.0);
        let shown = grouped(&mut scene.world, ada, scene.cow).state.unwrap();
        assert_eq!((shown.motion_state, shown.hwan_speed), (motion, pace));
    }
}

/// A hit knocks down one that has no rider, which lies where it slid to.
#[test]
fn a_transport_is_knocked_down_without_its_rider() {
    for rides in [false, true] {
        let mut scene = scene(KNOCKDOWN, rides);
        let struck = if rides { scene.hero.1 } else { scene.cow };
        let falls = fall(&scene.world, scene.ada.1, struck, scene.skill);
        assert_eq!(falls.is_none(), rides);
        let Some(falls) = falls else { continue };
        let there = falls.to;
        fell(&mut scene.world, scene.cow, falls);
        let cow = scene.world.companion(scene.cow).unwrap();
        assert!(cow.position == there && lies(&scene.world, scene.cow));
    }
}
