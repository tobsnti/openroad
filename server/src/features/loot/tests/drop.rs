//! What a killed monster drops, in-process.

use std::sync::Arc;

use glam::Vec2;
use packets::agent::entity_spawn::{parse_single_spawn, SingleTail, SpawnKind};

use super::super::ground::lay;
use super::{add_goods, golden, hero, POTION};
use crate::features::testing::fight::{against, arena, armed, until_dead};
use crate::features::testing::gold::{add_piles, LIES};
use crate::features::testing::{character, enter, on_store, row, shard, REGION};
use crate::ground::Ground;
use crate::placed::Dropped;
use crate::store::{Character, Item, MemoryStore};
use crate::world::World;

/// A killed Mangnyang drops its gold for Hero in the step it dies, after the
/// EXP (0x3056) and each pile alone (0x3015): an ITEM_ETC_GOLD_01 of 28 to 59
/// gold, owned by Hero's JID, from the Mangnyang (source 5), 8 to 20 units from
/// it, for 180 s. Hero is his account's second character, so his JID is 1 and
/// his own id 2.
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
    assert!((8.0..=20.0).contains(&apart), "{apart}");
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

/// What the tables have for the Mangnyang's level falls too, and for Hero: a
/// pill that is certain, three of them at once.
#[test]
fn a_killed_monster_drops_items_for_its_killer() {
    let mut data = golden();
    let kind = [(9, "3"), (10, "3"), (11, "2"), (12, "1")];
    let pill = [(1, "5"), (13, "180000"), (61, "1")];
    data.add_items(&row(161, &[&kind[..], &pill].concat()))
        .unwrap();
    let certain = row(15, &[(0, "1"), (1, "1")]);
    data.add_drops(|file| match file {
        "refdropitemassign.tsv" => "1\t5\t1\t100\t-1\t3\n",
        "refdropclasssel_cure.tsv" => &certain,
        _ => "",
    })
    .unwrap();
    let hero = Character {
        level: 1,
        max_level: 1,
        ..hero()
    };
    let (mut world, s, uid, mob) = against(data, hero);
    until_dead(&mut world, s, mob);
    let items = world.ground_items().map(|(_, item)| item);
    let items = items.filter(|item| matches!(item.what, Dropped::Item(_)));
    let items: Vec<_> = items.collect();
    let [pills] = items[..] else {
        panic!("{items:?}");
    };
    assert_eq!(pills.what, Dropped::Item(Item::new(0, 5, 3)));
    assert_eq!(pills.owner.map(|owner| owner.jid), world.jid(uid));
}

/// What a module lets fall besides the loot lies there for whom it says, here
/// for Bela, who did nothing.
#[test]
fn a_module_lets_an_item_fall_for_whom_it_says() {
    fn for_another(world: &mut World, killer: u32, _: u32) -> Vec<(u32, Item)> {
        let mut players = world.players().map(|(uid, _)| uid);
        let other = players.find(|&uid| uid != killer).expect("Bela is there");
        vec![(other, Item::one(0, POTION))]
    }
    let mut data = golden();
    add_goods(&mut data);
    let cast = vec![armed(hero()), character("Bela", 969.0, 1419.0)];
    let (mut world, cast) = shard(data, |r| r.drops(for_another), cast);
    world.fix_gold_drop(0);
    let mob = world.monsters().next().expect("it is placed").0;
    until_dead(&mut world, cast[0].0, mob);
    let fallen = world.ground_items().map(|(_, item)| *item);
    let fallen: Vec<_> = fallen.collect();
    let [potion] = fallen[..] else {
        panic!("{fallen:?}");
    };
    assert_eq!(potion.what, Dropped::Item(Item::one(0, POTION)));
    assert_eq!(potion.dropper, mob);
    assert_eq!(potion.owner.map(|owner| owner.jid), world.jid(cast[1].1));
}

/// What a unique drops lands 10 to 30 units from it.
#[test]
fn a_uniques_loot_lies_further_away() {
    let mut data = arena("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    add_piles(&mut data);
    let (mut world, _) = shard(data, |_| {}, vec![]);
    let (mob, monster) = world.monsters().next().expect("she is placed");
    let at = monster.position;
    let gold = Dropped::Gold {
        ref_id: 1,
        amount: 1,
    };
    for _ in 0..200 {
        lay(&mut world, gold, mob, at, None);
    }
    let lies = world.ground_items().map(|(_, item)| item.position);
    let apart: Vec<_> = lies.map(|p| (p.x - at.x).hypot(p.z - at.z)).collect();
    assert!(apart.iter().all(|apart| (10.0..=30.0).contains(apart)));
    assert!(apart.iter().any(|apart| *apart > 20.0));
}

/// Loot lies on the ground, here a slope, and what would land beyond a wall
/// 6 units from the Mangnyang lies before it.
#[test]
fn loot_lies_on_the_ground_before_a_wall() {
    const WALL: f32 = 1425.0;
    let height = |z: f32| z / 10.0;
    let mut data = golden();
    let wall = (Vec2::new(0.0, WALL), Vec2::new(1920.0, WALL));
    data.ground = Ground::ridges(REGION, height, vec![wall]);
    let (mut world, _) = shard(data, |_| {}, vec![]);
    let (mob, monster) = world.monsters().next().expect("it is placed");
    let at = monster.position;
    let gold = Dropped::Gold {
        ref_id: 1,
        amount: 1,
    };
    for _ in 0..200 {
        lay(&mut world, gold, mob, at, None);
    }
    let lies = world.ground_items().map(|(_, item)| item.position);
    let lies: Vec<_> = lies.collect();
    assert!(lies.iter().all(|p| (p.y - height(p.z)).abs() < 0.01));
    assert!(lies.iter().all(|p| p.z < WALL));
    let at_the_wall = lies.iter().filter(|p| p.z > WALL - 0.3);
    assert!(at_the_wall.count() > 40);
}
