//! A character takes back into its bag what nobody bought (0x7509). The deposit is
//! lost.

use packets::agent::consignment::{
    consignment_state, ConsignmentUnregisterRequest, ConsignmentUnregisterResponse, GoodItem,
};
use packets::Packet;

use super::goods::Goods;
use super::{account, at_merchant, NOT_THERE};
use crate::held::held_item;
use crate::store::Item;
use crate::world::{Reason, SessionId, World};

const NO_ROOM: u16 = 0x700E;
/// Also when the bag has no room for what is.
const NOTHING_EXPIRED: u16 = 0x701F;
const IS_SOLD: u16 = 0x7020;

/// The number of the deed in the item log.
const TAKEN_BACK: u8 = 0xA4;

pub(super) fn back(
    world: &mut World,
    session: SessionId,
    request: ConsignmentUnregisterRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let goods = at_merchant(world, uid).and_then(|()| match request {
        ConsignmentUnregisterRequest::One { id } => Ok(vec![one(world, uid, id)?]),
        ConsignmentUnregisterRequest::AllExpired => all_expired(world, uid),
    });
    let answer = match goods {
        Ok(goods) => ConsignmentUnregisterResponse::returned(&goods, world.refdata().items())
            .expect("a held item has the record of its class"),
        Err(code) => ConsignmentUnregisterResponse::Refused { code },
    };
    world.send(session, Packet::ConsignmentUnregisterResponse(answer));
    Ok(())
}

fn one(world: &mut World, uid: u32, id: u32) -> Result<GoodItem, u16> {
    let slot = *free_slots(world, uid).first().ok_or(NO_ROOM)?;
    let account = account(world, uid);
    let good = world.state::<Goods>().0.get(id);
    let good = good.filter(|good| good.account == account);
    if good.ok_or(NOT_THERE)?.state == consignment_state::SOLD {
        return Err(IS_SOLD);
    }
    hand_out(world, uid, (id, slot)).ok_or(NOT_THERE)
}

/// As many as the bag has room for, the oldest first.
fn all_expired(world: &mut World, uid: u32) -> Result<Vec<GoodItem>, u16> {
    let goods = world.state::<Goods>().of(account(world, uid));
    let expired = goods.filter(|(_, good)| good.state == consignment_state::EXPIRED);
    let expired = expired.map(|(id, _)| id).zip(free_slots(world, uid));
    let expired: Vec<(u32, u8)> = expired.collect();
    let goods = expired.into_iter();
    let goods: Vec<GoodItem> = goods
        .filter_map(|good| hand_out(world, uid, good))
        .collect();
    match goods.is_empty() {
        true => Err(NOTHING_EXPIRED),
        false => Ok(goods),
    }
}

fn free_slots(world: &World, uid: u32) -> Vec<u8> {
    let player = world.player(uid);
    player.map_or_else(Vec::new, |player| player.character.free_slots().collect())
}

/// The item of the good `id` comes into the free slot `slot` of the bag. `None`
/// when the itemdata has lost it since: then it stays where it is.
fn hand_out(world: &mut World, uid: u32, (id, slot): (u32, u8)) -> Option<GoodItem> {
    let good = world.state::<Goods>().0.get(id)?;
    let mut item = Item { slot, ..good.item? };
    let record = held_item(&item, world)?;
    world.state_mut::<Goods>().0.remove(id);
    world.log_item(TAKEN_BACK, (uid, None), &mut item);
    world.player_mut(uid)?.character.bag.push(item);
    world.items_changed(uid, item.ref_id, item.count.into());
    Some(GoodItem { id, item: record })
}
