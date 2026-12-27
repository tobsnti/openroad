//! A grab pet picks up what its owner sends it for.

use glam::Vec2;
use packets::agent::party::PartySetup;
use packets::agent::pet::PetActionRequest;

use super::super::bag::SIZE;
use super::pets::{call, called, refdata, stored, SCROLL};
use super::*;
use crate::companion::Task;
use crate::features::testing::gold::{add_piles, drop_pile, fall};
use crate::features::testing::scene::{item, BLADE, POTION, TRADE_GOOD};
use crate::features::testing::{found_party, send, unnumbered};
use crate::ground::Ground;
use crate::placed::{Dropped, Owner};
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

/// ITEM_QNO_CH_CHEF_1, which nobody trades or throws away.
const FOR_A_QUEST: u32 = 2201;

/// Why a pet does not go for an item: it is about something else.
const BUSY: u16 = 0x189C;

/// Hero with his grab pet, and Kiro, who can call one too, on flat ground with `walls`.
/// Each needs what is for a quest.
fn scene(walls: Vec<(Vec2, Vec2)>) -> (World, [(SessionId, u32); 2], u32) {
    let mut refdata = refdata();
    add_piles(&mut refdata);
    for (id, [b, c, d], can_trade, can_drop) in [
        ("4", ["3", "1", "1"], "1", "3"),
        ("2201", ["3", "9", "0"], "0", "0"),
        ("2147", ["3", "8", "1"], "0", "0"),
    ] {
        let kind = [(9, "3"), (10, b), (11, c), (12, d)];
        let rest = [
            (1, id),
            (16, can_trade),
            (20, can_drop),
            (21, "1"),
            (57, "50"),
        ];
        let item = row(161, &[&kind[..], &rest[..]].concat());
        refdata.add_items(&item).unwrap();
    }
    refdata.ground = Ground::flat(REGION, 0.0, walls);
    let cast = [("Hero", 969.0), ("Kiro", 979.0)].map(|(name, x)| Character {
        bag: vec![Item::one(SCROLL, 10365)],
        ..character(name, x, 1419.0)
    });
    let needs = |r: &mut Registrar| r.wants(|_, _, _| true);
    let (world, who) = shard(refdata, needs, cast.to_vec());
    let mut scene = Scene { world, who };
    let pet = called(&mut scene, SCROLL);
    let cast = scene.who.try_into().expect("two came in");
    (scene.world, cast, pet)
}

/// `what` falls `apart` units east of the companion `pet`.
fn falls(world: &mut World, pet: u32, what: Dropped, apart: f32) -> u32 {
    let at = world.companion(pet).unwrap().position;
    fall(world, what, at.x + apart, at.z)
}

/// The client of `session` sends `pet` for `item`; what it is sent up to the step after.
fn sends(world: &mut World, session: SessionId, pet: u32, item: u32) -> Vec<(u16, Vec<u8>)> {
    let request = PetActionRequest::ItemPickUp {
        pet_unique_id: pet,
        item_unique_id: item,
    };
    frames(world, session);
    send(world, session, request);
    steps(world, 1);
    frames(world, session)
}

/// What the owner of `pet` is told of `item`: that the pet picked it up, or why it does
/// not.
fn told(pet: u32, item: u32, done: Result<(), u16>) -> (u16, Vec<u8>) {
    let result = match done {
        Ok(()) => vec![1, 8],
        Err(code) => [&[2, 8][..], &code.to_le_bytes()].concat(),
    };
    let ids = [pet.to_le_bytes(), item.to_le_bytes()].concat();
    (0xB0C5, [result, ids].concat())
}

fn potions(count: u16) -> Dropped {
    Dropped::Item(item(0, POTION, count))
}

