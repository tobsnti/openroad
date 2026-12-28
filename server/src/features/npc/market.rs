//! What the traders pay for the goods of other towns (0x30E0, 0x74D4)
//! [F OpenVSRO, e404152d5].
//!
//! Idea: a trader pays a rate of the price of a good, and the more of the good it
//! has in stock, the lower is the rate. What is sold to it adds to the stock, and
//! time takes from it. So the stock is all there is to keep; the rate and the price
//! follow from it and from the user's `itemquotation.tsv` ([`ItemQuotation`]).
//! Without that file no trader has a rate, and each pays the SellPrice of the
//! itemdata, which the client shows for a good it was told no price of.

use packets::agent::market::{
    GoodsPrice, GoodsPricesUpdate, GoodsRate, GoodsRatesRequest, GoodsRatesResponse,
};
use packets::Packet;
use sro_textdata::quotation::ItemQuotation;

use crate::persist::Kept;
use crate::placed::{options, ROBBED_GOODS};
use crate::registrar::{Phases, Registrar};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Market>("npc", &[include_str!("migrations/0001_market.sql")]);
    r.timer(Stage::World, run_down);
    r.handle(rates, Phases::GAME);
}

/// How many pieces the traders have in stock, by the numbers of the quotations.
/// Without an entry it is what the quotation says.
pub(super) struct Market(pub Kept<Stock>);

#[derive(Clone)]
pub(super) struct Stock(pub u32);

/// How often the stocks go down, by a step of the quotation each time.
const RUNS_DOWN: u64 = 10 * 60 * STEPS_PER_SECOND;

/// What `trader` pays now for `count` pieces of `good`, `None` without a rate for it. Who
/// buys robbed goods has none, and pays 75 % of the price of any.
pub(super) fn paid(world: &World, trader: u32, good: u32, count: u16) -> Option<u64> {
    let refdata = world.refdata();
    let count = u64::from(count);
    if options(refdata, trader).contains(&ROBBED_GOODS) {
        return Some(whole(world, good) * count * 3 / 4);
    }
    let quotation = refdata.quotations().get(&(trader, good))?;
    Some(price(world, quotation) * count)
}

/// What `trader` pays now for each good it has a rate for.
pub(super) fn prices(world: &World, trader: u32) -> Vec<GoodsPrice> {
    let quotations = world.refdata().quotations_of(trader);
    let prices = quotations.map(|quotation| GoodsPrice {
        item: quotation.item,
        price: price(world, quotation) as u32,
    });
    prices.collect()
}

/// Tells the clients of `sessions` what a trader pays, those whose characters have
/// a pet with goods.
pub(super) fn tell(world: &mut World, sessions: &[SessionId], prices: Vec<GoodsPrice>) {
    if prices.is_empty() {
        return;
    }
    let has_goods = |session: &SessionId| {
        let uid = world.uid(*session).ok();
        let cargo = uid.and_then(|uid| world.cargo(uid));
        cargo.is_some_and(|cargo| !cargo.items.is_empty())
    };
    let sellers = sessions.iter().copied().filter(has_goods);
    let sellers: Vec<SessionId> = sellers.collect();
    let prices = GoodsPricesUpdate { prices };
    world.broadcast(&sellers, Packet::GoodsPricesUpdate(prices));
}

/// The trader `npc` gets `count` pieces of `good`. Who sees it and has goods hears of the new
/// price, so who sells the last of its goods has to have them still.
pub(super) fn stock_up(world: &mut World, npc: u32, good: u32, count: u16) {
    let trader = world.npc(npc).map_or(0, |npc| npc.ref_id);
    let quotations = world.refdata().quotations();
    let Some(&quotation) = quotations.get(&(trader, good)) else {
        return;
    };
    let before = price(world, &quotation);
    let (_, most) = limits(&quotation);
    let has = stock(world, &quotation) + u32::from(count);
    put(world, &quotation, has.min(most));
    let price = price(world, &quotation);
    if price != before {
        let observers = world.observers(npc);
        let price = price as u32;
        tell(world, &observers, vec![GoodsPrice { item: good, price }]);
    }
}

fn run_down(world: &mut World) {
    if !fires(world.steps(), RUNS_DOWN) {
        return;
    }
    let quotations = world.refdata().quotations().values();
    let quotations: Vec<ItemQuotation> = quotations.copied().collect();
    for quotation in quotations {
        let (least, most) = limits(&quotation);
        let left = stock(world, &quotation).saturating_sub(quotation.step);
        put(world, &quotation, left.min(most).max(least));
    }
    let npcs = world.npcs().map(|(uid, npc)| (uid, npc.ref_id));
    let npcs: Vec<(u32, u32)> = npcs.collect();
    for (npc, trader) in npcs {
        let (observers, prices) = (world.observers(npc), prices(world, trader));
        tell(world, &observers, prices);
    }
}

/// 0x74D4: the rates of a trader, wherever the character is.
fn rates(world: &mut World, session: SessionId, request: GoodsRatesRequest) -> Result<(), Reason> {
    let quotations = world.refdata().quotations_of(request.trader);
    let rates = quotations.map(|quotation| GoodsRate {
        item: quotation.item,
        percent: percent(quotation, stock(world, quotation)),
    });
    let rates = GoodsRatesResponse {
        rates: rates.collect(),
    };
    world.send(session, Packet::GoodsRatesResponse(rates));
    Ok(())
}

fn stock(world: &World, quotation: &ItemQuotation) -> u32 {
    let stock = world.state::<Market>().0.get(quotation.id);
    stock.map_or(quotation.stock, |stock| stock.0)
}

fn put(world: &mut World, quotation: &ItemQuotation, pieces: u32) {
    if stock(world, quotation) != pieces {
        let stocks = &mut world.state_mut::<Market>().0;
        stocks.insert(quotation.id, Stock(pieces));
    }
}

fn price(world: &World, quotation: &ItemQuotation) -> u64 {
    let percent = percent(quotation, stock(world, quotation));
    whole(world, quotation.item) * u64::from(percent) / 100
}

/// The price of `good` in the itemdata.
fn whole(world: &World, good: u32) -> u64 {
    let good = world.refdata().items().get(&(good as i32));
    good.map_or(0, |good| good.price())
}

/// The rate at a stock of so many pieces, in percent. It is cut off, and so are
/// the errors of the original's `f32`: 1.88 makes 187.
fn percent(quotation: &ItemQuotation, stock: u32) -> u16 {
    let more = f64::from(stock) - f64::from(quotation.stock);
    let less = (more / f64::from(quotation.step) * 0.01) as f32;
    let rate = (quotation.rate - less).min(quotation.highest);
    (f64::from(rate.max(quotation.lowest)) * 100.0) as u16
}

/// The stocks between which the rate changes.
fn limits(quotation: &ItemQuotation) -> (u32, u32) {
    let pieces = |rate: f32| f64::from(rate * quotation.step as f32) / 0.01;
    let usual = f64::from(quotation.stock);
    let least = usual - pieces(quotation.highest - quotation.rate);
    let most = usual + pieces(quotation.rate - quotation.lowest);
    (least as u32, most as u32)
}
