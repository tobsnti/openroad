//! Repairing at an NPC (0x703E) [F OpenVSRO, e404152d5]: one item, or all that
//! the character wears and carries. No capture holds a repair.

use packets::agent::inventory::{ItemRepairRequest, ItemRepairResponse};
use packets::Packet;

use super::character;
use super::talk::NOT_OFFERED;
use crate::durability::set_wear;
use crate::features::inventory::api::tell_gold;
use crate::placed::options;
use crate::registrar::{Phases, Registrar};
use crate::talk::near;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(repair, Phases::GAME);
}

/// The talk option of an NPC that repairs ([`options`]).
const REPAIR_OPTION: u8 = 0x04;

// The original's codes for what is not repaired.
const NOTHING_THERE: u16 = 3;
const NOT_ENOUGH_GOLD: u16 = 0x1C07;
const NOT_WORN_DOWN: u16 = 0x1C09;
/// CanRepair is 0.
const NOT_REPAIRED: u16 = 0x1C11;
/// It is broken, and CanRevive is 0.
const LOST: u16 = 0x1C12;

/// 0x703E. Of everything, each item is repaired until the gold is gone, and the
/// answer is a success even if none was.
fn repair(world: &mut World, session: SessionId, request: ItemRepairRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let done = match request {
        ItemRepairRequest::One {
            slot,
            npc_unique_id: npc,
        } => serves(world, uid, npc).and_then(|()| mend(world, uid, slot)),
        ItemRepairRequest::All { npc_unique_id: npc } => serves(world, uid, npc).map(|()| {
            for slot in 0..character(world, uid).inventory_size {
                if mend(world, uid, slot) == Err(NOT_ENOUGH_GOLD) {
                    break;
                }
            }
        }),
    };
    let answer = ItemRepairResponse {
        result: if done.is_ok() { 1 } else { 2 },
        error: done.err(),
    };
    world.send(session, Packet::ItemRepairResponse(answer));
    Ok(())
}

/// Whether the NPC `npc` repairs for the character `uid`, or the code of the
/// refusal. It need not be selected.
fn serves(world: &World, uid: u32, npc: u32) -> Result<(), u16> {
    let ref_id = near(world, uid, npc)?.ref_id;
    if !options(world.refdata(), ref_id).contains(&REPAIR_OPTION) {
        return Err(NOT_OFFERED);
    }
    match character(world, uid).gold {
        0 => Err(NOT_ENOUGH_GOLD),
        _ => Ok(()),
    }
}

/// Repairs what lies in `slot`, as far as the gold goes.
fn mend(world: &mut World, uid: u32, slot: u8) -> Result<(), u16> {
    let c = character(world, uid);
    let mut items = c.equipment.iter().chain(&c.bag);
    let item = items.find(|item| item.slot == slot).ok_or(NOTHING_THERE)?;
    let refdata = world.refdata();
    let row = refdata.item(item.ref_id).filter(|row| row.can_repair());
    let row = row.ok_or(NOT_REPAIRED)?;
    let worn = Worn {
        most: refdata.max_durability(item.ref_id),
        wear: item.wear,
        full: row.cost_repair().unwrap_or(0),
        revive: row.revive_cost(),
    };
    let (points, price) = worn.repaired_for(c.gold)?;
    let wear = worn.wear - points;
    let player = world.player_mut(uid).expect("found above");
    player.character.gold -= price;
    set_wear(world, uid, slot, wear);
    tell_gold(world, uid, 0);
    Ok(())
}

/// An item that is to be repaired.
struct Worn {
    /// Its durability when nothing wore it down, and how much of it is gone.
    most: u32,
    wear: u32,
    /// What all of it costs (CostRepair), and what comes on top once it is
    /// broken (CostRevive), if it can be repaired then.
    full: u64,
    revive: Option<u64>,
}

impl Worn {
    /// The points that `gold` repairs and what they cost, reckoned with the
    /// original's 32-bit floats. A point costs at least 1 gold. A broken item
    /// counts as if a point were left, and gets that one for nothing.
    fn repaired_for(&self, gold: u64) -> Result<(u32, u64), u16> {
        if self.wear == 0 {
            return Err(NOT_WORN_DOWN);
        }
        let broken = self.wear >= self.most;
        let (missing, revive) = if broken {
            (self.most.saturating_sub(1), self.revive.ok_or(LOST)?)
        } else {
            (self.wear, 0)
        };
        let per_point = (self.full as f64 / f64::from(self.most)) as f32;
        let per_point = per_point.max(1.0);
        let points = missing.min((gold as f32 / per_point) as u32).min(100_000);
        if gold < revive.max(1) || points == 0 && !broken {
            return Err(NOT_ENOUGH_GOLD);
        }
        let price = ((per_point * points as f32) as u64).min(100_000_000);
        let price = (price + revive).clamp(1, gold);
        Ok((points + u32::from(broken), price))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blade of 42 durability and 198 gold costs 4.714 a point.
    #[test]
    fn gold_buys_points_and_a_broken_item_costs_more() {
        let blade = |wear, revive, gold| {
            let blade = Worn {
                most: 42,
                wear,
                full: 198,
                revive,
            };
            blade.repaired_for(gold)
        };
        assert_eq!(blade(10, None, 1000), Ok((10, 47)));
        assert_eq!(blade(10, None, 20), Ok((4, 18)), "a part of it");
        assert_eq!(blade(10, None, 4), Err(NOT_ENOUGH_GOLD));
        assert_eq!(blade(0, None, 1000), Err(NOT_WORN_DOWN));
        assert_eq!(blade(42, Some(297), 1000), Ok((42, 193 + 297)));
        assert_eq!(blade(42, Some(297), 300), Ok((42, 300)), "all he has");
        assert_eq!(blade(42, Some(297), 296), Err(NOT_ENOUGH_GOLD));
        assert_eq!(blade(42, None, 1000), Err(LOST));
        let cheap = Worn {
            most: 42,
            wear: 5,
            full: 10,
            revive: None,
        };
        assert_eq!(cheap.repaired_for(1000), Ok((5, 5)), "1 gold at least");
    }
}
