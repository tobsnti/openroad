//! Buying in the item mall (0x7034 op 24) [F OpenVSRO, e404152d5].

use packets::agent::character_data::ItemClassResolver;
use packets::agent::inventory::InventoryOperationResult;
use packets::agent::mall::MallBuyRequest;
use sro_textdata::shops::{ShopCurrency, ShopGood};

use super::silk;
use crate::clock::{civil_time, unix_now};
use crate::features::inventory::api::{operation, NOTHING_THERE, NO_ROOM, NO_SUCH_SLOT};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    operation(r, buy);
}

/// There is no such shop, or nobody can buy that many. The client shows no text.
const IMPOSSIBLE: u16 = 2;
/// The client shows another package in the slot.
const OTHER_PACKAGE: u16 = 0x18AB;
const NOT_ON_SALE_NOW: u16 = 0x18AA;

/// The item log's number for what a character buys in the mall.
const BOUGHT: u8 = 35;

/// Buys what the mall sells there. The refusals come in the original's order, a full
/// bag ahead of too little silk. The original also checks how many of a good are
/// left, which the user's data limit for none.
fn buy(
    world: &mut World,
    uid: u32,
    request: MallBuyRequest,
) -> Result<InventoryOperationResult, u16> {
    let MallBuyRequest {
        group,
        shop,
        tab,
        slot,
        package,
        quantity,
        points,
        package_id: _,
    } = request;
    let refdata = world.refdata();
    let store = refdata.mall_shop(group, shop).ok_or(IMPOSSIBLE)?;
    let goods = &store.tab(tab).ok_or(NO_SUCH_SLOT)?.goods;
    if quantity == 0 {
        return Err(IMPOSSIBLE);
    }
    let good = goods.iter().find(|good| good.slot == slot);
    let good = good.ok_or(NOTHING_THERE)?;
    if good.package != package {
        return Err(OTHER_PACKAGE);
    }
    let item = refdata.item_named(&good.item_codename);
    let item = item.ok_or(NOTHING_THERE)?;
    let (pieces, count) = good.stacks(refdata.items().item_class(item), quantity);
    if pieces > ShopGood::MOST_PIECES || u32::from(count) > refdata.max_stack(item) {
        return Err(IMPOSSIBLE);
    }
    let buyer = &world.player(uid).ok_or(IMPOSSIBLE)?.character;
    let pieces = usize::from(pieces);
    let slots: Vec<u8> = buyer.free_slots().take(pieces).collect();
    if slots.len() < pieces {
        return Err(NO_ROOM);
    }
    if !refdata.mall().sells(&package, civil_time(unix_now())) {
        return Err(NOT_ON_SALE_NOW);
    }
    // All that the user's data sell in the mall costs silk, and none takes points.
    if good.currency != ShopCurrency::Silk || points > 0 {
        return Err(IMPOSSIBLE);
    }
    let price = good.price * u64::from(quantity);
    silk::pay(world, uid, price)?;
    for slot in &slots {
        let mut bought = Item::new(*slot, item, count);
        world.log_item(BOUGHT, (uid, None), &mut bought);
        let buyer = world.player_mut(uid).expect("found above");
        buyer.character.bag.push(bought);
    }
    Ok(InventoryOperationResult::BuyFromMall {
        group,
        shop,
        tab,
        slot,
        destinations: slots,
        quantity,
    })
}
