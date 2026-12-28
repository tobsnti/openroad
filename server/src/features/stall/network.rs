//! The stall network: from anywhere in a town a character searches what the stalls that are in
//! it sell (0x7461), and buys it without going there (0x7463) [F OpenVSRO, e404152d5].
//!
//! OpenVSRO has the end of a purchase, but no reader for the requests. So it is ours in which
//! order the goods come, what is checked before a purchase, and when the owner pays its fee.

use std::collections::HashMap;

use packets::agent::stall_network::{
    stall_network_fee, stall_network_search, NetworkGood, StallNetworkBuyRequest,
    StallNetworkBuyResponse, StallNetworkLeaveRequest, StallNetworkSearchRequest,
    StallNetworkSearchResponse,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::state::{Stalls, Ware};
use super::visitor::{pass, tell_sold};
use super::{is_busy, BUSY, SHOWN};
use crate::features::inventory::api::{give, tell_gold};
use crate::held::held_item;
use crate::registrar::{Phases, Registrar};
use crate::store::Item;
use crate::world::{Reason, SessionId, World};

const ON_A_PAGE: usize = 15;

/// The number of pages is a byte.
const MOST_FOUND: usize = ON_A_PAGE * u8::MAX as usize;

// The codes of `{2, code}` [F OpenVSRO, e404152d5].
const ONLY_IN_A_TOWN: u16 = 0x3C49;
/// It is sold, taken out, or sold for another price now.
const NOT_THERE: u16 = 0x3C4F;
const NOT_ENOUGH_GOLD: u16 = 0x3C52;
const BAG_FULL: u16 = 0x3C53;

/// The fee in the item log. The number is ours, as none of the original is known for it.
const FEE: u8 = 253;

/// What a sale brings the buyer now and then, and the seller as well, and from which price on
/// [F OpenVSRO, e404152d5].
const BLESSING: &str = "ITEM_ETC_WARENETWORK_EVENT";
const BLESSED_FROM: u64 = 100_000;
const BLESSED_PER_MILLE: u32 = 1;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Found>();
    r.handle(search, Phases::GAME);
    r.handle(leave, Phases::GAME);
    r.handle(buy, Phases::GAME);
    r.on_leave(forget);
}

/// What the last search of each character found.
#[derive(Default)]
struct Found(HashMap<u32, Vec<Find>>);

/// Where a good was found, and the serial number of its item.
#[derive(Clone, Copy)]
struct Find {
    owner: u32,
    slot: u8,
    serial: u64,
}

impl Find {
    /// The good, if it is still there.
    fn ware(self, world: &World) -> Option<Ware> {
        let stall = world.state::<Stalls>().of(self.owner)?;
        let ware = stall.ware(self.slot).ok()?;
        (stall.is_in_network() && ware.item.serial == self.serial).then_some(ware)
    }

    fn shown(self, world: &World) -> Option<NetworkGood> {
        let ware = self.ware(world)?;
        let item = Item {
            slot: self.slot,
            ..ware.item
        };
        let row = world.refdata().item(item.ref_id);
        let level = row.and_then(ItemDataRow::required_level).unwrap_or(0);
        Some(NetworkGood {
            item: held_item(&item, world).expect(SHOWN),
            stall: self.owner,
            seller: world.player(self.owner)?.character.name.clone(),
            pieces: item.count,
            level: level.try_into().unwrap_or(u8::MAX),
            price: ware.price,
            item_id: item.serial,
        })
    }
}

pub(super) fn in_town(world: &World, uid: u32) -> bool {
    let player = world.player(uid);
    player.is_some_and(|p| !world.refdata().is_battlefield(p.character.position.region))
}

fn search(
    world: &mut World,
    session: SessionId,
    request: StallNetworkSearchRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = if in_town(world, uid) {
        if request.step != stall_network_search::PAGE {
            let found = cheapest(world, request.kind, request.grade);
            world.state_mut::<Found>().0.insert(uid, found);
        }
        page(world, uid, request.page)
    } else {
        StallNetworkSearchResponse::Refused {
            code: ONLY_IN_A_TOWN,
        }
    };
    world.send(session, Packet::StallNetworkSearchResponse(answer));
    Ok(())
}

/// The goods of this kind and, unless it is 0, of this grade, the cheapest first.
fn cheapest(world: &World, kind: u32, grade: u8) -> Vec<Find> {
    let refdata = world.refdata();
    let is_meant = |ref_id| {
        let of_grade = || refdata.item(ref_id).and_then(ItemDataRow::grade);
        refdata.kind(ref_id) == Some(kind) && (grade == 0 || of_grade() == Some(grade.into()))
    };
    let mut found = Vec::new();
    for (owner, stall) in world.state::<Stalls>().in_network() {
        let meant = stall.wares().filter(|(_, ware)| is_meant(ware.item.ref_id));
        found.extend(meant.map(|(slot, ware)| {
            let serial = ware.item.serial;
            (
                ware.price,
                Find {
                    owner,
                    slot,
                    serial,
                },
            )
        }));
    }
    found.sort_by_key(|(price, _)| *price);
    found.truncate(MOST_FOUND);
    found.into_iter().map(|(_, find)| find).collect()
}

