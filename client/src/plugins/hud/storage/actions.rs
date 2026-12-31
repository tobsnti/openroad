//! What a drop between the bag and a storage does, as a plan.
//!
//! Idea: the bag and a storage hand items to each other with one gesture, and what it means
//! depends only on where the item came from and what it landed on: a deposit, a move inside the
//! storage, or a withdrawal. [`plan_drop`] reads those two places and what both sides hold, and
//! names the request to send. It knows no window and sends nothing: the window turns a drop into
//! these arguments, so the gesture is tested with cases, not with an app. The guild's storage is
//! the same plan with the ops of its side ([`Side::Guild`]).
//!
//! Nothing here changes a mirror. The storage and the bag change when the server answers on 0xB034.

use packets::agent::character_data::InventoryItem;
use packets::agent::prelude::{
    GuildStorageMoveRequest, GuildStoragePutRequest, GuildStorageTakeRequest,
    InventoryOperationRequest, StorageMoveRequest, StoragePutRequest, StorageTakeRequest,
};

use crate::plugins::net::inventory::{stack_count, Inventory, BAG_FIRST_SLOT};

/// Whose storage it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Account,
    Guild,
}

impl Side {
    /// What the keeping fee is divided by: the guild's storage takes half of it.
    fn share(self) -> u64 {
        match self {
            Side::Account => 1,
            Side::Guild => 2,
        }
    }
}

/// A slot as the server numbers it: those of a storage from 0, and those of the inventory, whose
/// equipment lies in 0..13 and whose bag starts at 13.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Store(u8),
    Bag(u8),
}

/// What a drop landed on. A body is a control of that window which is no slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Slot(Slot),
    StoreBody,
    BagBody,
}

/// What the plan reads of the world.
pub struct Seen<'a> {
    /// The storage's list has arrived; until then its grid is dimmed.
    pub synced: bool,
    pub npc_id: u32,
    pub store: &'a Inventory,
    pub bag: &'a Inventory,
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    Nothing,
    Send(InventoryOperationRequest),
    /// The player is told the fee first and `request` goes out when they agree: `item` and
    /// `share` are what `prompt_at_storage` shows and divides the fee by.
    Deposit {
        request: InventoryOperationRequest,
        item: InventoryItem,
        share: u64,
    },
}

/// What to do with the item in `from` when it is dropped on `over`.
///
/// A deposit takes the empty slot under the pointer, else the first free one of the whole
/// storage. A move names the whole stack: nothing is split inside a storage. A withdrawal takes the
/// bag slot under the pointer, even a full one, where the server picks the first free slot
/// `[F OpenVSRO, e404152d5]`, else the first free one of the bag. A drop on anything else is not
/// the storage's.
pub fn plan_drop(side: Side, from: Slot, over: Over, seen: &Seen) -> Plan {
    if !seen.synced {
        return Plan::Nothing;
    }
    match (from, over) {
        (Slot::Bag(source), Over::Slot(Slot::Store(slot))) => {
            deposit(side, source, Some(slot), seen)
        }
        (Slot::Bag(source), Over::StoreBody) => deposit(side, source, None, seen),
        (Slot::Store(source), Over::Slot(Slot::Store(target))) => {
            relocate(side, source, target, seen)
        }
        (Slot::Store(source), Over::Slot(Slot::Bag(slot))) => {
            withdraw(side, source, Some(slot), seen)
        }
        (Slot::Store(source), Over::BagBody) => withdraw(side, source, None, seen),
        _ => Plan::Nothing,
    }
}

fn deposit(side: Side, source: u8, at: Option<u8>, seen: &Seen) -> Plan {
    let Some(item) = seen.bag.get(source) else {
        return Plan::Nothing;
    };
    let empty = |slot: &u8| seen.store.get(*slot).is_none();
    let Some(target) = at.filter(empty).or_else(|| first_free(seen.store)) else {
        return Plan::Nothing;
    };
    let put = StoragePutRequest {
        source,
        target,
        npc_unique_id: seen.npc_id,
    };
    let request = match side {
        Side::Account => InventoryOperationRequest::InventoryToStorage(put),
        Side::Guild => {
            InventoryOperationRequest::InventoryToGuildStorage(GuildStoragePutRequest(put))
        }
    };
    Plan::Deposit {
        request,
        item: item.clone(),
        share: side.share(),
    }
}

