//! The pets: what an item that calls one does, and where the pet is while its owner
//! is not there.

use std::path::Path;

use packets::agent::character_data::{ItemTypeData, COS_STATE_DEAD, COS_STATE_SUMMONED};
use packets::agent::inventory::InventoryItemUpdate;
use packets::agent::pet::PetStateUpdate;
use packets::Packet;

use super::super::pets::{may_call, stored_mut, Pet, Pets};
use super::potion::add_potion;
use crate::clock::unix_now;
use crate::features::combat::api::engage;
use crate::features::movement::api::sit;
use crate::features::testing::scene::{itemdata, Scene};
use crate::features::testing::transport::{add_transport, SUITS};
use crate::features::testing::{
    character, enter, frames, on_store, opcodes, own_record, pet_rows, row, shard, steps, teleport,
    wire, RABBIT, WOLF,
};
use crate::features::travel::api::{start_scroll, Destination};
use crate::outfit::{self, SUIT_SLOT};
use crate::refdata::RefData;
use crate::store::{AccountId, Character, Item};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// ITEM_COS_P_FLUTE and ITEM_COS_P_RABBIT_SCROLL: their refs, TypeID4, minutes of rent
/// and pets in the user's itemdata.
const SUMMONERS: [[&str; 4]; 2] = [
    ["7488", "1", "-1", "COS_P_WOLF_001"],
    ["10365", "2", "4320", "COS_P_RABBIT"],
];
/// The slots they lie in; there is a second flute.
pub(super) const FLUTE: u8 = 0x17;
pub(super) const SCROLL: u8 = 0x18;
const OTHER_FLUTE: u8 = 0x19;
/// COS_P_WOLF_011, the wolf of level 11.
const GROWN_WOLF: u32 = 6116;

pub(super) fn refdata() -> RefData {
    with_pets(itemdata())
}

/// `refdata` with the pets and what calls them.
pub(super) fn with_pets(mut refdata: RefData) -> RefData {
    let summoners = SUMMONERS.map(|[id, kind, minutes, pet]| {
        let type_ids = [(9, "3"), (10, "2"), (11, "1"), (12, kind)];
        let rest = [(1, id), (33, "5"), (118, minutes), (119, pet)];
        row(161, &[&type_ids[..], &rest[..]].concat())
    });
    refdata.add_items(&summoners.join("\n")).unwrap();
    // ITEM_COS_P_EXTENSION, ITEM_ETC_COS_HP_POTION_01, ITEM_COS_P_REVIVAL,
    // ITEM_COS_P_HGP_POTION_01 and ITEM_COS_P_CURE_ALL_01.
    let used_on_one = [
        ["8985", "13", "12", "40320"],
        ["2143", "1", "4", "360"],
        ["7552", "1", "6", "-1"],
        ["7553", "1", "9", "10"],
        ["9226", "2", "7", "36"],
    ];
    let used_on_one = used_on_one.map(|[id, class, kind, param]| {
        let type_ids = [(9, "3"), (10, "3"), (11, class), (12, kind)];
        let rest = [(1, id), (57, "50"), (118, param)];
        row(161, &[&type_ids[..], &rest[..]].concat())
    });
    refdata.add_items(&used_on_one.join("\n")).unwrap();
    add_potion(&mut refdata);
    refdata.add_characters(&pet_rows()).unwrap();
    let grown = [
        (1, "6116"),
        (2, "COS_P_WOLF_011"),
        (9, "1"),
        (10, "2"),
        (11, "3"),
        (12, "3"),
        (57, "11"),
        (59, "1317"),
    ];
    refdata.add_characters(&row(105, &grown)).unwrap();
    let levels = [
        "1\t118\t1\t0\t0\t24",
        "2\t470\t1\t0\t0\t47",
        "17\t161798\t1\t0\t0\t400",
    ];
    refdata.add_levels(&levels.join("\r\n")).unwrap();
    refdata
}

/// Hero with what calls a pet, and Ada beside.
pub(super) fn scene() -> Scene {
    scene_with(&[])
}