/// A page of what the character `uid` found. It lacks what is not there any more, and the other
/// pages stay as they were.
fn page(world: &World, uid: u32, page: u8) -> StallNetworkSearchResponse {
    let found = world.state::<Found>().0.get(&uid);
    let mut pages = found.map_or(&[][..], Vec::as_slice).chunks(ON_A_PAGE);
    // The client goes on waiting for a search that has no page.
    let count = pages.len().max(1);
    let on_page = pages.nth(page.into()).unwrap_or_default().iter();
    let goods: Vec<NetworkGood> = on_page.filter_map(|find| find.shown(world)).collect();
    let count = count.try_into().expect("a search finds no more pages");
    StallNetworkSearchResponse::found(count, &goods, world.refdata().items()).expect(SHOWN)
}

/// 0x7462: the window closed.
fn leave(world: &mut World, session: SessionId, _: StallNetworkLeaveRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    forget(world, uid);
    Ok(())
}

fn forget(world: &mut World, uid: u32) {
    world.state_mut::<Found>().0.remove(&uid);
}

/// 0x7463. The buyer is answered first, then the stall hears of it [F OpenVSRO, e404152d5].
fn buy(
    world: &mut World,
    session: SessionId,
    request: StallNetworkBuyRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let bought = pay(world, uid, &request);
    let answer = match bought {
        Ok(()) => StallNetworkBuyResponse::Bought,
        Err(code) => StallNetworkBuyResponse::Refused { code },
    };
    world.send(session, Packet::StallNetworkBuyResponse(answer));
    if bought.is_ok() {
        if request.price >= BLESSED_FROM {
            bless(world, uid);
            bless(world, request.stall);
        }
        tell_sold(world, uid, (request.stall, request.slot), true);
    }
    Ok(())
}

/// The character `uid` has the good for its price and the owner the price without the fee, or
/// nothing changes.
fn pay(world: &mut World, uid: u32, request: &StallNetworkBuyRequest) -> Result<(), u16> {
    if !in_town(world, uid) {
        return Err(ONLY_IN_A_TOWN);
    }
    if is_busy(world, uid) {
        return Err(BUSY);
    }
    let (owner, slot, serial) = (request.stall, request.slot, request.item_id);
    let ware = Find {
        owner,
        slot,
        serial,
    }
    .ware(world);
    let as_shown = |ware: &Ware| (ware.price, ware.item.count) == (request.price, request.pieces);
    let ware = ware.filter(as_shown).ok_or(NOT_THERE)?;
    let buyer = &world.player(uid).ok_or(NOT_THERE)?.character;
    if buyer.gold < ware.price {
        return Err(NOT_ENOUGH_GOLD);
    }
    if buyer.free_slots().next().is_none() {
        return Err(BAG_FULL);
    }
    pass(world, uid, (owner, slot), ware).map_err(|_| NOT_THERE)?;
    charge(world, owner, stall_network_fee(ware.price));
    Ok(())
}

/// Who sold for nothing pays from what it has.
fn charge(world: &mut World, owner: u32, fee: u64) {
    let player = world.player_mut(owner).expect("it sold something");
    let fee = fee.min(player.character.gold);
    player.character.gold -= fee;
    tell_gold(world, owner, 0);
    world.log_gold(FEE, (owner, None), fee);
}

/// The character `uid` may get a blessing, if its bag has room for it.
fn bless(world: &mut World, uid: u32) {
    if world.chance().u32(..1000) < BLESSED_PER_MILLE {
        if let Some(blessing) = world.refdata().item_named(BLESSING) {
            give(world, uid, Item::one(0, blessing)).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::testing::{character, row, shard};
    use crate::refdata::RefData;

    /// Ten in ten thousand, more or less. The blessing lies in the bag then.
    #[test]
    fn a_blessing_comes_now_and_then() {
        let id = [(1, "9"), (2, BLESSING), (57, "1")];
        let type_ids = [(9, "3"), (10, "3"), (11, "13"), (12, "1")];
        let mut refdata = RefData::default();
        refdata
            .add_items(&row(161, &[&id[..], &type_ids].concat()))
            .unwrap();
        let ada = character("Ada", 969.0, 1419.0);
        let (mut world, who) = shard(refdata, |_| {}, vec![ada]);
        let uid = who[0].1;
        for _ in 0..10_000 {
            bless(&mut world, uid);
        }
        let bag = &world.player(uid).unwrap().character.bag;
        assert!(bag.iter().all(|item| item.ref_id == 9));
        assert!((3..=20).contains(&bag.len()), "{} of 10000", bag.len());
    }
}
