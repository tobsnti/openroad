//! Who is turned to stone by a curse ([`buff::petrified`]): it does nothing, uses nothing and
//! changes nothing that it wears, and no monster strikes it, but it loses a part of its HP again
//! and again [F OpenVSRO, e404152d5].

use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationResponse};
use packets::agent::prelude::{ItemUseRequest, ItemUseResponse};
use packets::Packet;

use super::{ailment, blow, target};
use crate::features::buff::api as buff;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::store::BAG_START;
use crate::tick::Stage;
use crate::world::World;

/// Why a stone uses no item, and why it puts nothing on or off [F OpenVSRO, e404152d5].
const USES_NOTHING: u16 = 0x183E;
const WEARS_ON: u16 = 0x1834;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::Combat, step);
    r.bars_request::<ItemUseRequest>(|world, uid, _| {
        let refused = ItemUseResponse::Error { code: USES_NOTHING };
        buff::petrified(world, uid).then(|| vec![Packet::ItemUseResponse(refused)])
    });
    r.bars_request::<InventoryMoveRequest>(|world, uid, request| {
        let worn = request.source.min(request.target) < BAG_START;
        let refused = InventoryOperationResponse {
            result: 2,
            operation: None,
            error: Some(WEARS_ON),
        };
        let stone = worn && buff::petrified(world, uid);
        stone.then(|| vec![Packet::InventoryOperationResponse(refused)])
    });
}

/// The curse `skill` of `by` turns `uid` to stone, or the mount under it, and it breaks off what
/// it does.
pub(super) fn turn(world: &mut World, by: u32, skill: &AttackSkill, uid: u32) {
    let (uid, now) = (world.mover(uid), world.steps());
    buff::curse(world, by, skill, uid);
    ailment::hold(world, uid, now);
}

/// Each step: every stone whose curse takes HP in it loses them (0xB0BC), and may die of who
/// cursed it.
fn step(world: &mut World) {
    for (uid, by, skill, percent) in buff::stones(world) {
        // Another curse may just have taken the last.
        if ailment::lives(world, uid) {
            let most = f64::from(target::most_hp(world, uid));
            let taken = (most * (f64::from(percent) / 100.0)) as u32;
            blow::take_part(world, uid, skill, &[taken], by);
        }
    }
}