/// The same, where Hero has `more` in his bag.
pub(super) fn scene_with(more: &[Item]) -> Scene {
    let bag = [(FLUTE, 7488), (SCROLL, 10365), (OTHER_FLUTE, 7488)];
    let bag = bag.map(|(slot, ref_id)| Item::one(slot, ref_id));
    let hero = Character {
        bag: [&bag, more].concat(),
        ..character("Hero", 969.0, 1419.0)
    };
    let cast = vec![hero, character("Ada", 979.0, 1419.0)];
    let (world, who) = shard(refdata(), |_| {}, cast);
    Scene { world, who }
}

/// Plays `script`, in which `{pet}` stands for the unique id `pet`.
pub(super) fn play(scene: &mut Scene, pet: u32, script: &str) {
    scene.play(&script.replace("{pet}", &format!("{:08X}", pet.swap_bytes())));
}

/// The client of `session` uses the item in `slot`, and what it is sent.
pub(super) fn call(world: &mut World, session: SessionId, slot: u8) -> Vec<(u16, Vec<u8>)> {
    let kind = if slot == SCROLL { 0x10 } else { 0x08 };
    frames(world, session);
    world.receive(session, 0x704C, vec![slot, 0xCC, kind].into());
    frames(world, session)
}

/// The models of the pets that are with the character `uid`.
fn with(world: &World, uid: u32) -> Vec<u32> {
    let pets = world.companions_of(uid);
    pets.map(|(_, pet)| pet.ref_id).collect()
}

/// What is stored of the pet that the item in `slot` of the character `uid` called.
pub(super) fn stored(world: &mut World, uid: u32, slot: u8) -> &mut Pet {
    let bag = &world.player(uid).unwrap().character.bag;
    let summoner = bag.iter().find(|item| item.slot == slot).unwrap().serial;
    stored_mut(world, summoner)
}

/// The unique id of the pet that the item in `slot` calls now for the client of A. It
/// reads what everyone is sent of it.
pub(super) fn called(scene: &mut Scene, slot: u8) -> u32 {
    call(&mut scene.world, scene.who[0].0, slot);
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    let pets = scene.world.companions_of(scene.who[0].1);
    pets.map(|(pet, _)| pet).max().expect("it was just called")
}

/// What the record in `sent` says of the item in `slot`.
pub(super) fn told(world: &World, sent: &[(u16, Vec<u8>)], slot: u8) -> ItemTypeData {
    let items = own_record(world, sent).inventory.unwrap();
    let mut items = items.into_iter();
    items.find(|item| item.slot == slot).unwrap().data
}

/// Built from what the original writes [F OpenVSRO, 3fd41c714]; no capture shows it
/// in this order [U]. Every x and z is in two halves, as for the horse.
#[test]
fn an_item_calls_its_pet_which_goes_back_into_it() {
    let mut scene = scene();
    let script = "
        A> 704C 17 CC08
        A< B04C 01 17 0100 CC08
        A< 305C {A} 401D0000
        A< 3040 17 40 02
        A< 3015 DA170000 {pet} A861 0040 7744 00000000 0060 B144 0000
                00 01 00 0000 01 00 00 00 00004842 00009642 0000C842 00 00
                0000 0400 4865726F 04 00 {A} 01
        A< 30C8 {pet} DA170000 68010000 00000000 0000000000000000 01 1027
                01000000 0000 00 {A} 17
        B< 305C {A} 401D0000
        B< 3015 DA170000 {pet} A861 0040 7744 00000000 0060 B144 0000
                00 01 00 0000 01 00 00 00 00004842 00009642 0000C842 00 00
                0000 0400 4865726F 04 00 {A} 01
        A> 7116 {pet}
        A< 3040 17 40 03
        A< 30C9 {pet} 01
        A< 3016 {pet}
        B< 3016 {pet}
    ";
    let first = scene.world.next_uid() + 1;
    for pet in [first, first + 1] {
        play(&mut scene, pet, script);
    }
}

