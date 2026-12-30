//! The trade between the towns: whoever wears the suit of a trader buys goods into
//! the bag of its transport pet (0x7034 op 19) and sells them out of it to the
//! trader of another town (op 20) [F OpenVSRO, e404152d5].
//!
//! What such a pet carries the pets say ([`World::cargo`]), and what a trader pays
//! is up to [`market`]. A good keeps who bought it, and whoever else has it can sell it
//! only to who buys robbed goods. What the goods of the special sale and some of the
//! traders ask besides is up to [`special`].

use std::iter;

use packets::agent::inventory::{CargoBuyRequest, CargoSellRequest, InventoryOperationResult};
use packets::agent::job::Job;

use super::shop::{good_at, STORE_OPTION};
use super::{character, market, selling, special};
use crate::features::inventory::api::{
    in_slot, operation, tell_gold, NOTHING_THERE, NOT_ENOUGH_GOLD, NOT_POSSIBLE, NO_AMOUNT, NO_ROOM,
};
use crate::outfit::{partners, worn_suit};
use crate::placed::{options, ROBBED_GOODS, TRADE};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Item;
use crate::talk::counter;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Opened>();
    r.timer(Stage::Timers, name_prices);
    operation(r, buy);
    operation(r, sell);
}

/// The item is not for this bag: goods lie in that of a transport pet alone, and
/// nothing else does.
pub(super) const OTHER_BAG: u16 = 0x180B;
const MORE_THAN_A_STACK: u16 = 0x1815;
/// Traders take goods and nothing else, and nobody else takes goods.
const TAKES_NO_SUCH: u16 = 0x1845;
const LEVEL_TOO_LOW: u16 = 0x184E;
/// The character wears no suit of a trader or has no transport pet.
const NO_TRADER: u16 = 0x1860;
const PET_TOO_FAR: u16 = 0x1865;
const NOT_ITS_OWN: u16 = 0x1868;

/// The least level that may buy goods.
const LEVEL: u8 = 20;

/// Who opened the trade with which NPC in this step.
#[derive(Default)]
struct Opened(Vec<(u32, u32)>);

/// The character `uid` opens the trade with `npc`.
pub(super) fn open(world: &mut World, uid: u32, npc: u32) {
    world.state_mut::<Opened>().0.push((uid, npc));
    special::renew(world, uid);
}

/// Who opened the trade hears what the trader pays, a step later: the client forgets
/// all prices when it gets the answer to its request (0xB046).
fn name_prices(world: &mut World) {
    for (uid, npc) in std::mem::take(&mut world.state_mut::<Opened>().0) {
        let trader = world.npc(npc).map_or(0, |npc| npc.ref_id);
        let prices = market::prices(world, trader);
        let session = world.session_of(uid);
        market::tell(world, session.as_slice(), prices);
    }
}

/// The refusals come in the original's order.
fn buy(
    world: &mut World,
    uid: u32,
    request: CargoBuyRequest,
) -> Result<InventoryOperationResult, u16> {
    let CargoBuyRequest {
        cos_unique_id: pet,
        tab,
        slot,
        quantity,
        npc_unique_id: npc,
    } = request;
    if quantity == 0 {
        return Err(NO_AMOUNT);
    }
    let good = good_at(world, uid, npc, tab, slot)?;
    let trader = world.npc(npc).map_or(0, |npc| npc.ref_id);
    let refdata = world.refdata();
    if !refdata.is_trade_good(good.item) {
        return Err(OTHER_BAG);
    }
    let c = character(world, uid);
    let is_trader = worn_suit(refdata, c) == Some(Job::Trader);
    let cargo = world.cargo(uid);
    let cargo = cargo.filter(|cargo| is_trader && cargo.pet == pet);
    let cargo = cargo.ok_or(NO_TRADER)?;
    if c.level < LEVEL {
        return Err(LEVEL_TOO_LOW);
    }
    special::may_buy(world, uid, trader, good.item)?;
    if !cargo.in_reach {
        return Err(PET_TOO_FAR);
    }
    if u32::from(quantity) > refdata.max_stack(good.item) {
        return Err(MORE_THAN_A_STACK);
    }
    let mut free = (0..cargo.size).filter(|slot| in_slot(cargo.items, *slot).is_none());
    let lands = free.next().ok_or(NO_ROOM)?;
    let price = good.price * u64::from(quantity);
    let tax = world.tax(trader, uid, price);
    let cost = price.saturating_add_signed(tax);
    if cost > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let mut bought = Item {
        bought_by: c.id,
        ..Item::new(lands, good.item, quantity)
    };
    let of_the_sale = refdata.is_special_good(good.item);
    world.number(&mut bought);
    let cargo = world.cargo_mut(uid).expect("it was just looked into");
    cargo.push(bought);
    let player = world.player_mut(uid).expect("it buys something");
    player.character.gold -= cost;
    tell_gold(world, uid, 0);
    world.take_tax(trader, tax);
    if of_the_sale {
        special::bought(world, uid);
    }
    Ok(InventoryOperationResult::BuyIntoPet {
        cos_unique_id: pet,
        tab,
        slot,
        destinations: vec![lands],
        quantity,
    })
}

