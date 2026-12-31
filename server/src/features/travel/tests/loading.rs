//! The way into the world in-process: the character's record and what follows it.

use bytes::Bytes;
use glam::Vec2;
use packets::agent::character_data::{
    EquipmentData, InventoryItem, ItemTypeData, KnownSkill, RentInfo, COS_STATE_NEVER_SUMMONED,
};
use packets::agent::friend::FriendListInfo;
use packets::agent::ingame::{CharacterStatsUpdate, SilkUpdate};
use packets::agent::prelude::LobbyItem;

use crate::features::testing::{
    character, choosing, empty_shard, frames, listed, loading, of, opcodes, own_record, teleport,
    unnumbered, wire, REGION,
};
use crate::ground::Ground;
use crate::refdata::RefData;
use crate::store::{Character, Item, BAG_START};
use crate::walk::distance;
use crate::world::{Event, Phase, Reason, SessionId, World};

/// Hero is stored with more HP and MP than the 346 its STR and INT of 29 make
/// at level 10.
fn hero() -> Character {
    Character {
        max_level: 12,
        strength: 29,
        intellect: 29,
        hp: 489,
        mp: 489,
        // The seven Chinese masteries, as every captured record lists them.
        masteries: [257, 258, 259, 273, 274, 275, 276]
            .map(|id| (id, 0))
            .to_vec(),
        skills: vec![3],
        ..character("Hero", 969.0, 1419.0)
    }
}

/// The itemdata row of `id`: its type ids and the bounds of its durability.
fn item_row(id: u32, tid: [u32; 4], durability: [u32; 2]) -> String {
    let mut row = vec![0; 161];
    row[1] = id;
    row[9..13].copy_from_slice(&tid);
    row[63..65].copy_from_slice(&durability);
    let row: Vec<String> = row.iter().map(u32::to_string).collect();
    row.join("\t")
}

/// The user's ITEM_CH_SWORD_01_A_DEF, ITEM_CH_M_HEAVY_01_BA_A_DEF, an avatar's
/// flag and the HP potion, as the user's itemdata has them.
const SWORD: u32 = 3632;
const ARMOUR: u32 = 3637;
const FLAG: u32 = 5893;
const POTION: u32 = 4;

fn items() -> RefData {
    let mut refdata = RefData::default();
    refdata
        .add_items(&item_row(SWORD, [3, 1, 6, 2], [62, 76]))
        .unwrap();
    refdata
        .add_items(&item_row(ARMOUR, [3, 1, 3, 3], [48, 59]))
        .unwrap();
    refdata
        .add_items(&item_row(FLAG, [3, 1, 13, 4], [0, 0]))
        .unwrap();
    refdata
        .add_items(&item_row(POTION, [3, 3, 1, 1], [0, 0]))
        .unwrap();
    refdata
}

/// The world of `refdata` with `hero` in its store, whose client loads the
/// world, and what it was sent since its login.
fn sent(refdata: RefData, hero: Character) -> (World, SessionId, Vec<(u16, Vec<u8>)>) {
    let mut world = empty_shard(refdata, |_| {}, vec![hero]);
    let s = loading(&mut world, "Hero");
    let sent = frames(&mut world, s);
    (world, s, sent)
}

/// The record parses as the client reads it, carries the stored level the
/// lobby shows too, and nothing follows it until the client's 0x3012: a chat
/// frame in that window crashes the original client. Then the character's
/// values follow, without which the original shows HP and MP as 0/0, that it is
/// untouchable, and the list of its friends.
#[test]
fn a_character_enters_the_world_and_nothing_follows_until_game_ready() {
    let (mut world, s, out) = sent(RefData::default(), hero());
    let entry = [0xB001, 0x34A5, 0x3013, 0x34A6, 0x3020];
    assert_eq!(opcodes(&out)[2..], entry);
    assert_eq!(out[2].1, [0x01]);
    let Some(Phase::Joining { uid, .. }) = world.phase(s) else {
        panic!("the session is joining");
    };
    assert_eq!(out[6].1[..4], uid.to_le_bytes());
    let info = own_record(&world, &out);
    assert_eq!(info.spawn.map(|spawn| spawn.unique_id), Some(uid));
    assert_eq!(info.name.as_deref(), Some("Hero"));
    let levels = info.stats.map(|stats| (stats.level, stats.max_level));
    assert_eq!(levels, Some((10, 12)));
    let known = KnownSkill { id: 3, enabled: 1 };
    assert_eq!(info.skills, Some(vec![known]));

    world.receive(s, 0x3012, Bytes::new());
    // Then the character's values: with no items the attack of bare
    // hands (29 * 30.6 % to 29 * 34.2 % and 29 * 49 % to 29 * 54.8 %), hit and
    // parry of level 10, and the maximum HP and MP of level 10 with STR and
    // INT 29, which the stored 489 enters as.
    let values = CharacterStatsUpdate {
        phys_attack_min: 8,
        phys_attack_max: 9,
        mag_attack_min: 14,
        mag_attack_max: 15,
        phys_defense: 0,
        mag_defense: 0,
        hit_rate: 20,
        parry_rate: 20,
        max_hp: 346,
        max_mp: 346,
        strength: 29,
        intelligence: 29,
    };
    let friends = FriendListInfo { friends: vec![] };
    let silk = SilkUpdate {
        own: 0,
        gift: 0,
        point: 0,
    };
    let untouchable = (0x30BF, of(uid, &[4, 2]));
    let told = [wire(values), untouchable, wire(friends), wire(silk)];
    assert_eq!(frames(&mut world, s), told);
    assert!(matches!(world.phase(s), Some(Phase::Game { uid: u, .. }) if u == uid));
    assert_eq!(world.take_events(), [Event::Joined { session: s, uid }]);
    let players: Vec<u32> = world.players().map(|(uid, _)| uid).collect();
    assert_eq!(players, [uid]);
    world.disconnect(s);
    assert_eq!(world.players().count(), 0);
}

