//! What honor points are for: keepers of warehouses sell weapons, and a stone that repairs, for
//! gold and honor points.
//!
//! The original's client shows this store to the leader of an academy alone. Its server sells
//! to whoever has the points, and so does this one [F OpenVSRO, e404152d5:
//! CGShop::CheckPayment, CGObjPC::ApplyUpdatePrice].

use packets::agent::academy::{AcademyMemberChange, AcademyUpdate};
use sro_textdata::shops::ShopCurrency;

use super::roster::{academy, academy_mut, academy_of, tell};
use crate::registrar::Registrar;
use crate::world::World;

/// It has fewer honor points than the goods cost, or is in no academy.
const TOO_FEW_POINTS: u16 = 0x18D4;

pub(super) fn register(r: &mut Registrar) {
    r.purse(ShopCurrency::HonorPoints, may_pay, pay);
}

fn may_pay(world: &World, uid: u32, cost: u64) -> Result<(), u16> {
    let of = |(number, place): (u32, usize)| academy(world, number).members[place].honor_points;
    let points = academy_of(world, uid).map_or(0, of);
    if cost > points.into() {
        return Err(TOO_FEW_POINTS);
    }
    Ok(())
}

/// The whole academy sees what the member has left.
fn pay(world: &mut World, uid: u32, cost: u64) {
    let (number, place) = academy_of(world, uid).expect("it has the points");
    let member = &mut academy_mut(world, number).members[place];
    member.honor_points -= cost as u32;
    let (member_id, points) = (member.character, member.honor_points);
    let change = AcademyMemberChange::HonorPoints { points };
    tell(world, number, AcademyUpdate::Member { member_id, change });
}