/// The potions lie 100 units from where the pet comes up. It runs there and takes them
/// from 10 units away, onto the stack that it carries.
#[test]
fn a_grab_pet_runs_to_an_item_and_takes_it_into_its_bag() {
    let (mut world, [(hero, uid), _], pet) = scene(Vec::new());
    stored(&mut world, uid, SCROLL).bag = vec![Item {
        serial: 900,
        ..item(3, POTION, 9)
    }];
    let found = falls(&mut world, pet, potions(5), 100.0);
    let on_its_way = sends(&mut world, hero, pet, found);
    assert_eq!(opcodes(&on_its_way), [0xB021]);
    let speed = world.companion(pet).unwrap().speed;
    steps(&mut world, (90.0 / speed * 30.0) as u64 + 2);
    let got = frames(&mut world, hero);
    assert_eq!(opcodes(&got), [0x3016, 0x3036, 0xB034]);
    let record = [&[3, 0, 0, 0, 0][..], &[4, 0, 0, 0], &[14, 0]].concat();
    assert_eq!(
        got[2].1,
        [&[1, 0x11][..], &pet.to_le_bytes(), &record].concat()
    );
    let carried = &stored(&mut world, uid, SCROLL).bag;
    assert_eq!(unnumbered(carried), [item(3, POTION, 14)]);
}

/// The pet stays where it picked something up, and goes for the next item at once.
#[test]
fn a_grab_pet_brings_its_owner_gold_and_what_is_for_a_quest() {
    let (mut world, [(hero, uid), _], pet) = scene(Vec::new());
    let by = pet.to_le_bytes();
    let at = world.companion(pet).unwrap().position;
    let pile = drop_pile(&mut world, 300, at.x, at.z);
    let got = sends(&mut world, hero, pet, pile);
    let gold = [&[1, 0x1C][..], &by, &[0xFE, 0x2C, 1, 0, 0]].concat();
    assert_eq!(got.last(), Some(&(0xB034, gold)));

    let find = Dropped::Item(item(0, FOR_A_QUEST, 5));
    let find = falls(&mut world, pet, find, 0.0);
    let got = sends(&mut world, hero, pet, find);
    let record = [&[13, 0, 0, 0, 0][..], &[0x99, 8, 0, 0], &[5, 0]].concat();
    assert_eq!(
        got.last(),
        Some(&(0xB034, [&[1, 0x1C][..], &by, &record].concat()))
    );
    assert_eq!(world.player(uid).unwrap().character.gold, 300);
    assert_eq!(stored(&mut world, uid, SCROLL).bag, []);
}

/// In turn: nothing lies there, it is kept for Kiro, a transport alone carries it, there
/// is a wall before it, the pet's bag is full, and so is its owner's.
#[test]
fn a_grab_pet_says_why_it_does_not_pick_something_up() {
    let wall = (Vec2::new(1100.0, 0.0), Vec2::new(1100.0, 1920.0));
    let (mut world, [(hero, uid), (_, kiro)], pet) = scene(vec![wall]);
    let refused = |world: &mut World, item: u32, code: u16| {
        let answer = sends(world, hero, pet, item);
        assert_eq!(answer, [told(pet, item, Err(code))]);
    };
    refused(&mut world, 1, 3);

    let found = falls(&mut world, pet, potions(5), 0.0);
    let owner = Owner {
        jid: world.jid(kiro).unwrap(),
        until: u64::MAX,
    };
    world.ground_item_mut(found).unwrap().owner = Some(owner);
    refused(&mut world, found, 0x1812);

    let goods = Dropped::Item(item(0, TRADE_GOOD, 5));
    let goods = falls(&mut world, pet, goods, 0.0);
    refused(&mut world, goods, 0x18B1);

    let behind = falls(&mut world, pet, potions(5), 200.0);
    refused(&mut world, behind, 0x1899);

    let full = (0..SIZE).map(|slot| Item {
        serial: 900 + u64::from(slot),
        ..item(slot, POTION, 50)
    });
    stored(&mut world, uid, SCROLL).bag = full.collect();
    world.ground_item_mut(found).unwrap().owner = None;
    refused(&mut world, found, 0x18B4);

    world.player_mut(uid).unwrap().character.inventory_size = 13;
    let find = Dropped::Item(item(0, FOR_A_QUEST, 5));
    let find = falls(&mut world, pet, find, 0.0);
    refused(&mut world, find, 0x18B5);
    assert_eq!(world.ground_items().count(), 4);
}

