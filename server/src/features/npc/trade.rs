//! The trade between the towns: whoever wears the suit of a trader buys goods into
//! the bag of its transport pet (0x7034 op 19) and sells them out of it to the
//! trader of another town (op 20) [F OpenVSRO, e404152d5].
//!
//! What such a pet carries the pets say ([`World::cargo`]), and what a trader pays
//! is up to [`market`]. A good keeps who bought it, and whoever else has it cannot sell
//! it here.

use packets::agent::character_data::{ItemClass, ItemClassResolver};
use packets::agent::inventory::{CargoBuyRequest, CargoSellRequest, InventoryOperationResult};
use packets::agent::job::Job;

use super::shop::{good_at, STORE_OPTION};
use super::{character, market, selling};
use crate::features::inventory::api::{
    in_slot, operation, tell_gold, NOTHING_THERE, NOT_ENOUGH_GOLD, NOT_POSSIBLE, NO_AMOUNT, NO_ROOM,
};
use crate::outfit::worn_suit;
use crate::placed::{options, TRADE};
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
/// Some goods are sold only in a sale on certain days, and this server has none.
const NO_SALE: u16 = 0x18AF;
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

/// Whether item `item` is a good that is sold only in a sale.
fn is_special(refdata: &RefData, item: u32) -> bool {
    let class = refdata.items().item_class(item);
    class == ItemClass::Expendable { tid3: 8, tid4: 2 }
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
    if is_special(refdata, good.item) {
        return Err(NO_SALE);
    }
    if !cargo.in_reach {
        return Err(PET_TOO_FAR);
    }
    if u32::from(quantity) > refdata.max_stack(good.item) {
        return Err(MORE_THAN_A_STACK);
    }
    let mut free = (0..cargo.size).filter(|slot| in_slot(cargo.items, *slot).is_none());
    let lands = free.next().ok_or(NO_ROOM)?;
    let cost = good.price * u64::from(quantity);
    if cost > c.gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let mut bought = Item {
        bought_by: c.id,
        ..Item::new(lands, good.item, quantity)
    };
    world.number(&mut bought);
    let cargo = world.cargo_mut(uid).expect("it was just looked into");
    cargo.push(bought);
    let player = world.player_mut(uid).expect("it buys something");
    player.character.gold -= cost;
    tell_gold(world, uid, 0);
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
    let offer = selling::offer(world, uid, trader, &good, quantity)?;
    market::stock_up(world, npc, good.ref_id, quantity);
    let cargo = world.cargo_mut(uid).expect("it was just looked into");
    let sold = selling::take(cargo, slot, quantity);
    let number = selling::pay(world, uid, sold, offer);
    Ok(InventoryOperationResult::SellFromPet {
        cos_unique_id: pet,
        slot,
        quantity,
        npc_unique_id: npc,
        number,
    })
}

/// The experience for its job that the character `uid` gets when it sells `quantity` of `good`
/// for `gold`: a part of what it earned by that, and a greater one while its pet carries
/// little, the goods it sells now among them [F OpenVSRO, e404152d5].
pub(super) fn experience(world: &World, uid: u32, good: u32, quantity: u16, gold: u64) -> u32 {
    let refdata = world.refdata();
    let row = refdata.item(good).filter(|_| refdata.is_trade_good(good));
    let spent = row.map_or(gold, |row| row.price() * u64::from(quantity));
    let earned = gold.saturating_sub(spent);
    if earned == 0 {
        return 0;
    }
    let carries_little = world.cargo(uid).is_some_and(|cargo| cargo.stage() == 1);
    let tenths = match worn_suit(refdata, character(world, uid)) {
        Some(Job::Thief) => 4,
        _ if carries_little => 8,
        _ => 5,
    };
    u32::try_from((earned * tenths / 10).max(1)).unwrap_or(u32::MAX)
}

/// Whether the trader takes `item` of the character `uid`: a good only from who bought it.
pub(super) fn takes(world: &World, uid: u32, trader: u32, item: &Item) -> Result<(), u16> {
    let refdata = world.refdata();
    let trades = options(refdata, trader).contains(&TRADE);
    if !refdata.is_trade_good(item.ref_id) {
        return if trades { Err(TAKES_NO_SUCH) } else { Ok(()) };
    }
    let c = character(world, uid);
    let in_reach = world.cargo(uid).is_some_and(|cargo| cargo.in_reach);
    match worn_suit(refdata, c) {
        None | Some(Job::Hunter) => Err(NOT_POSSIBLE),
        _ if !trades => Err(TAKES_NO_SUCH),
        _ if item.bought_by != c.id => Err(NOT_ITS_OWN),
        _ if !in_reach => Err(PET_TOO_FAR),
        _ => Ok(()),
    }
}
