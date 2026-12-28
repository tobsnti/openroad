//! Items that lie on the ground and go into a bag, in-process.

use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind};
use packets::agent::inventory::PlayerPickupAnimation;

use super::{bag, goods, hero, FIREWORK, FOR_A_QUEST, POTION, RARE_BLADE};
use crate::blue::tests::blue;
use crate::features::testing::gold::{fall, pickup};
use crate::features::testing::{
    frames, note_items, send, shard, steps, unnumbered, wire, NotedItems,
};
use crate::placed::Dropped;
use crate::registrar::Registrar;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// Hero with `bag` in her bag, whose slots end before `size`: the world, her
/// session and her uid.
fn with_bag(size: u8, bag: Vec<Item>) -> (World, SessionId, u32) {
    let hero = Character {
        inventory_size: size,
        bag,
        ..hero()
    };
    let (world, cast) = shard(goods(), |_| {}, vec![hero]);
    (world, cast[0].0, cast[0].1)
}

/// `item` falls `apart` units east of Hero, and her client asks for it: the
/// item's uid and what the client is sent in the step after.
fn finds(world: &mut World, hero: SessionId, item: Item, apart: f32) -> (u32, Vec<(u16, Vec<u8>)>) {
    let uid = fall(world, Dropped::Item(item), 969.0 + apart, 1419.0);
    send(world, hero, pickup(uid));
    frames(world, hero);
    steps(world, 1);
    (uid, frames(world, hero))
}

/// A worn Seal blade is shown on the ground with its plus and rarity 3, and goes
/// into the first free slot as what it was. Hero's client is told it like an item
/// of her record: no rent, ref 4052, plus 4, its variance, 70 of its durability of
/// 79, 3 of the blue value 11 and two empty lists.
#[test]
fn an_item_goes_into_the_first_free_slot() {
    let potions = Item::new(13, POTION, 30);
    let (mut world, s, hero) = with_bag(45, vec![potions]);
    let blade = Item {
        serial: 77,
        wear: 9,
        plus: 4,
        variance: 0x0102_0300,
        ..blue(30, RARE_BLADE, &[(11, 3)])
    };
    let uid = fall(&mut world, Dropped::Item(blade), 974.0, 1419.0);
    let seen = frames(&mut world, s);
    let client = world.refdata().spawn_tables();
    let (shown, _) = parse_single_spawn(&seen[0].1, &client).unwrap();
    assert_eq!((shown.ref_id, shown.spawn_rarity), (RARE_BLADE, Some(3)));
    let kind = SpawnKind::Item {
        amount: None,
        name: None,
        opt_level: Some(4),
        owner: None,
    };
    assert_eq!(shown.kind, kind);
    send(&mut world, s, pickup(uid));
    frames(&mut world, s);
    steps(&mut world, 1);
    let bend = PlayerPickupAnimation {
        unique_id: hero,
        rotation: 0,
    };
    let mut told = vec![1, 6, 14, 0, 0, 0, 0, 0xD4, 0x0F, 0, 0, 4];
    told.extend([0, 3, 2, 1, 0, 0, 0, 0]);
    told.extend([70, 0, 0, 0, 1, 11, 0, 0, 0, 3, 0, 0, 0, 1, 0, 2, 0]);
    let picked_up = [
        (0x3016, uid.to_le_bytes().to_vec()),
        wire(bend),
        (0xB034, told),
        (0xB074, vec![2, 0]),
    ];
    assert_eq!(frames(&mut world, s), picked_up);
    let blade = Item { slot: 14, ..blade };
    let held = bag(&world, hero);
    assert_eq!((held[0].ref_id, held[1]), (POTION, blade));
}

