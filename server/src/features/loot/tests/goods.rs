//! Goods of a trader on the ground, and the transport they are for.

use packets::agent::inventory::{InventoryOperationRequest, PetBagDropRequest};

use super::bag;
use crate::features::testing::gold::{fall, pickup};
use crate::features::testing::transport::{add_transport, load, transport_is_out, SUITS};
use crate::features::testing::{character, frames, row, send, shard, steps, unnumbered};
use crate::features::travel::api::{start_scroll, Destination};
use crate::outfit::SUIT_SLOT;
use crate::placed::Dropped;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

const SILK: u32 = 2147;
/// A good that may be thrown away.
const TEA: u32 = 2148;

fn refdata() -> RefData {
    let mut refdata = RefData::default();
    add_transport(&mut refdata, "2");
    for (id, can_drop) in [(SILK, "0"), (TEA, "1")] {
        let id = id.to_string();
        let type_ids = [(9, "3"), (10, "3"), (11, "8"), (12, "1")];
        let is = [
            (1, &*id),
            (13, "180000"),
            (20, can_drop),
            (21, "1"),
            (57, "50"),
        ];
        let good = row(161, &[&type_ids[..], &is].concat());
        refdata.add_items(&good).unwrap();
    }
    refdata
}

/// The ids of Hero and of somebody else in the store.
const HERO: u32 = 1;
const KIRO: u32 = 2;

/// Silk that `bought_by` bought.
fn silk(slot: u8, count: u16, bought_by: u32) -> Item {
    Item {
        bought_by,
        ..Item::new(slot, SILK, count)
    }
}

/// The world with Hero in `suit`, whose transport beside him has 10 pieces of silk that
/// `bought_by` bought.
fn hero_in(suit: u32, bought_by: u32) -> (World, (SessionId, u32)) {
    let hero = Character {
        equipment: vec![Item::one(SUIT_SLOT, suit)],
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, who) = shard(refdata(), |_| {}, vec![hero]);
    transport_is_out(&mut world, who[0], vec![silk(0, 10, bought_by)]);
    (world, who[0])
}

/// What the client of Hero is told when he picks up 30 pieces of silk that `bought_by`
/// bought (0xB034).
fn picks_up(world: &mut World, hero: (SessionId, u32), bought_by: u32) -> Vec<u8> {
    let silk = Dropped::Item(silk(0, 30, bought_by));
    let silk = fall(world, silk, 969.0, 1419.0);
    send(world, hero.0, pickup(silk));
    steps(world, 2);
    let mut told = frames(world, hero.0).into_iter();
    told.find(|(opcode, _)| *opcode == 0xB034).unwrap().1
}

/// The refusal with `code` (0xB034).
fn refused(code: u16) -> Vec<u8> {
    [&[2][..], &code.to_le_bytes()].concat()
}

/// They join those that are there.
#[test]
fn a_trader_loads_goods_on_its_transport() {
    let (mut world, hero) = hero_in(SUITS[0], HERO);
    let transport = world.cargo(hero.1).unwrap().pet;
    let told = picks_up(&mut world, hero, HERO);
    assert_eq!(
        told[..7],
        [&[1, 17][..], &transport.to_le_bytes(), &[0]].concat()
    );
    let loaded = world.cargo(hero.1).unwrap().items;
    assert_eq!(unnumbered(loaded), [silk(0, 40, HERO)]);
    assert!(bag(&world, hero.1).is_empty());
}

/// What two characters bought lies apart, and so does what nobody did.
#[test]
fn a_thief_loads_what_others_bought() {
    let (mut world, hero) = hero_in(SUITS[1], KIRO);
    picks_up(&mut world, hero, KIRO);
    picks_up(&mut world, hero, 0);
    let loaded = world.cargo(hero.1).unwrap().items;
    assert_eq!(unnumbered(loaded), [silk(0, 40, KIRO), silk(1, 30, 0)]);
}

/// Each of the reasons is asked before those that hold already.
#[test]
fn who_loads_no_goods_is_told_why() {
    let (mut world, hero) = hero_in(SUITS[0], HERO);
    let full = [0, 1].map(|slot| Item::new(slot, SILK, 50));
    load(&mut world, hero.1, &full);
    assert_eq!(picks_up(&mut world, hero, HERO), refused(0x1807));
    start_scroll(&mut world, hero.1, 300_000, Destination::Point(8));
    assert_eq!(picks_up(&mut world, hero, HERO), refused(0x186E));
    let transport = world.cargo(hero.1).unwrap().pet;
    world.companion_mut(transport).unwrap().position.x += 1001.0;
    assert_eq!(picks_up(&mut world, hero, HERO), refused(4));
    let others = [(SUITS[0], KIRO), (SUITS[0], 0), (SUITS[2], KIRO)];
    let not_its_own = others.map(|(suit, by)| (suit, by, 0x1863));
    let not_stolen = (SUITS[1], HERO, 0x186F);
    for (suit, bought_by, code) in not_its_own.into_iter().chain([not_stolen]) {
        let player = world.player_mut(hero.1).unwrap();
        player.character.equipment = vec![Item::one(SUIT_SLOT, suit)];
        assert_eq!(picks_up(&mut world, hero, bought_by), refused(code));
    }
    world
        .player_mut(hero.1)
        .unwrap()
        .character
        .equipment
        .clear();
    assert_eq!(picks_up(&mut world, hero, HERO), refused(0x1864));
}

/// The tea lies beside the transport, and nobody owns it.
#[test]
fn a_transport_throws_away_only_what_may_be() {
    let (mut world, hero) = hero_in(SUITS[0], HERO);
    load(
        &mut world,
        hero.1,
        &[silk(0, 10, HERO), Item::new(1, TEA, 5)],
    );
    let transport = world.cargo(hero.1).unwrap().pet;
    let mut throws = |cos_unique_id, slot| {
        let request = PetBagDropRequest {
            cos_unique_id,
            slot,
        };
        let request = InventoryOperationRequest::PetToGround(request);
        send(&mut world, hero.0, request);
        let mut told = frames(&mut world, hero.0).into_iter();
        told.find(|(opcode, _)| *opcode == 0xB034).unwrap().1
    };
    assert_eq!(throws(hero.1, 0), refused(5));
    assert_eq!(throws(transport, 2), refused(0x1806));
    assert_eq!(throws(transport, 0), refused(0x1838));
    let done = [&[1, 18][..], &transport.to_le_bytes(), &[1]].concat();
    assert_eq!(throws(transport, 1), done);
    assert_eq!(throws(transport, 1), refused(0x1809));

    let loaded = world.cargo(hero.1).unwrap().items;
    assert_eq!(unnumbered(loaded), [silk(0, 10, HERO)]);
    let (_, tea) = world.ground_items().next().unwrap();
    let Dropped::Item(item) = tea.what else {
        panic!("an item");
    };
    assert_eq!(
        (item.ref_id, item.count, tea.owner.is_none()),
        (TEA, 5, true)
    );
    let at = world.companion(transport).unwrap().position;
    let apart = (tea.position.x - at.x).hypot(tea.position.z - at.z);
    assert!(apart <= 100.0, "{apart}");
}
