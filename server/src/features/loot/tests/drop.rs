//! What a killed monster drops, in-process.

use std::sync::Arc;

use packets::agent::entity_spawn::{parse_single_spawn, SingleTail, SpawnKind};

use super::hero;
use crate::features::testing::fight::{against, arena, armed, until_dead, MANGNYANG};
use crate::features::testing::gold::{add_piles, LIES};
use crate::features::testing::{character, enter, on_store};
use crate::refdata::RefData;
use crate::store::MemoryStore;

/// The Mangnyang, a level 1 monster, which drops 28 to 59 gold
/// (`levelgold.txt:1`), and the first six columns of `leveldata.txt:1`.
fn golden() -> RefData {
    let mut refdata = arena(MANGNYANG);
    refdata.add_levels("1\t118\t1\t0\t0\t24\r\n").unwrap();
    add_piles(&mut refdata);
    refdata.add_level_gold("1\t28\t59\r\n");
    refdata
}

/// A killed Mangnyang drops its gold for Hero in the step it dies, after the
/// EXP (0x3056) and each pile alone (0x3015): an ITEM_ETC_GOLD_01 of 28 to 59
/// gold, owned by Hero's JID, from the Mangnyang (source 5), 10 to 30 units
/// from it, for 180 s. Hero is his account's second character, so his JID is 1
/// and his own id 2.
#[test]
fn a_killed_monster_drops_gold_near_it() {
    let mut store = MemoryStore::default();
    let first = character("First", 969.0, 1419.0);
    store.add_account("Hero", "", vec![first, armed(hero())]);
    let mut world = on_store(Arc::new(store), golden(), |_| {});
    let (s, uid) = enter(&mut world, "Hero");
    assert_eq!(world.player(uid).unwrap().character.id, 2);
    let mob = world.monsters().next().expect("it is placed").0;
    world.fix_gold_drop(1000);
    let at = world.monster(mob).unwrap().position;
    let seen = until_dead(&mut world, s, mob);
    let first = |opcode| seen.iter().position(|f| f.0 == opcode);
    let falls = first(0x3015).expect("a pile falls");
    assert!(first(0x3056).expect("the EXP comes") < falls);
    let (_, body) = &seen[falls];
    let client = world.refdata().spawn_tables();
    let (pile, tail) = parse_single_spawn(body, &client).unwrap();
    let from = SingleTail::Item {
        source: 5,
        dropper: Some(mob),
    };
    assert_eq!((pile.ref_id, pile.spawn_rarity, tail), (1, Some(0), from));
    let SpawnKind::Item {
        amount: Some(amount),
        owner: Some(1),
        ..
    } = pile.kind
    else {
        panic!("{pile:?}");
    };
    assert!((28..=59).contains(&amount), "{amount}");
    assert_eq!(pile.position.region, at.region);
    let apart = (pile.position.x - at.x).hypot(pile.position.z - at.z);
    assert!((10.0..=30.0).contains(&apart), "{apart}");
    let decays = world.ground_item(pile.unique_id).unwrap().decays;
    assert_eq!(decays, world.steps() + LIES);
}

/// With the bench's gold chance fixed (`World::fix_gold_drop`), a kill drops
/// one pile at 1000 per mille and none at 0.
#[test]
fn a_fixed_gold_chance_drops_one_pile_or_none() {
    let piles = |permille| {
        let (mut world, s, _, mob) = against(golden(), hero());
        world.fix_gold_drop(permille);
        until_dead(&mut world, s, mob);
        world.ground_items().count()
    };
    assert_eq!((piles(1000), piles(0)), (1, 0));
}
