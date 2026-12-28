//! Three traders ask the merchant for whatever comes to mind.

use std::collections::BTreeMap;

use fastrand::Rng;

use super::market::{buy, fetch, refdata, search, BLADES, FINE_BLADE, POTIONS};
use super::*;

const NAMES: [&str; 3] = ["Hero", "Kiro", "Lin"];

/// Mostly for a good there is, with what is known of it.
fn request(chance: &mut Rng, world: &World, uid: u32) -> Packet {
    let goods = &world.state::<Goods>().0;
    let ids: Vec<u32> = goods.iter().map(|(id, _)| id).chain([0]).collect();
    let id = ids[chance.usize(..ids.len())];
    let bag = &hero_of(world, uid).bag;
    match chance.u8(..6) {
        0 if !bag.is_empty() => {
            let item = &bag[chance.usize(..bag.len())];
            let price = [999_999, PRICE, 1_234_567][chance.usize(..3)];
            let offer = offer(item.slot, item.ref_id, item.count.into());
            let offers = vec![ConsignmentOffer { price, ..offer }];
            ConsignmentRegisterRequest { offers }.into()
        }
        0 | 1 => take_back(id).into(),
        2 => ConsignmentUnregisterRequest::AllExpired.into(),
        3 => search(chance.u8(1..4), 0, [BLADES, POTIONS][chance.usize(..2)]).into(),
        4 => buy(id, goods.get(id).map_or("", |good| &good.seller)).into(),
        _ => fetch(&[id]).into(),
    }
}

/// All gold, and how much there is of each item, with the traders and with the
/// merchant.
fn all_there_is(world: &World) -> (u64, BTreeMap<u32, u64>) {
    let goods = || world.state::<Goods>().0.iter().map(|(_, good)| good);
    let traders = || world.players().map(|(_, trader)| &trader.character);
    let held = goods().map(|good| match good.item {
        Some(_) => good.deposit,
        None => good.deposit + good.price,
    });
    let gold = traders().map(|trader| trader.gold).chain(held).sum();
    let mut pieces = BTreeMap::new();
    let bags = traders().flat_map(|trader| &trader.bag);
    for item in bags.chain(goods().filter_map(|good| good.item.as_ref())) {
        *pieces.entry(item.ref_id).or_default() += u64::from(item.count);
    }
    (gold, pieces)
}

/// In whatever order they ask, no item appears or is lost, and no gold but the fee
/// of a good that left the merchant. A later server has it all too.
#[test]
fn gold_and_items_add_up_whatever_is_asked() {
    let trader = |name| Character {
        gold: 5 * PRICE,
        inventory_size: BAG_START + 6,
        bag: vec![
            item(13, BLADE, 1),
            item(14, POTION, 9),
            item(15, FINE_BLADE, 1),
        ],
        ..character(name, 969.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata(), note_items, NAMES.map(trader).to_vec());
    for (session, _) in &cast {
        talk(&mut world, *session);
    }
    let mut chance = Rng::with_seed(1);
    let (mut gold, pieces) = all_there_is(&world);
    let mut fetched = 0;
    for _ in 0..3_000 {
        let before: Vec<(u32, Good)> = {
            let goods = world.state::<Goods>().0.iter();
            goods.map(|(id, good)| (id, good.clone())).collect()
        };
        let (session, uid) = cast[chance.usize(..cast.len())];
        let request = request(&mut chance, &world, uid);
        ask(&mut world, session, request);
        for (id, good) in before {
            let goods = &mut world.state_mut::<Goods>().0;
            match goods.get_mut(id) {
                None if good.item.is_none() => {
                    gold -= good.selling_fee;
                    fetched += 1;
                }
                None => gold -= good.deposit,
                Some(good) if good.state == consignment_state::FOR_SALE && chance.u8(..) == 0 => {
                    good.ends = in_days(0);
                    steps(&mut world, MINUTE);
                }
                Some(_) => {}
            }
        }
        assert_eq!(all_there_is(&world), (gold, pieces.clone()));
    }
    assert!(fetched > 20, "only {fetched} goods were sold and fetched");
    let mut later = on_store(world.take_store(), refdata(), |_| {});
    for name in NAMES {
        enter(&mut later, name);
    }
    assert_eq!(all_there_is(&later), (gold, pieces));
}
