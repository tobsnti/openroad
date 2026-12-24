//! The way from the lobby into the world in-process: the character's record and
//! what follows it.

use bytes::Bytes;
use packets::agent::character_data::{
    parse_character_info, EquipmentData, InventoryItem, ItemTypeData, KnownSkill,
    ParsedCharacterInfo, RentInfo, COS_STATE_NEVER_SUMMONED,
};
use packets::agent::ingame::CharacterStatsUpdate;
use packets::agent::prelude::LobbyItem;

use super::{hero, listed};
use crate::features::testing::{
    choosing, empty_shard, frames, join, loading, model_row, opcodes, unnumbered, wire,
};
use crate::refdata::RefData;
use crate::store::{Character, Item, BAG_START};
use crate::world::{Event, Phase, Reason, SessionId, World};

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

/// The record (0x3013) in `sent` as the client reads it, whole.
fn record(world: &World, sent: &[(u16, Vec<u8>)]) -> ParsedCharacterInfo {
    let (_, body) = sent.iter().find(|f| f.0 == 0x3013).expect("a record");
    let info = parse_character_info(body, None, world.refdata().items());
    assert!(info.fully_parsed, "failed at {:?}", info.failed_stage);
    info
}

/// The record parses as the client reads it, carries the stored level the
/// lobby shows too, and nothing follows it until the client's 0x3012: a chat
/// frame in that window crashes the original client. Then the character's
/// values follow; without them the original shows HP and MP as 0/0.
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
    let info = record(&world, &out);
    assert_eq!(info.spawn.map(|spawn| spawn.unique_id), Some(uid));
    assert_eq!(info.name.as_deref(), Some("Hero"));
    let levels = info.stats.map(|stats| (stats.level, stats.max_level));
    assert_eq!(levels, Some((10, 12)));
    let known = KnownSkill { id: 3, enabled: 1 };
    assert_eq!(info.skills, Some(vec![known]));

    world.receive(s, 0x3012, Bytes::new());
    // Then only the character's values: with no items the attack of bare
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
    assert_eq!(frames(&mut world, s), [wire(values)]);
    assert!(matches!(world.phase(s), Some(Phase::Game { uid: u, .. }) if u == uid));
    assert_eq!(world.take_events(), [Event::Joined { session: s, uid }]);
    let players: Vec<u32> = world.players().map(|(uid, _)| uid).collect();
    assert_eq!(players, [uid]);
    world.disconnect(s);
    assert_eq!(world.players().count(), 0);
}

/// A character wearing a sword, an armour's body and an avatar flag shows
/// them in the lobby list, and its record carries them in slot order as new
/// items: no rent, plus 0, variance 0, the durability its itemdata starts it
/// with, no options.
#[test]
fn a_character_wears_its_items_in_the_lobby_and_in_its_record() {
    let worn = Character {
        equipment: vec![Item::one(6, SWORD), Item::one(1, ARMOUR)],
        avatar: vec![Item::one(0, FLAG)],
        ..hero()
    };
    let (world, _, out) = sent(items(), worn);
    let lobby = &listed(&out)[0];
    let shown =
        |items: &[LobbyItem]| -> Vec<(u32, u8)> { items.iter().map(|i| (i.id, i.plus)).collect() };
    let shown = (shown(&lobby.char_items), shown(&lobby.avatar_items));
    assert_eq!(shown, (vec![(ARMOUR, 0), (SWORD, 0)], vec![(FLAG, 0)]));

    let info = record(&world, &out);
    let new = |slot, ref_id, durability| InventoryItem {
        slot,
        rent: RentInfo::default(),
        ref_id,
        data: ItemTypeData::Equipment(EquipmentData {
            opt_level: 0,
            variance: 0,
            durability,
            mag_params: Vec::new(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        }),
    };
    let equipment = vec![new(1, ARMOUR, 48), new(6, SWORD, 62)];
    assert_eq!(info.inventory, Some(equipment));
    assert_eq!(info.avatar_items, Some(vec![new(0, FLAG, 0)]));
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
    let held = record(&world, &out).inventory.expect("an inventory");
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
        unk: None,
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

    let info = record(&world, &out);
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

#[test]
fn only_a_character_of_the_account_enters() {
    let mut world = empty_shard(RefData::default(), |_| {}, vec![hero()]);
    let s = choosing(&mut world, "Hero");
    frames(&mut world, s);
    join(&mut world, s, "Nobody");
    assert_eq!(frames(&mut world, s), [(0xB001, vec![0x02, 0x0B, 0x04])]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
}

/// A character whose model is no player's in the reference data, here an NPC's
/// (1/2/2), could not be spawned as one, so its join is refused like one whose
/// model has no row.
#[test]
fn a_character_whose_model_is_no_players_is_refused() {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&model_row(2003, [1, 2, 2], [16, 50]))
        .unwrap();
    let smith = Character {
        ref_id: 2003,
        ..hero()
    };
    let (mut world, s, out) = sent(refdata, smith);
    assert_eq!(out[2..], [(0xB001, vec![0x02, 0x15, 0x04])]);
    let refused = Event::NoRefData {
        session: s,
        ref_id: 2003,
    };
    assert_eq!(world.take_events(), [refused, Event::Closed(s)]);
    assert_eq!(world.phase(s), Some(Phase::Closed));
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