fn relocate(side: Side, source: u8, target: u8, seen: &Seen) -> Plan {
    // the carried slot may have been emptied by an answer since it was picked up
    let Some(item) = seen.store.get(source) else {
        return Plan::Nothing;
    };
    if source == target {
        return Plan::Nothing;
    }
    let moved = StorageMoveRequest {
        source,
        target,
        amount: stack_count(item).unwrap_or(1),
        npc_unique_id: seen.npc_id,
    };
    Plan::Send(match side {
        Side::Account => InventoryOperationRequest::StorageToStorage(moved),
        Side::Guild => {
            InventoryOperationRequest::GuildStorageToGuildStorage(GuildStorageMoveRequest(moved))
        }
    })
}

fn withdraw(side: Side, source: u8, at: Option<u8>, seen: &Seen) -> Plan {
    if seen.store.get(source).is_none() {
        return Plan::Nothing;
    }
    let target = at
        .filter(|&slot| slot >= BAG_FIRST_SLOT)
        .or_else(|| seen.bag.first_free_bag_slot());
    let Some(target) = target else {
        return Plan::Nothing;
    };
    let take = StorageTakeRequest {
        source,
        target,
        npc_unique_id: seen.npc_id,
    };
    Plan::Send(match side {
        Side::Account => InventoryOperationRequest::StorageToInventory(take),
        Side::Guild => {
            InventoryOperationRequest::GuildStorageToInventory(GuildStorageTakeRequest(take))
        }
    })
}

/// The first empty slot of a storage, over all its pages.
fn first_free(store: &Inventory) -> Option<u8> {
    (0..store.size()).find(|&slot| store.get(slot).is_none())
}

#[cfg(test)]
mod tests {
    use packets::agent::character_data::{ItemTypeData, RentInfo};

    use super::*;
    use crate::plugins::hud::store::ui::testing::stack;

    const NPC: u32 = 77;

    /// `size` slots with these items in them.
    fn mirror(size: usize, items: &[(u8, InventoryItem)]) -> Inventory {
        let mut slots = vec![None; size];
        for (slot, item) in items {
            slots[usize::from(*slot)] = Some(item.clone());
        }
        Inventory {
            slots,
            ..Inventory::default()
        }
    }

    /// `n` slots from `first` on, with one piece of an item in each.
    fn filled(first: u8, n: u8) -> Vec<(u8, InventoryItem)> {
        (first..first + n).map(|slot| (slot, stack(9, 1))).collect()
    }

    fn seen<'a>(store: &'a Inventory, bag: &'a Inventory) -> Seen<'a> {
        Seen {
            synced: true,
            npc_id: NPC,
            store,
            bag,
        }
    }

    /// The guild's storage has its own op and takes half of the fee.
    #[test]
    fn a_deposit_goes_into_the_empty_slot_it_was_dropped_on() {
        let (store, bag) = (mirror(150, &[]), mirror(45, &[(15, stack(7, 5))]));
        let go = |side| {
            let over = Over::Slot(Slot::Store(34));
            plan_drop(side, Slot::Bag(15), over, &seen(&store, &bag))
        };
        let put = StoragePutRequest {
            source: 15,
            target: 34,
            npc_unique_id: NPC,
        };
        let deposit = |request, share| Plan::Deposit {
            request,
            item: stack(7, 5),
            share,
        };
        let account = InventoryOperationRequest::InventoryToStorage(put.clone());
        assert_eq!(go(Side::Account), deposit(account, 1));
        let guild = InventoryOperationRequest::InventoryToGuildStorage(GuildStoragePutRequest(put));
        assert_eq!(go(Side::Guild), deposit(guild, 2));
    }

    /// On a slot that is taken, or beside the slots, a deposit takes the first free slot of the
    /// whole storage, which may lie on another page.
    #[test]
    fn a_deposit_beside_a_free_slot_goes_into_the_first_free_one_of_the_storage() {
        let (store, bag) = (
            mirror(150, &filled(0, 31)),
            mirror(45, &[(13, stack(7, 5))]),
        );
        let target = |over| {
            let plan = plan_drop(Side::Account, Slot::Bag(13), over, &seen(&store, &bag));
            let Plan::Deposit {
                request: InventoryOperationRequest::InventoryToStorage(put),
                ..
            } = plan
            else {
                return None;
            };
            Some(put.target)
        };
        assert_eq!(target(Over::Slot(Slot::Store(3))), Some(31));
        assert_eq!(target(Over::StoreBody), Some(31));
    }