/// Hero leads the party and has the first turn, and Kiro the next. What is Hero's his pet
/// carries. Kiro gets his into his bag, and Hero is told that the pet is done. Once Kiro
/// has no room, his own pet takes it, and before he calls one it stays where it is.
#[test]
fn what_a_grab_pet_picks_up_goes_round_in_a_party() {
    let (mut world, cast, pet) = scene(Vec::new());
    let [(hero, uid), (kiro, other)] = cast;
    found_party(&mut world, &cast, PartySetup::ITEM_SHARED);
    let fetch = |world: &mut World| {
        let found = falls(world, pet, potions(5), 0.0);
        frames(world, kiro);
        let mut both = [sends(world, hero, pet, found), frames(world, kiro)];
        // What the party is told of its members' HP comes when it comes.
        both.iter_mut()
            .for_each(|told| told.retain(|(opcode, _)| *opcode != 0x3864));
        let [own, others] = both;
        (found, own, others)
    };
    let got = |kind: u8, pet: u32, slot: u8, count: u8| {
        let record = [slot, 0, 0, 0, 0, 4, 0, 0, 0, count, 0];
        (
            0xB034,
            [&[1, kind][..], &pet.to_le_bytes(), &record].concat(),
        )
    };
    let heard = |jid: u8| (0x3068, vec![jid, 0, 0, 0, 4, 0, 0, 0, 5, 0]);

    let (_, own, others) = fetch(&mut world);
    assert_eq!(own[2..], [got(0x11, pet, 0, 5)]);
    assert_eq!(others[2..], [heard(1)]);

    let (found, own, others) = fetch(&mut world);
    assert_eq!(own[2..], [told(pet, found, Ok(())), heard(2)]);
    assert_eq!(others[2..], [got(0x1C, pet, 13, 5)]);

    let has = &mut world.player_mut(other).unwrap().character;
    has.inventory_size = SCROLL + 1;
    has.bag.retain(|item| item.slot == SCROLL);
    has.bag
        .extend((13..SCROLL).map(|slot| item(slot, BLADE, 1)));
    fetch(&mut world);
    let (found, own, others) = fetch(&mut world);
    assert_eq!(own, [told(pet, found, Err(BUSY))]);
    assert_eq!(others, []);

    call(&mut world, kiro, SCROLL);
    let (his, _) = world.companions_of(other).next().unwrap();
    fetch(&mut world);
    let (found, own, others) = fetch(&mut world);
    assert_eq!(own[2..], [told(pet, found, Ok(())), heard(2)]);
    assert_eq!(others[2..], [got(0x11, his, 0, 5)]);
    let carried = &stored(&mut world, uid, SCROLL).bag;
    assert_eq!(unnumbered(carried), [item(0, POTION, 15)]);
}

/// Hero is 100 units further away as soon as his pet has the gold.
#[test]
fn a_grab_pet_waits_for_3_s_where_it_picked_something_up() {
    let (mut world, [(hero, uid), _], pet) = scene(Vec::new());
    let at = world.companion(pet).unwrap().position;
    let pile = drop_pile(&mut world, 1, at.x, at.z);
    sends(&mut world, hero, pet, pile);
    world.player_mut(uid).unwrap().character.position.x -= 100.0;
    let stands = |world: &World| world.companion(pet).unwrap().walk.is_none();
    steps(&mut world, 3 * STEPS_PER_SECOND - 1);
    assert!(stands(&world));
    steps(&mut world, 4);
    assert!(!stands(&world));
}

/// Nobody but its owner sends it. On its way it goes for nothing else, neither for an
/// item nor after its owner, until that one calls it back.
#[test]
fn a_grab_pet_on_its_way_goes_for_nothing_else() {
    let (mut world, [(hero, uid), (kiro, _)], pet) = scene(Vec::new());
    let first = falls(&mut world, pet, potions(5), 200.0);
    let second = falls(&mut world, pet, potions(5), 0.0);
    assert_eq!(sends(&mut world, kiro, pet, second), []);
    assert_eq!(opcodes(&sends(&mut world, hero, pet, first)), [0xB021]);
    let answer = sends(&mut world, hero, pet, second);
    assert_eq!(answer, [told(pet, second, Err(BUSY))]);

    send(
        &mut world,
        hero,
        PetActionRequest::Follow { pet_unique_id: pet },
    );
    let answer = frames(&mut world, hero);
    assert_eq!(answer[0], told(pet, first, Err(BUSY)));
    world.player_mut(uid).unwrap().character.position.x -= 100.0;
    steps(&mut world, 3);
    assert_eq!(world.companion(pet).unwrap().task, Task::Follows);
    let answer = sends(&mut world, hero, pet, second);
    assert_eq!(answer, [told(pet, second, Err(BUSY))]);
}
