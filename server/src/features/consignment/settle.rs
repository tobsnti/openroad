//! A character fetches the gold for sold goods of its account (0x750B).

use packets::agent::consignment::{
    consignment_state, ConsignmentSettleRequest, ConsignmentSettleResponse,
};
use packets::Packet;

use super::goods::Goods;
use super::{account, at_merchant};
use crate::features::inventory::api::tell_gold;
use crate::world::{Reason, SessionId, World};

/// Also when no good is named.
const NOT_SOLD: u16 = 2;
/// Its gold was fetched already, or it never was a good of the account.
const NOT_HERE: u16 = 0x701E;

/// The number of the deed in the item log.
const FETCHED: u8 = 0x2D;

pub(super) fn settle(
    world: &mut World,
    session: SessionId,
    request: ConsignmentSettleRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let paid = at_merchant(world, uid).and_then(|()| pay_out(world, uid, &request.ids));
    let answer = match paid {
        Ok(()) => ConsignmentSettleResponse::Settled { ids: request.ids },
        Err(code) => ConsignmentSettleResponse::Refused { code },
    };
    world.send(session, Packet::ConsignmentSettleResponse(answer));
    Ok(())
}

/// The character `uid` gets what all the goods brought, or nothing: the prices and
/// the deposits, less the fees.
fn pay_out(world: &mut World, uid: u32, ids: &[u32]) -> Result<(), u16> {
    if ids.is_empty() {
        return Err(NOT_SOLD);
    }
    let account = account(world, uid);
    let goods = &mut world.state_mut::<Goods>().0;
    let mut gold = 0;
    for (at, id) in ids.iter().enumerate() {
        let good = goods.get(*id).filter(|good| good.account == account);
        let good = good.filter(|_| !ids[..at].contains(id)).ok_or(NOT_HERE)?;
        if good.state != consignment_state::SOLD {
            return Err(NOT_SOLD);
        }
        gold += good.price + good.deposit - good.selling_fee;
    }
    for id in ids {
        goods.remove(*id);
    }
    let player = world.player_mut(uid).expect("it deals with the merchant");
    player.character.gold += gold;
    world.log_gold(FETCHED, (uid, None), gold);
    tell_gold(world, uid, 0);
    Ok(())
}