/// A character wearing a sword at +5, an armour's body and an avatar flag shows
/// them with their plus in the lobby list, and its record carries them in slot
/// order, otherwise as new items: no rent, variance 0, the durability its
/// itemdata starts it with, no options.
#[test]
fn a_character_wears_its_items_in_the_lobby_and_in_its_record() {
    let mut sword = Item::one(6, SWORD);
    sword.plus = 5;
    let worn = Character {
        equipment: vec![sword, Item::one(1, ARMOUR)],
        avatar: vec![Item::one(0, FLAG)],
        ..hero()
    };
    let (world, _, out) = sent(items(), worn);
    let lobby = &listed(&out)[0];
    let shown =
        |items: &[LobbyItem]| -> Vec<(u32, u8)> { items.iter().map(|i| (i.id, i.plus)).collect() };
    let shown = (shown(&lobby.char_items), shown(&lobby.avatar_items));
    assert_eq!(shown, (vec![(ARMOUR, 0), (SWORD, 5)], vec![(FLAG, 0)]));

    let info = own_record(&world, &out);
    let shown = |slot, ref_id, opt_level, durability| InventoryItem {
        slot,
        rent: RentInfo::default(),
        ref_id,
        data: ItemTypeData::Equipment(EquipmentData {
            opt_level,
            variance: 0,
            durability,
            mag_params: Vec::new(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        }),
    };
    let equipment = vec![shown(1, ARMOUR, 0, 48), shown(6, SWORD, 5, 62)];
    assert_eq!(info.inventory, Some(equipment));
    assert_eq!(info.avatar_items, Some(vec![shown(0, FLAG, 0, 0)]));
}

/// A character's bag travels in its record behind the worn items: each stack
/// in its slot, with no rent and its count.
#[test]
fn a_character_carries_its_bag_in_its_record() {
    let potions = Item::new(BAG_START, POTION, 50);
    let carrying = Character {
        equipment: vec![Item::one(6, SWORD)],
        bag: vec![potions],
        ..hero()
    };
    let (world, _, out) = sent(items(), carrying);
    let held = own_record(&world, &out).inventory.expect("an inventory");
    assert_eq!((held.len(), held[0].ref_id), (2, SWORD));
    let stack = InventoryItem {
        slot: BAG_START,
        rent: RentInfo::default(),
        ref_id: POTION,
        data: ItemTypeData::Expendable {
            stack_count: 50,
            assimilation_prob: None,
            mag_params: Vec::new(),
        },
    };
    assert_eq!(held[1], stack);
}

/// Every class of item goes into the record with what a client reads for it,
/// as a new item of its kind; the items are the user's, but for the container
/// of a fourth type, which the user's data has none of. An item without an
/// itemdata row, worn (46560, 23273) or in the bag (46551), is left out and
/// reported, and stays the character's.
#[test]
fn every_class_of_item_goes_into_the_record() {
    let no_pet = || ItemTypeData::CosPet {
        state: COS_STATE_NEVER_SUMMONED,
        cos_ref_id: None,
        name: None,
        rent_seconds: None,
        extras: None,
    };
    let stack = |assimilation_prob| ItemTypeData::Expendable {
        stack_count: 5,
        assimilation_prob,
        mag_params: Vec::new(),
    };
    let no_monster = ItemTypeData::TransformScroll { mask_ref_id: 0 };
    let no_elixirs = ItemTypeData::MagicCube { elixir_count: 0 };
    let classes = [
        (7488, [3, 2, 1, 1], no_pet()),
        (7489, [3, 2, 1, 2], no_pet()),
        (10371, [3, 2, 2, 0], no_monster),
        (24663, [3, 2, 3, 1], no_elixirs),
        (9, [3, 2, 4, 0], ItemTypeData::Unknown),
        (6679, [3, 3, 11, 1], stack(Some(0))),
        (6895, [3, 3, 11, 2], stack(Some(0))),
        (7101, [3, 3, 11, 4], stack(None)),
        (9238, [3, 3, 14, 1], stack(None)),
    ];
    let mut refdata = items();
    for (ref_id, tid, _) in &classes {
        refdata.add_items(&item_row(*ref_id, *tid, [0, 0])).unwrap();
    }
    let bag = classes.iter().map(|(ref_id, ..)| *ref_id).chain([46551]);
    let bag = (BAG_START..)
        .zip(bag)
        .map(|(slot, ref_id)| Item::new(slot, ref_id, 5));
    let carrying = Character {
        equipment: vec![Item::one(6, SWORD), Item::one(7, 46560)],
        avatar: vec![Item::one(0, FLAG), Item::one(1, 23273)],
        bag: bag.collect(),
        ..hero()
    };
    let (mut world, s, out) = sent(refdata, carrying.clone());

    let info = own_record(&world, &out);
    let avatar = info.avatar_items.expect("the avatar's items").into_iter();
    assert_eq!(avatar.map(|item| item.ref_id).collect::<Vec<_>>(), [FLAG]);
    let mut inventory = info.inventory.expect("an inventory").into_iter();
    assert_eq!(inventory.next().map(|item| item.ref_id), Some(SWORD));
    let bodies: Vec<_> = inventory.map(|item| (item.ref_id, item.data)).collect();
    let expected = classes.map(|(ref_id, _, data)| (ref_id, data));
    assert_eq!(bodies, expected);

    let unknown = [46560, 23273, 46551].map(|ref_id| Event::UnknownItem { session: s, ref_id });
    assert_eq!(world.take_events(), unknown);
    world.receive(s, 0x3012, Bytes::new());
    let (_, player) = world.players().next().expect("the character");
    let kept = &player.character;
    let kept = [&kept.equipment, &kept.avatar, &kept.bag].map(|items| unnumbered(items));
    assert_eq!(kept, [carrying.equipment, carrying.avatar, carrying.bag]);
}

/// The place Hero is stored at and the one it teleports to are said to be at
/// height 0, far above the ground. It is put on the ground each time, and its
/// client is told so.
#[test]
fn a_character_comes_into_the_world_on_the_ground() {
    let mut refdata = RefData::default();
    refdata.ground = Ground::ridges(REGION, |z| -z / 10.0, Vec::new());
    let (mut world, s, mut sent) = sent(refdata, character("Hero", 969.0, 1000.0));
    for height in [-100.0, -120.0] {
        let told = own_record(&world, &sent).spawn.expect("it has a place");
        assert_eq!(told.y, height);
        world.receive(s, 0x3012, Bytes::new());
        let hero = world.player(told.unique_id).unwrap();
        assert_eq!(hero.character.position.y, height);
        frames(&mut world, s);
        teleport(&mut world, s, 969.0, 1200.0);
        sent = frames(&mut world, s);
    }
}

/// Hero comes to Jangan's gate again and again, with a wall 5 units east of it.
/// He stands around it, on the ground, and at the gate itself if the wall was in
/// the way: nobody comes to stand behind it.
#[test]
fn who_comes_to_a_gate_stands_around_it() {
    let mut refdata = RefData::default();
    let gate = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n";
    refdata.add_teleports([gate, "", ""]).unwrap();
    let wall = [0.0, 1920.0].map(|z| Vec2::new(974.0, z));
    refdata.ground = Ground::ridges(REGION, |z| -z / 10.0, vec![wall.into()]);
    let gate = character("", 969.0, 1369.0).position;
    let mut world = empty_shard(refdata, |_| {}, vec![character("Hero", 969.0, 1369.0)]);
    let s = loading(&mut world, "Hero");
    world.receive(s, 0x3012, Bytes::new());
    let mut away = Vec::new();
    for _ in 0..100 {
        let (_, hero) = world.players().next().expect("he is in the game");
        let at = hero.character.position;
        assert!((at.y + at.z / 10.0).abs() < 0.01 && at.x < 974.0, "{at:?}");
        away.push(distance(at, gate));
        teleport(&mut world, s, gate.x, gate.z);
    }
    let stayed = away.iter().filter(|away| **away == 0.0).count();
    let far = away.iter().filter(|away| **away > 20.0).count();
    assert!(away.iter().all(|away| *away < 30.1), "{away:?}");
    assert!(stayed > 20 && far > 20, "{away:?}");
}

#[test]
fn game_ready_counts_only_while_joining() {
    let mut world = empty_shard(RefData::default(), |_| {}, vec![hero()]);
    let s = choosing(&mut world, "Hero");
    world.receive(s, 0x3012, Bytes::new());
    let rejected = Event::Rejected {
        session: s,
        opcode: 0x3012,
        len: 0,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [rejected]);
}
