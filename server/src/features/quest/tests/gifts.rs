//! The hunt for weasels pays in 330 potions, too, which take two slots, or in an item that
//! the hero chooses.

use packets::agent::quest::QuestRewardOffer;

use super::{after, choose, claim, frames, last_word, talk, with_givers};
use crate::features::testing::{
    enter, item_log, note_items, on_store, opcodes, unnumbered, wire, NotedItems, EUROPEAN, MODEL,
};
use crate::persist::rows::Value;
use crate::quests::tests::{given_a_choice, given_rings, given_with_potions, RINGS};
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

const POTION: u32 = 4;
const TROPHY: u32 = 3951;

/// A hero that is done with the hunt among the `quests`. Its bag has `free` free slots,
/// and in each of the others a potion.
fn hunter(quests: RefData, free: usize) -> (World, SessionId, u32) {
    let (mut world, s, _) = after(14);
    world.disconnect(s);
    let refdata = with_givers(quests);
    let mut world = on_store(world.take_store(), refdata, note_items);
    let (s, uid) = enter(&mut world, "Hero");
    let character = &mut world.player_mut(uid).unwrap().character;
    let slots: Vec<u8> = character.free_slots().skip(free).collect();
    let potions = slots.into_iter().map(|slot| Item::one(slot, POTION));
    character.bag = potions.collect();
    frames(&mut world, s);
    (world, s, uid)
}

/// They go into free slots, not onto the potions that are there. The client is
/// told of them before the rest of the reward, and the item log has them. It hears
/// nothing of gold when the quest gives none.
#[test]
fn a_quest_can_pay_in_items() {
    let (mut world, s, uid) = hunter(given_with_potions(), 2);
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let paid = claim(&mut world, s, 5, vec![]);
    let given = [
        [1, 14, 13, 0, 0, 0, 0, 0, 4, 0, 0, 0, 250, 0],
        [1, 14, 14, 0, 0, 0, 0, 0, 4, 0, 0, 0, 80, 0],
    ];
    assert_eq!(paid[..2], given.map(|told| (0xB034, told.to_vec())));
    let rest = [0x3056, 0x30D5, 0x30EC, 0xB04B, 0xB515];
    assert_eq!(opcodes(&paid[2..]), rest);

    let bag = world.player(uid).unwrap().character.bag.clone();
    let potions = &bag[bag.len() - 2..];
    let stacks = [Item::new(13, POTION, 250), Item::new(14, POTION, 80)];
    assert_eq!(unnumbered(potions), stacks);
    let noted = &world.state::<NotedItems>().0;
    assert_eq!(*noted, [(POTION, 250), (POTION, 80)]);
    let lines = potions.iter().map(|item| -> Vec<Value> {
        let who = [40_u8.into(), 1_u32.into(), 0_u32.into()];
        let amount = u64::from(item.count);
        let what = [item.serial.into(), POTION.into(), amount.into()];
        [who, what].concat()
    });
    assert_eq!(item_log(world), lines.collect::<Vec<_>>());
}

/// The NPC says so, and does not pay either. With room for all of the potions the
/// hero gets its reward.
#[test]
fn a_full_bag_waits_for_the_reward() {
    let (mut world, s, uid) = hunter(given_with_potions(), 1);
    let bag = |world: &World| unnumbered(&world.player(uid).unwrap().character.bag);
    let before = bag(&world);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("05")]);
    let refused = [(0xB04B, vec![1]), (0xB515, vec![2, 1])];
    assert_eq!(claim(&mut world, s, 5, vec![]), refused);
    assert_eq!(bag(&world), before);

    world.player_mut(uid).unwrap().character.bag.pop();
    talk(&mut world, s);
    let ready = QuestRewardOffer {
        quest: 5,
        unused: 4,
        text: "SN_TALK_QNO_CH_SOLDIER_EA1_1_06".to_owned(),
    };
    assert_eq!(choose(&mut world, s, 0), [wire(ready)]);
    let paid = claim(&mut world, s, 5, vec![]);
    assert_eq!(paid.last(), Some(&(0xB515, vec![1])));
}

/// It needs a free slot only for that one, which has the two blue values of the quest.
#[test]
fn the_hero_gets_the_ring_of_its_country() {
    for (model, ring) in [MODEL, EUROPEAN].into_iter().zip(RINGS) {
        let (mut world, s, uid) = hunter(given_rings(), 1);
        world.player_mut(uid).unwrap().character.ref_id = model;
        talk(&mut world, s);
        choose(&mut world, s, 0);
        let paid = claim(&mut world, s, 5, vec![]);
        assert_eq!(paid.last(), Some(&(0xB515, vec![1])));
        let bag = world.player(uid).unwrap().character.bag.iter();
        let rings = bag.filter(|item| RINGS.contains(&item.ref_id));
        let rings = rings.map(|item| {
            (
                item.ref_id,
                item.blue.iter().map(|blue| blue.option).collect(),
            )
        });
        assert_eq!(Vec::from_iter(rings), [(ring, vec![61, 49])]);
    }
}

/// It gets the item, for which it needs a free slot, and nothing for any other answer.
#[test]
fn the_hero_chooses_its_reward() {
    let (mut world, s, _) = hunter(given_a_choice(), 0);
    talk(&mut world, s);
    assert_eq!(choose(&mut world, s, 0), [last_word("05")]);

    let (mut world, s, uid) = hunter(given_a_choice(), 1);
    for chosen in [vec![], vec![5], vec![TROPHY, POTION]] {
        talk(&mut world, s);
        choose(&mut world, s, 0);
        let refused = [(0xB04B, vec![1]), (0xB515, vec![2, 2])];
        assert_eq!(claim(&mut world, s, 5, chosen), refused);
    }
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let paid = claim(&mut world, s, 5, vec![TROPHY]);
    assert_eq!(paid.last(), Some(&(0xB515, vec![1])));
    let bag = world.player(uid).unwrap().character.bag.iter();
    assert_eq!(bag.filter(|item| item.ref_id == TROPHY).count(), 1);
}
