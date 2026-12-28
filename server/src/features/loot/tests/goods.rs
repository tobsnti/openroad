//! Goods of a trader on the ground, and the transport they are for.

use super::bag;
use crate::features::testing::gold::{fall, pickup};
use crate::features::testing::transport::{add_transport, load, transport_is_out, SUITS};
use crate::features::testing::{character, frames, row, send, shard, steps, unnumbered};
use crate::outfit::SUIT_SLOT;
use crate::placed::Dropped;
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

const SILK: u32 = 2147;
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    add_transport(&mut refdata, "2");
    let silk = [(1, "2147"), (9, "3"), (10, "3"), (11, "8"), (12, "1")];
    let is = [(13, "180000"), (21, "1"), (57, "50")];
    let silk = row(161, &[&silk[..], &is].concat());
    refdata.add_items(&silk).unwrap();
    refdata
}

/// The world with Hero, a trader, whose transport beside him has 10 pieces of silk.
fn trader() -> (World, (SessionId, u32)) {
    let hero = Character {
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, who) = shard(refdata(), |_| {}, vec![hero]);
    transport_is_out(&mut world, who[0], vec![Item::new(0, SILK, 10)]);
    (world, who[0])
}

/// What the client of Hero is told when he picks 30 pieces of silk up (0xB034).
fn picks_up(world: &mut World, hero: (SessionId, u32)) -> Vec<u8> {
    let silk = Dropped::Item(Item::new(0, SILK, 30));
    let silk = fall(world, silk, 969.0, 1419.0);
    send(world, hero.0, pickup(silk));
    steps(world, 2);
    let mut told = frames(world, hero.0).into_iter();
    told.find(|(opcode, _)| *opcode == 0xB034).unwrap().1
}

/// They join those that are there.
#[test]
fn a_trader_loads_goods_on_its_transport() {
    let (mut world, hero) = trader();
    let transport = world.cargo(hero.1).unwrap().pet;
    let told = picks_up(&mut world, hero);
    assert_eq!(
        told[..7],
        [&[1, 17][..], &transport.to_le_bytes(), &[0]].concat()
    );
    let loaded = world.cargo(hero.1).unwrap().items;
    assert_eq!(unnumbered(loaded), [Item::new(0, SILK, 40)]);
    assert!(bag(&world, hero.1).is_empty());
}

/// Each of the reasons is asked before those that hold already.
#[test]
fn who_loads_no_goods_is_told_why() {
    let (mut world, hero) = trader();
    let refused = |code: u16| [&[2][..], &code.to_le_bytes()].concat();
    let full = [0, 1].map(|slot| Item::new(slot, SILK, 50));
    load(&mut world, hero.1, &full);
    assert_eq!(picks_up(&mut world, hero), refused(0x1807));
    let transport = world.cargo(hero.1).unwrap().pet;
    world.companion_mut(transport).unwrap().position.x += 1001.0;
    assert_eq!(picks_up(&mut world, hero), refused(4));
    for (suit, code) in [(SUITS[1], 0x186F), (SUITS[2], 0x1863)] {
        let player = world.player_mut(hero.1).unwrap();
        player.character.equipment = vec![Item::one(SUIT_SLOT, suit)];
        assert_eq!(picks_up(&mut world, hero), refused(code));
    }
    world
        .player_mut(hero.1)
        .unwrap()
        .character
        .equipment
        .clear();
    assert_eq!(picks_up(&mut world, hero), refused(0x1864));
}