/// Its rarity is that of its row, or 1 more if it has blue values, which a loss of
/// durability for good is to the client.
#[test]
fn the_ground_shows_which_items_have_blue_values() {
    let (mut world, s, _) = with_bag(45, Vec::new());
    let plain = Item::one(0, RARE_BLADE);
    let weakened = Item {
        max_durability_cut: 20,
        ..plain
    };
    for (item, rarity) in [(plain, 2), (weakened, 3)] {
        fall(&mut world, Dropped::Item(item), 974.0, 1419.0);
        let seen = frames(&mut world, s);
        let client = world.refdata().spawn_tables();
        let (shown, _) = parse_single_spawn(&seen[0].1, &client).unwrap();
        assert_eq!(shown.spawn_rarity, Some(rarity));
    }
}

/// A find goes onto the first stack that takes all of it, a stack holding 1000:
/// 10 potions onto the 500 in slot 13, then 495 onto the 500 in slot 20. The
/// 491 that neither takes get a slot of their own.
#[test]
fn a_stack_goes_onto_one_that_takes_all_of_it() {
    let stacks = [20, 13].map(|slot| Item::new(slot, POTION, 500));
    let (mut world, s, hero) = with_bag(45, stacks.to_vec());
    for (count, slot, now) in [(10, 13, 510_u16), (495, 20, 995), (491, 14, 491)] {
        let (_, told) = finds(&mut world, s, Item::new(0, POTION, count), 5.0);
        let [low, high] = now.to_le_bytes();
        let answer = vec![1, 6, slot, 0, 0, 0, 0, 4, 0, 0, 0, low, high];
        assert_eq!(told[2], (0xB034, answer));
        let held = bag(&world, hero);
        assert!(held.iter().any(|i| (i.slot, i.count) == (slot, now)));
    }
    assert_eq!(bag(&world, hero).len(), 3);
}

/// Of three pieces for a quest that needs two, Hero gets two, and the third is
/// refused like one that no quest asks for. The modules hear of what she got.
#[test]
fn an_item_for_a_quest_goes_to_who_needs_it() {
    let needs_two = |world: &World, uid, ref_id| {
        let held = bag(world, uid).iter().map(|item| item.count).sum::<u16>();
        ref_id == FOR_A_QUEST && held < 2
    };
    let quest = |r: &mut Registrar| {
        r.wants(needs_two);
        note_items(r);
    };
    let (mut world, cast) = shard(goods(), quest, vec![hero()]);
    let (s, uid) = cast[0];
    let mut answers = Vec::new();
    for _ in 0..3 {
        let (_, told) = finds(&mut world, s, Item::one(0, FOR_A_QUEST), 5.0);
        let answer = told.into_iter().find(|(opcode, _)| *opcode == 0xB034);
        answers.push(answer.expect("each is answered").1);
    }
    assert_eq!([answers[0][0], answers[1][0]], [1, 1]);
    assert_eq!(answers[2], [2, 0x74, 0x18]);
    let held = Item::new(13, FOR_A_QUEST, 2);
    assert_eq!(unnumbered(&bag(&world, uid)), [held]);
    let noted = &world.state::<NotedItems>().0;
    assert_eq!(noted, &[(FOR_A_QUEST, 1), (FOR_A_QUEST, 1)]);
}

/// The refusals of an item, which stays where it is: one for a quest without that
/// quest, and one that nobody picks up, without a walk to it; one for which the
/// bag has no room.
#[test]
fn an_item_that_cannot_be_picked_up_stays() {
    let refused = [
        (FOR_A_QUEST, 100.0, 0x1874_u16),
        (FIREWORK, 100.0, 0x1839),
        (RARE_BLADE, 5.0, 0x1807),
    ];
    for (ref_id, apart, code) in refused {
        let (mut world, s, hero) = with_bag(14, vec![Item::one(13, RARE_BLADE)]);
        let (uid, told) = finds(&mut world, s, Item::one(0, ref_id), apart);
        let [low, high] = code.to_le_bytes();
        let refusal = [(0xB034, vec![2, low, high]), (0xB074, vec![2, 0])];
        assert_eq!(told, refusal, "{ref_id}");
        assert!(world.ground_item(uid).is_some());
        assert_eq!(bag(&world, hero).len(), 1);
    }
}