fn sell(
    world: &mut World,
    uid: u32,
    request: CargoSellRequest,
) -> Result<InventoryOperationResult, u16> {
    let CargoSellRequest {
        cos_unique_id: pet,
        slot,
        quantity,
        npc_unique_id: npc,
    } = request;
    if quantity == 0 {
        return Err(NO_AMOUNT);
    }
    let trader = counter(world, uid, npc, STORE_OPTION)?;
    let cargo = world.cargo(uid).filter(|cargo| cargo.pet == pet);
    let good = cargo.and_then(|cargo| in_slot(cargo.items, slot));
    let good = good.ok_or(NOTHING_THERE)?;
    let price = selling::offer(world, uid, trader, &good, quantity)?;
    market::stock_up(world, npc, good.ref_id, quantity);
    let paid = selling::pay(world, uid, trader, good.ref_id, quantity, price);
    let cargo = world.cargo_mut(uid).expect("it was just looked into");
    let sold = selling::take(cargo, slot, quantity);
    let number = selling::keep(world, uid, sold, paid);
    Ok(InventoryOperationResult::SellFromPet {
        cos_unique_id: pet,
        slot,
        quantity,
        npc_unique_id: npc,
        number,
    })
}

/// How much more than their price `quantity` pieces of `good` brought, 0 for less and `None`
/// for what is no trade good.
pub(super) fn profit(refdata: &RefData, good: u32, quantity: u16, gold: u64) -> Option<u64> {
    let row = refdata.item(good).filter(|_| refdata.is_trade_good(good))?;
    Some(gold.saturating_sub(row.price() * u64::from(quantity)))
}

/// What the goods that the character `uid` sells for `paid` earn, that is `profit` without its
/// party, and who gets how much gold for them, by their unique ids.
///
/// Thieves get the same each, and all of them 5 % more for each but the first. The goods of a
/// trader earn 5 % more for each other trader. If there are hunters, four parts of that are for
/// the trader and one, and 5 % on top, for each of them.
pub(super) fn shared(world: &World, uid: u32, profit: u64, paid: u64) -> (u64, Vec<(u32, u64)>) {
    let suit = worn_suit(world.refdata(), character(world, uid));
    match suit.filter(|_| profit > 0) {
        Some(Job::Thief) => {
            let thieves = partners(world, uid, Job::Thief);
            let n = thieves.len() as u64;
            let each = paid * (19 + n) / (20 * n);
            (profit, thieves.into_iter().map(|uid| (uid, each)).collect())
        }
        Some(Job::Trader) => {
            let traders = partners(world, uid, Job::Trader).len() as u64;
            let profit_of_all = profit * (19 + traders) / 20;
            let hunters = partners(world, uid, Job::Hunter);
            let parts = 4 + hunters.len() as u64;
            let own = paid.saturating_sub(profit) + profit_of_all * 4 / parts;
            let each = profit_of_all * 21 / (20 * parts);
            let hunters = hunters.into_iter().map(|uid| (uid, each));
            let shares = iter::once((uid, own)).chain(hunters);
            (profit_of_all, shares.collect())
        }
        _ => (profit, vec![(uid, paid)]),
    }
}

/// Whether the trader takes `item` of the character `uid`: a good only from who bought it,
/// unless it buys robbed ones, and from none whose quest with a trader of the sale is not done.
pub(super) fn takes(world: &World, uid: u32, trader: u32, item: &Item) -> Result<(), u16> {
    let refdata = world.refdata();
    let offers = options(refdata, trader);
    let trades = offers.contains(&TRADE);
    if !refdata.is_trade_good(item.ref_id) {
        return if trades { Err(TAKES_NO_SUCH) } else { Ok(()) };
    }
    let c = character(world, uid);
    let in_reach = world.cargo(uid).is_some_and(|cargo| cargo.in_reach);
    let quest = special::may_sell(world, uid, trader);
    match worn_suit(refdata, c) {
        None | Some(Job::Hunter) => Err(NOT_POSSIBLE),
        _ if !trades => Err(TAKES_NO_SUCH),
        _ if quest.is_err() => quest,
        _ if item.bought_by != c.id && !offers.contains(&ROBBED_GOODS) => Err(NOT_ITS_OWN),
        _ if !in_reach => Err(PET_TOO_FAR),
        _ => Ok(()),
    }
}