/// Hero, a trader, takes his suit off with his wolf beside him: Ada, who sees it, is told
/// that it is no trader's any more.
#[test]
fn a_pet_has_the_job_of_the_suit_its_owner_wears() {
    let mut refdata = refdata();
    add_transport(&mut refdata, "99");
    let hero = Character {
        bag: vec![Item::one(FLUTE, 7488)],
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        ..character("Hero", 969.0, 1419.0)
    };
    let cast = vec![hero, character("Ada", 979.0, 1419.0)];
    let (world, who) = shard(refdata, |_| {}, cast);
    let mut scene = Scene { world, who };
    let wolf = called(&mut scene, FLUTE);
    let ((hero, _), (ada, _)) = (scene.who[0], scene.who[1]);
    let off = vec![0, SUIT_SLOT, 0x20, 0, 0];
    scene.world.receive(hero, 0x7034, off.into());
    steps(&mut scene.world, 10 * STEPS_PER_SECOND);
    let mut told = frames(&mut scene.world, ada);
    told.retain(|(opcode, _)| *opcode == 0x30CA);
    let no_job = PetStateUpdate {
        unique_id: wolf,
        mask: 1,
        state_bit0: Some(4),
        state_bit1: None,
    };
    assert_eq!(told, [wire(no_job)]);
}

/// The original asks for another pet of the kind before it would put this one away.
#[test]
fn a_character_has_one_pet_of_a_kind_with_it() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    let refused = [(0xB04C, vec![2, 0xA9, 0x18])];
    call(&mut scene.world, hero, FLUTE);
    assert_eq!(call(&mut scene.world, hero, FLUTE), refused);
    assert_eq!(call(&mut scene.world, hero, OTHER_FLUTE), refused);
    call(&mut scene.world, hero, SCROLL);
    assert_eq!(with(&scene.world, uid), [WOLF, RABBIT]);
}

/// In turn: another wolf, its rent, its level, that of the character, a change of the
/// suit, a fight, a character that sits and a working return scroll; each is asked
/// before those that hold already. The rabbit is refused with another code at a change.
#[test]
fn an_item_that_calls_nothing_says_why() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    let world = &mut scene.world;
    let refused = |world: &mut World, code: u16| {
        let [low, high] = code.to_le_bytes();
        assert_eq!(call(world, hero, FLUTE), [(0xB04C, vec![2, low, high])]);
    };
    call(world, hero, FLUTE);
    refused(world, 0x18A9);
    stored(world, uid, FLUTE).ends = Some(1);
    refused(world, 0x18A4);
    stored(world, uid, FLUTE).ref_id = GROWN_WOLF;
    refused(world, 0x18A5);
    world.player_mut(uid).unwrap().character.level = 4;
    refused(world, 0x186C);
    outfit::begin(world, uid, outfit::SUIT, |_, _| {});
    refused(world, 0x18AD);
    let rabbit = call(world, hero, SCROLL);
    assert_eq!(rabbit, [(0xB04C, vec![2, 0x3E, 0x18])]);
    engage(world, uid);
    refused(world, 0x1878);
    sit(world, uid);
    refused(world, 5);
    start_scroll(world, uid, 60_000, Destination::ReturnPoint);
    refused(world, 0x1869);
}

/// In turn: a pet that is far away, and a fight, which is asked about first.
#[test]
fn a_pet_is_put_away_beside_its_owner_alone() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    call(&mut scene.world, hero, FLUTE);
    let pet = scene.world.companions_of(uid).next().unwrap().0;
    frames(&mut scene.world, scene.who[1].0);
    play(&mut scene, pet, "B> 7116 {pet}\nB< B116 02 0300");
    scene.world.companion_mut(pet).unwrap().position.x = 1069.0;
    play(&mut scene, pet, "A> 7116 {pet}\nA< B116 02 0400");
    engage(&mut scene.world, uid);
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    play(&mut scene, pet, "A> 7116 {pet}\nA< B116 02 0D44");
    assert_eq!(with(&scene.world, uid), [WOLF]);
}