    /// The request is the same whether the slot it lands on is free or holds a stack: the server
    /// merges or swaps.
    #[test]
    fn a_move_inside_the_storage_names_the_whole_stack() {
        let lone = InventoryItem {
            slot: 5,
            rent: RentInfo::default(),
            ref_id: 8,
            data: ItemTypeData::Unknown,
        };
        let store = mirror(150, &[(3, stack(7, 12)), (5, lone), (9, stack(7, 20))]);
        let bag = mirror(45, &[]);
        let go = |side, from, to| {
            let over = Over::Slot(Slot::Store(to));
            plan_drop(side, Slot::Store(from), over, &seen(&store, &bag))
        };
        let moved = |source, target, amount| StorageMoveRequest {
            source,
            target,
            amount,
            npc_unique_id: NPC,
        };
        let sent = |source, target, amount| {
            let request = moved(source, target, amount);
            Plan::Send(InventoryOperationRequest::StorageToStorage(request))
        };
        assert_eq!(go(Side::Account, 3, 4), sent(3, 4, 12));
        assert_eq!(go(Side::Account, 3, 9), sent(3, 9, 12));
        assert_eq!(go(Side::Account, 5, 4), sent(5, 4, 1));
        let guild = GuildStorageMoveRequest(moved(3, 4, 12));
        let guild = InventoryOperationRequest::GuildStorageToGuildStorage(guild);
        assert_eq!(go(Side::Guild, 3, 4), Plan::Send(guild));
    }

    #[test]
    fn a_withdrawal_goes_to_the_bag_slot_it_was_dropped_on_else_to_the_first_free_one() {
        let store = mirror(150, &[(5, stack(7, 12))]);
        let bag = mirror(45, &[(13, stack(1, 1)), (14, stack(1, 1))]);
        let take = |side, over| plan_drop(side, Slot::Store(5), over, &seen(&store, &bag));
        let taken = |target| StorageTakeRequest {
            source: 5,
            target,
            npc_unique_id: NPC,
        };
        let sent =
            |target| Plan::Send(InventoryOperationRequest::StorageToInventory(taken(target)));
        assert_eq!(take(Side::Account, Over::Slot(Slot::Bag(20))), sent(20));
        assert_eq!(take(Side::Account, Over::Slot(Slot::Bag(13))), sent(13));
        // the equipment takes nothing, and the window beside the slots has none
        assert_eq!(take(Side::Account, Over::Slot(Slot::Bag(2))), sent(15));
        assert_eq!(take(Side::Account, Over::BagBody), sent(15));
        let guild = GuildStorageTakeRequest(taken(15));
        let guild = InventoryOperationRequest::GuildStorageToInventory(guild);
        assert_eq!(take(Side::Guild, Over::BagBody), Plan::Send(guild));
    }

    /// No free slot, a list that has not arrived, nothing in the slot that was carried, a move onto
    /// its own slot, and what is not the storage's to do.
    #[test]
    fn nothing_goes_out_where_nothing_can_go() {
        let (store, bag) = (
            mirror(150, &[(5, stack(7, 12))]),
            mirror(45, &[(13, stack(7, 5))]),
        );
        let (full_store, full_bag) = (mirror(150, &filled(0, 150)), mirror(45, &filled(13, 32)));
        let open = seen(&store, &bag);
        let (no_room, no_room_in_bag) = (seen(&full_store, &bag), seen(&store, &full_bag));
        let waiting = Seen {
            synced: false,
            ..seen(&store, &bag)
        };
        let cases = [
            (Slot::Bag(13), Over::StoreBody, &no_room),
            (Slot::Store(5), Over::BagBody, &no_room_in_bag),
            (Slot::Bag(13), Over::StoreBody, &waiting),
            (Slot::Bag(14), Over::StoreBody, &open),
            (Slot::Store(6), Over::BagBody, &open),
            (Slot::Store(6), Over::Slot(Slot::Store(7)), &open),
            (Slot::Store(5), Over::Slot(Slot::Store(5)), &open),
            // the bag's own business, and controls of the storage that are no slots
            (Slot::Bag(13), Over::Slot(Slot::Bag(14)), &open),
            (Slot::Bag(13), Over::BagBody, &open),
            (Slot::Store(5), Over::StoreBody, &open),
        ];
        for (from, over, seen) in cases {
            let plan = plan_drop(Side::Account, from, over, seen);
            assert_eq!(plan, Plan::Nothing, "{from:?} on {over:?}");
        }
    }
}