/// It is with its owner after a teleport, a login and a new start of the server. One
/// that was put away stays in its item.
#[test]
fn a_pet_that_is_out_comes_wherever_its_owner_does() {
    let mut scene = scene();
    let ((hero, _), (ada, _)) = (scene.who[0], scene.who[1]);
    let world = &mut scene.world;
    let called = call(world, hero, FLUTE);
    frames(world, ada);
    let uid = teleport(world, hero, 1000.0, 1419.0);
    assert_eq!(with(world, uid), [WOLF]);
    assert_eq!(
        opcodes(&frames(world, ada)),
        [0x3016, 0x3016, 0x3015, 0x30BF, 0x3015]
    );
    let sent = frames(world, hero);
    let data = |sent: &[(u16, Vec<u8>)]| {
        let data = sent.iter().find(|frame| frame.0 == 0x30C8);
        data.map(|(_, body)| body[4..34].to_vec())
    };
    assert_eq!(data(&sent), data(&called));
    let ItemTypeData::CosPet {
        state, cos_ref_id, ..
    } = told(world, &sent, FLUTE)
    else {
        panic!("the flute calls a pet");
    };
    assert_eq!((state, cos_ref_id), (COS_STATE_SUMMONED, Some(WOLF)));

    world.disconnect(hero);
    assert_eq!(opcodes(&frames(world, ada)), [0x3016, 0x3016]);
    let (hero, uid) = enter(world, "Hero");
    assert_eq!(with(world, uid), [WOLF]);
    world.disconnect(hero);
    let mut world = on_store(world.take_store(), refdata(), |_| {});
    let (hero, uid) = enter(&mut world, "Hero");
    assert_eq!(with(&world, uid), [WOLF]);

    let pet = world.companions_of(uid).next().unwrap().0;
    world.receive(hero, 0x7116, pet.to_le_bytes().to_vec().into());
    let uid = teleport(&mut world, hero, 969.0, 1419.0);
    assert!(with(&world, uid).is_empty());
}

/// ITEM_COS_P_RABBIT_SCROLL is for three days from the first time it is used.
#[test]
fn a_rented_pet_comes_until_its_time_is_up() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    let world = &mut scene.world;
    let sent = call(world, hero, SCROLL);
    assert_eq!(
        opcodes(&sent),
        [0xB04C, 0x305C, 0x3040, 0x3040, 0x3015, 0x30C8]
    );
    let rent = Packet::deserialize(0x3040, sent[2].1.clone().into());
    let Ok(Packet::InventoryItemUpdate(InventoryItemUpdate {
        slot: SCROLL,
        duration_seconds: Some(left),
        ..
    })) = rent
    else {
        panic!("the third frame says how long the rent is");
    };
    let three_days = 3 * 24 * 60 * 60;
    assert!((three_days - 5..=three_days).contains(&left), "{left}");

    stored(world, uid, SCROLL).ends = Some(unix_now());
    let uid = teleport(world, hero, 1000.0, 1419.0);
    assert!(with(world, uid).is_empty());
    let sent = frames(world, hero);
    let ItemTypeData::CosPet {
        state,
        rent_seconds,
        ..
    } = told(world, &sent, SCROLL)
    else {
        panic!("the scroll calls a pet");
    };
    assert_eq!((state, rent_seconds), (COS_STATE_DEAD, Some(0)));
    assert_eq!(call(world, hero, SCROLL), [(0xB04C, vec![2, 0xA4, 0x18])]);
}

#[test]
fn an_erased_character_leaves_no_pet() {
    let mut scene = scene();
    let (hero, uid) = scene.who[0];
    let world = &mut scene.world;
    call(world, hero, FLUTE);
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(hero);
    world.act(|world| world.erase_character(AccountId(1), &character));
    let world = on_store(world.take_store(), refdata(), |_| {});
    assert_eq!(world.state::<Pets>().0.iter().count(), 0);
}

/// All 30 of them find one, which a character of level 5 can have.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
fn the_users_items_find_their_pets() {
    let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
    let refdata = RefData::load(Path::new(&dir)).unwrap();
    let items = refdata.items().0.iter();
    let items = items.filter(|(_, row)| matches!(row.type_ids(), Some((3, 2, 1, _))));
    let items: Vec<u32> = items.map(|(id, _)| *id as u32).collect();
    let hero = Character {
        level: 5,
        ..character("Hero", 969.0, 1419.0)
    };
    let (world, who) = shard(refdata, |_| {}, vec![hero]);
    for ref_id in &items {
        let item = Item::one(FLUTE, *ref_id);
        assert_eq!(may_call(&world, who[0].1, item), Ok(()), "{ref_id}");
    }
    assert_eq!(items.len(), 30);
}
