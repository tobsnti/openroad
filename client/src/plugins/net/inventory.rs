//! The player's inventory as a slot-indexed component.
//!
//! Idea: the inventory window (and later trade/storage UIs) should not dig
//! through the raw `CharacterInfo` record — when CHARACTER_DATA (0x3013)
//! resolves, the game scene distills its item list into this component:
//! one `Option<InventoryItem>` per wire slot (0..12 equipment, 13+ bag), so
//! empty slots are first-class and lookups are O(1). Server-confirmed moves
//! (0xB034) and gold updates (0x304E) mutate it in place; change detection on
//! the component drives the UI refresh.

use bevy::prelude::*;

use packets::agent::character_data::{
    InventoryItem, ItemTypeData, ParsedCharacterInfo, COS_STATE_SUMMONED,
};

/// Wire slots 0..12 are the equipment slots; the bag starts at 13.
pub const EQUIP_SLOT_COUNT: u8 = 13;
/// Wire slot holding the equipped weapon. Capture-verified against real
/// `packet_dump/0x3052.log` bodies (see the durability test below, where slot
/// 6 is the weapon wearing down over the capture).
pub const WEAPON_SLOT: u8 = 6;
/// Wire slot holding the equipped ammunition (and the shield — vanilla shares
/// the secondary hole between them, which is why `equip_slots` sends both here).
pub const AMMO_SLOT: u8 = 7;
pub const BAG_FIRST_SLOT: u8 = EQUIP_SLOT_COUNT;
/// The inventory window shows the bag as 4x8 pages.
pub const SLOTS_PER_PAGE: u8 = 32;

/// The vanilla base inventory size, used when 0x3013's size byte is missing.
const DEFAULT_SIZE: u8 = 45;

/// The highest slot a 0x3052 durability push may name. The original's handler
/// bails out on `0x6f < slot` (`sro_client.exe@008adf50:62`) before touching
/// either of its item arrays, so a push above it is silently dropped.
pub const MAX_DURABILITY_SLOT: u8 = 0x6F;

/// The avatar inventory's slot count (go-sro hardcodes 5 on the wire).
pub const AVATAR_SLOT_COUNT: u8 = 5;

/// A devil's spirit has its time instead of a durability. This bit says that it was awakened, and
/// the others for how many seconds it is awake yet [F OpenVSRO, e404152d5].
const WAS_AWAKENED: u32 = 1 << 31;

/// For how many seconds a devil's spirit is awake yet. `None` for one that was never awakened.
pub fn awake_for(spirit: &InventoryItem) -> Option<u32> {
    match &spirit.data {
        ItemTypeData::Equipment(data) => data.durability.checked_sub(WAS_AWAKENED),
        _ => None,
    }
}

#[derive(Component, Clone, Debug, Default)]
pub struct Inventory {
    /// One entry per wire slot; `None` is an empty slot.
    pub slots: Vec<Option<InventoryItem>>,
    /// The separate avatar inventory (0x3013's second item section),
    /// slot-indexed like `slots`. Which costume it is, its slot does not say
    /// ([`crate::plugins::hud::inventory::avatar`]).
    pub avatar_slots: Vec<Option<InventoryItem>>,
    pub gold: u64,
}

impl Inventory {
    /// Distill the parsed CHARACTER_DATA record: allocate `inventory_size`
    /// slots (growing past it if the server sent an out-of-range slot) and
    /// place each item at its slot.
    pub fn from_character(parsed: &ParsedCharacterInfo) -> Self {
        let size = parsed
            .inventory_size
            .unwrap_or(DEFAULT_SIZE)
            .max(EQUIP_SLOT_COUNT);
        let mut slots = vec![None; size as usize];
        for item in parsed.inventory.iter().flatten() {
            let index = item.slot as usize;
            if index >= slots.len() {
                slots.resize(index + 1, None);
            }
            slots[index] = Some(item.clone());
        }
        // One line per bag item at join. Item-use (#215/#454) is addressed by
        // *wire slot* + packed type_id, and every live experiment so far had to
        // guess both; this makes the two numbers the request needs readable
        // straight from the log instead of re-deriving them from a hex dump.
        for item in parsed.inventory.iter().flatten() {
            debug!(
                "inventory: slot {} = ref {} ({:?})",
                item.slot, item.ref_id, item.data
            );
        }
        let mut avatar_slots = vec![None; AVATAR_SLOT_COUNT as usize];
        for item in parsed.avatar_items.iter().flatten() {
            let index = item.slot as usize;
            if index >= avatar_slots.len() {
                avatar_slots.resize(index + 1, None);
            }
            avatar_slots[index] = Some(item.clone());
        }
        Self {
            slots,
            avatar_slots,
            gold: parsed.stats.map(|stats| stats.gold).unwrap_or_default(),
        }
    }

    pub fn get_avatar(&self, slot: u8) -> Option<&InventoryItem> {
        self.avatar_slots.get(slot as usize)?.as_ref()
    }

    pub fn size(&self) -> u8 {
        self.slots.len().min(u8::MAX as usize) as u8
    }

    pub fn get(&self, slot: u8) -> Option<&InventoryItem> {
        self.slots.get(slot as usize)?.as_ref()
    }

    /// The first empty slot of the bag. What a stall sells lands there, on both
    /// sides of the wire [F OpenVSRO, e404152d5].
    pub fn first_free_bag_slot(&self) -> Option<u8> {
        (BAG_FIRST_SLOT..self.size()).find(|slot| self.get(*slot).is_none())
    }

    /// Where the first of these items lies, in the bag before what is worn. A quickslot
    /// holds an item by its model, and this one is meant.
    pub fn slot_of(&self, ref_id: u32) -> Option<u8> {
        let holds = |slot: &u8| self.get(*slot).is_some_and(|item| item.ref_id == ref_id);
        (BAG_FIRST_SLOT..self.size())
            .chain(0..BAG_FIRST_SLOT)
            .find(holds)
    }

    /// Number of bag pages the inventory window can flip through.
    pub fn page_count(&self) -> u8 {
        let bag_slots = (self.size().saturating_sub(BAG_FIRST_SLOT)) as u16;
        (bag_slots.div_ceil(SLOTS_PER_PAGE as u16) as u8).max(1)
    }

    /// Apply a server-confirmed pickup (0xB034 op 6): place the fully-parsed
    /// item at its slot. The server sends the authoritative post-pickup slot
    /// state (verified: repeated expendable pickups carry the growing slot
    /// total, not a delta), so this replaces rather than merges.
    pub fn gain_item(&mut self, item: InventoryItem) {
        // The slot comes straight off the wire, and one caller supplies it from
        // a pet-bag op (`hud/cos/state.rs`) whose slot field is the least
        // capture-verified of the family. A gain into the equipment band is
        // therefore far more likely to be a decode error than a real event —
        // apply it (the server is authoritative) but never silently.
        if item.slot < BAG_FIRST_SLOT {
            warn!(
                "inventory: gain of ref {} names EQUIPMENT slot {} — capture the 0xB034 \
                 for decode; the bag starts at {BAG_FIRST_SLOT}",
                item.ref_id, item.slot
            );
        }
        self.place(item);
    }

    /// Puts the item into the slot it names, in place of what lies there. The
    /// slots of a chest start at 0, and none of them is worn.
    pub fn place(&mut self, item: InventoryItem) {
        let index = item.slot as usize;
        if index >= self.slots.len() {
            self.slots.resize(index + 1, None);
        }
        self.slots[index] = Some(item);
    }

    /// Apply a server-confirmed move: relocate, **merge**, or swap.
    ///
    /// This used to mirror go-sro exactly — always relocate or swap whole
    /// slots, ignoring the echoed `amount`, because go-sro's `MoveItems` has no
    /// stack merging. **That premise no longer holds**: the server in use is
    /// not go-sro (it accepts the op-7 drop go-sro ships no handler for, and it
    /// performs two-handed auto-unequips with chained ack records), and
    /// dropping a stack onto an identical one visibly did nothing because the
    /// two simply traded places.
    ///
    /// So a move onto a slot holding the **same `ref_id`** now merges, capped
    /// at the item's `max_stack`, with any overflow left behind in the source.
    /// And a move of only a part of a stack into an empty slot leaves the rest
    /// where it is.
    ///
    /// `[S]`, and deliberately loud about it: a merge and a swap produce a
    /// byte-identical ack, and no `0x3040` quantity push ever follows a move on
    /// this server, so the wire cannot confirm the outcome either way. The
    /// merge is logged with its resulting counts so a disagreement shows up in
    /// the log rather than as a silently wrong bag. Any later authoritative
    /// packet — a 0x3040 quantity update, a fresh 0x3013 snapshot — overwrites
    /// this, which is the intended correction path.
    pub fn apply_move(
        &mut self,
        source: u8,
        target: u8,
        amount: u16,
        item_data: &crate::plugins::textdata::ClientItemData,
    ) {
        if source.min(target) >= BAG_FIRST_SLOT {
            self.shift(source, target, amount, item_data);
            return;
        }
        // An UNEQUIP never swaps. The server accepts an equip→bag move only
        // into an EMPTY bag slot (go-sro `MoveItems`, the same rule the UI's
        // `bag_panel_drop` picks its target by), so a `Move` ack whose source
        // is an equipment slot can only ever mean "relocate". Swapping there
        // pushed the bag slot's occupant back into the equipment band, which
        // is how a potion ended up drawn in the weapon hole after unequipping
        // a sword: `refresh_inventory` reads nothing but this model.
        self.relocate(source, target, source >= BAG_FIRST_SLOT);
    }

    /// Applies a server-confirmed move between two slots that are alike, as all
    /// those of a chest are: splits a stack, merges two of one item, else relocates
    /// or swaps.
    pub fn shift(
        &mut self,
        source: u8,
        target: u8,
        amount: u16,
        item_data: &crate::plugins::textdata::ClientItemData,
    ) {
        let done = self.try_split(source, target, amount)
            || self.try_merge(source, target, amount, item_data);
        if !done {
            self.relocate(source, target, true);
        }
    }

    /// Moves `amount` pieces off a stack into an empty slot. `true` when the move is
    /// one: more pieces lie in `source` than go.
    fn try_split(&mut self, source: u8, target: u8, amount: u16) -> bool {
        if amount == 0 || self.get(target).is_some() {
            return false;
        }
        let stack = self.slots.get_mut(usize::from(source));
        let Some(stack) = stack.and_then(Option::as_mut) else {
            return false;
        };
        let pieces = stack_count(stack).unwrap_or(0);
        if pieces <= amount {
            return false;
        }
        let mut part = stack.clone();
        part.slot = target;
        set_stack(Some(&mut part), amount);
        set_stack(Some(stack), pieces - amount);
        self.place(part);
        true
    }

    /// Moves what lies in `source` to `target`, and what lies there back if it
    /// `swaps`.
    fn relocate(&mut self, source: u8, target: u8, swaps: bool) {
        let (source, target) = (source as usize, target as usize);
        if source == target || source >= self.slots.len() {
            return;
        }
        if target >= self.slots.len() {
            self.slots.resize(target + 1, None);
        }
        let Some(mut moved) = self.slots[source].take() else {
            return;
        };
        moved.slot = target as u8;
        if let Some(mut swapped) = self.slots[target].take() {
            if swaps {
                swapped.slot = source as u8;
                self.slots[source] = Some(swapped);
            } else {
                // Our model already disagrees with the server's: it acked a
                // move into a slot we believe is occupied. Keep the occupant
                // where the server put it rather than inventing an equip.
                warn!(
                    "inventory: unequip {source} -> {target} landed on an occupied slot \
                     (ref {}) — local state had drifted; not swapping into the equipment band",
                    swapped.ref_id
                );
            }
        }
        self.slots[target] = Some(moved);
    }

    /// Applies the answer to 0x7034 op 36 (`to_avatar`) or op 35: a costume goes from the
    /// bag into an avatar slot or back. The server never lays it in a slot that is taken
    /// [F OpenVSRO, e404152d5].
    pub fn apply_avatar_move(&mut self, source: u8, target: u8, to_avatar: bool) {
        let (from, to) = if to_avatar {
            (&mut self.slots, &mut self.avatar_slots)
        } else {
            (&mut self.avatar_slots, &mut self.slots)
        };
        let Some(mut moved) = from.get_mut(usize::from(source)).and_then(Option::take) else {
            warn!("inventory: the avatar's answer names the empty slot {source}");
            return;
        };
        moved.slot = target;
        let target = usize::from(target);
        if target >= to.len() {
            to.resize(target + 1, None);
        }
        to[target] = Some(moved);
    }

    /// Combine two stacks of the same item, if that is what this move is.
    ///
    /// Returns `true` when it handled the move, so [`shift`] falls through
    /// to its relocate/swap for everything else. A move is a merge only when
    /// both slots hold the same `ref_id` **and** the item is stackable
    /// (`max_stack > 1`) — a swap between two identical swords is not a merge.
    ///
    /// [`shift`]: Self::shift
    fn try_merge(
        &mut self,
        source: u8,
        target: u8,
        amount: u16,
        item_data: &crate::plugins::textdata::ClientItemData,
    ) -> bool {
        if source == target {
            return false;
        }
        let (Some(from), Some(into)) = (self.get(source), self.get(target)) else {
            return false;
        };
        let Some((now, left)) = merged(from, into, amount, item_data) else {
            return false;
        };
        set_stack(self.slots[target as usize].as_mut(), now);
        if left == 0 {
            self.slots[source as usize] = None;
        } else {
            set_stack(self.slots[source as usize].as_mut(), left);
        }
        true
    }

    /// Remove and return the whole slot — the counterpart of
    /// [`Self::gain_item`] for a server-confirmed move *out* of the bag whose
    /// ack carries only slot numbers (the pick-pet ops 26/27,
    /// `docs/re/systems/pet-pick-cos.md` §3): the receiving container has to
    /// be handed the record, because the packet does not repeat it.
    pub fn take_slot(&mut self, slot: u8) -> Option<InventoryItem> {
        self.slots.get_mut(slot as usize)?.take()
    }

    /// Apply a server-confirmed removal (store sell): shrink the slot's stack
    /// by `amount`, clearing the slot when it empties (non-stackables always
    /// clear).
    pub fn remove_amount(&mut self, slot: u8, amount: u16) {
        let Some(entry) = self.slots.get_mut(slot as usize) else {
            return;
        };
        let Some(item) = entry else {
            return;
        };
        if let Some(stack) = item.data.stack_count_mut() {
            if *stack > amount {
                *stack -= amount;
                return;
            }
        }
        *entry = None;
    }

    /// Apply 0x3052: the server's authoritative durability for one slot. Only
    /// equipment carries durability; a push naming any other slot is ignored
    /// rather than guessed at.
    ///
    /// The wire slot is a single flat space, which our `slots` already is: the
    /// original's handler (`sro_client.exe@008adf50:29,62-63`) splits it into
    /// its own two arrays — `slot < 0x0D` indexes the equipment array, `0x0D..
    /// 0x6F` the inventory array as `slot - 0x0D` — and **ignores anything
    /// above `0x6F`** (`:62`, the `0x6f < slot` bail). The bias is that split,
    /// not a wire field, so only the upper bound is a real rule to keep.
    ///
    /// Returns the durability it had before.
    pub fn set_durability(&mut self, slot: u8, durability: u32) -> Option<u32> {
        if slot > MAX_DURABILITY_SLOT {
            return None;
        }
        let item = self.slots.get_mut(slot as usize)?.as_mut()?;
        let packets::agent::character_data::ItemTypeData::Equipment(equipment) = &mut item.data
        else {
            return None;
        };
        Some(std::mem::replace(&mut equipment.durability, durability))
    }

    /// Apply 0x3040 update type 8: the slot's new stack total (absolute, not a
    /// delta). Quantity 0 means the stack was consumed and the slot is now
    /// empty.
    pub fn set_stack_count(&mut self, slot: u8, quantity: u16) {
        let Some(entry) = self.slots.get_mut(slot as usize) else {
            return;
        };
        if quantity == 0 {
            *entry = None;
            return;
        }
        let Some(item) = entry else {
            return;
        };
        if let Some(stack) = item.data.stack_count_mut() {
            *stack = quantity;
        }
    }

    /// Apply 0x3040 update type 0x40: the COS container's new summon state
    /// (`SRCoS.State`: 1 never summoned, 2 summoned, 3 unsummoned, 4 dead).
    pub fn set_cos_state(&mut self, slot: u8, new_state: u8) {
        let Some(Some(item)) = self.slots.get_mut(slot as usize) else {
            return;
        };
        if let packets::agent::character_data::ItemTypeData::CosPet { state, .. } = &mut item.data {
            *state = new_state;
        }
    }

    /// Apply 0x3040 block 0x80: the seconds that the pet of this item is rented for yet.
    pub fn set_rent(&mut self, slot: u8, seconds: u32) {
        let item = self.slots.get_mut(slot as usize).and_then(Option::as_mut);
        if let Some(ItemTypeData::CosPet { rent_seconds, .. }) = item.map(|item| &mut item.data) {
            *rent_seconds = Some(seconds);
        }
    }

    /// `seconds` go by for every pet that is rented and every devil's spirit that is awake. Says
    /// whether a minute ended for one, or its time.
    pub fn run_times(&mut self, seconds: u32) -> bool {
        let shown = |left: u32| (left / 60, left > 0);
        let mut changed = false;
        let items = self.slots.iter_mut().chain(&mut self.avatar_slots);
        for item in items.flatten() {
            let (left, over) = match &mut item.data {
                ItemTypeData::CosPet {
                    rent_seconds: Some(left),
                    ..
                } => (left, 0),
                ItemTypeData::Equipment(data) if data.durability > WAS_AWAKENED => {
                    (&mut data.durability, WAS_AWAKENED)
                }
                _ => continue,
            };
            let before = *left - over;
            let after = before.saturating_sub(seconds);
            changed |= shown(after) != shown(before);
            *left = over + after;
        }
        changed
    }

    /// What lies in `slot` as 0x3078 counts them: below those of the bag that is one of the avatar.
    pub fn in_any(&self, slot: u8) -> Option<&InventoryItem> {
        let slots = if slot < BAG_FIRST_SLOT {
            &self.avatar_slots
        } else {
            &self.slots
        };
        slots.get(usize::from(slot))?.as_ref()
    }

    /// The devil's spirit in `slot` is awake for so many seconds from now on. The slot is counted
    /// as in [`Self::in_any`].
    pub fn set_awake(&mut self, slot: u8, seconds: u32) {
        let slots = if slot < BAG_FIRST_SLOT {
            &mut self.avatar_slots
        } else {
            &mut self.slots
        };
        let item = slots.get_mut(usize::from(slot)).and_then(Option::as_mut);
        if let Some(ItemTypeData::Equipment(data)) = item.map(|item| &mut item.data) {
            data.durability = WAS_AWAKENED | seconds;
        }
    }

    /// For how many seconds the pet that is out is rented yet.
    pub fn rent_left(&self) -> Option<u32> {
        let mut items = self.slots.iter().flatten();
        items.find_map(|item| match item.data {
            ItemTypeData::CosPet {
                state: COS_STATE_SUMMONED,
                rent_seconds,
                ..
            } => rent_seconds,
            _ => None,
        })
    }

    /// Apply 0x3092: the bag's new slot count. Grow only — SRO has no
    /// bag-shrink operation, and honouring one would silently drop the items
    /// the server still believes we hold.
    pub fn set_capacity(&mut self, capacity: u8) {
        let size = (capacity as usize).max(EQUIP_SLOT_COUNT as usize);
        if size > self.slots.len() {
            self.slots.resize(size, None);
        }
    }

    /// Wire slots (equipment + bag) holding **repairable** damaged equipment —
    /// durability below the item's rolled max, on an item that can be repaired
    /// at all. Drives the repair buttons and the price of repairing them all.
    pub fn damaged_slots(
        &self,
        item_data: &crate::plugins::textdata::ClientItemData,
        magic_options: &crate::plugins::textdata::ClientMagicOptions,
    ) -> Vec<u8> {
        self.slots
            .iter()
            .flatten()
            .filter(|item| {
                let packets::agent::character_data::ItemTypeData::Equipment(eq) = &item.data else {
                    return false;
                };
                if !is_repairable(eq, magic_options) {
                    return false;
                }
                item_data
                    .get(&(item.ref_id as i32))
                    .and_then(|row| max_durability(row, eq, magic_options))
                    .is_some_and(|max| eq.durability < max)
            })
            .map(|item| item.slot)
            .collect()
    }
}

/// How many pieces came in where `item` lies now and `held` lay before, as an answer of
/// the server names what a slot holds then. `None` for an item that does not stack.
pub fn came_in(item: &InventoryItem, held: Option<&InventoryItem>) -> Option<u16> {
    let held = held.filter(|held| held.ref_id == item.ref_id);
    let before = held.and_then(stack_count).unwrap_or(0);
    stack_count(item).map(|now| now.saturating_sub(before))
}

/// What `into` and `from` hold once up to `amount` of the stack `from` lie on `into`, or
/// `None` where nothing does: they are not the same item, not stacks, or `into` is full.
/// The server echoes the whole stack as `amount`, so what we believe is there counts.
pub fn merged(
    from: &InventoryItem,
    into: &InventoryItem,
    amount: u16,
    item_data: &crate::plugins::textdata::ClientItemData,
) -> Option<(u16, u16)> {
    let row = item_data.get(&(from.ref_id as i32))?;
    let most = row.max_stack().filter(|most| *most > 1)? as u16;
    let (from_count, into_count) = (stack_count(from)?, stack_count(into)?);
    let moved = amount.min(from_count).min(most.saturating_sub(into_count));
    let merges = from.ref_id == into.ref_id && moved > 0;
    merges.then_some((into_count + moved, from_count - moved))
}

/// The stack size of an item, or `None` for a class that has no stack.
///
/// Split out because "is this stackable" and "how many are there" are the same
/// question asked of two `ItemTypeData` variants, and the merge path has to ask
/// it of both slots before touching either.
pub fn stack_count(item: &InventoryItem) -> Option<u16> {
    item.data.stack_count()
}

/// Write a new stack size, ignoring an item that has no stack.
pub fn set_stack(item: Option<&mut InventoryItem>, count: u16) {
    if let Some(stack) = item.and_then(|item| item.data.stack_count_mut()) {
        *stack = count;
    }
}

/// Whether an equipment instance can be repaired at all.
///
/// "Cannot be repaired" is not an itemdata column — it is the blue option
/// `MATTR_NOT_REPARABLE`, carried per instance in `mag_params`
/// (`assets/textdata/magicoption.rs`). Before this, the repair flow read only
/// durability, so a not-repairable item was offered for repair, priced, and
/// paid for; the server was the only thing that knew better.
///
/// An option id the archive does not define cannot be classified, so it is
/// treated as harmless — refusing to repair an item because of an unknown blue
/// would be worse than the bug this fixes.
pub fn is_repairable(
    eq: &packets::agent::character_data::EquipmentData,
    magic_options: &crate::plugins::textdata::ClientMagicOptions,
) -> bool {
    !eq.mag_params
        .iter()
        .filter_map(|param| magic_options.get(param.kind))
        .any(|info| info.is_penalty())
}

/// The most durability an equipment item can have, by the rules its tooltip and
/// the server go by. `None` for an accessory, which has none.
pub fn max_durability(
    row: &crate::assets::textdata::itemdata::ItemDataRow,
    eq: &packets::agent::character_data::EquipmentData,
    magic_options: &crate::plugins::textdata::ClientMagicOptions,
) -> Option<u32> {
    use crate::assets::textdata::itemdata::StatRange;
    use crate::assets::textdata::magicoption::most_durability;
    let whole = row.stat_value(StatRange::Durability, eq.variance, eq.opt_level)?;
    let raised = eq.mag_params.iter().filter_map(|param| {
        let option = magic_options.get(param.kind)?;
        Some(option.durability(param.value))
    });
    Some(most_durability(whole, raised.sum()))
}

/// The points of durability at which the original begins to warn [F OpenVSRO, e404152d5].
pub const LOW_DURABILITY: u32 = 6;

/// What the player is warned of about a weapon or a piece of armor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wear {
    /// [`LOW_DURABILITY`] or less is left.
    Low,
    /// Nothing is left. The item counts for nothing until it is repaired.
    Broken,
}

/// How far `item` is worn down, if that is worth a warning. What never had a
/// durability is never broken.
pub fn wear(
    row: &crate::assets::textdata::itemdata::ItemDataRow,
    item: &InventoryItem,
    magic_options: &crate::plugins::textdata::ClientMagicOptions,
) -> Option<Wear> {
    let packets::agent::character_data::ItemTypeData::Equipment(equipment) = &item.data else {
        return None;
    };
    let most = max_durability(row, equipment, magic_options)?;
    match equipment.durability {
        _ if most == 0 => None,
        0 => Some(Wear::Broken),
        1..=LOW_DURABILITY => Some(Wear::Low),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use packets::agent::character_data::{ItemTypeData, RentInfo};

    /// A flute has no time to run out, and only the pet that is out is asked for.
    #[test]
    fn the_rent_of_a_pet_runs_out() {
        let pet = |slot, state, rent_seconds| InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id: 10365,
            data: ItemTypeData::CosPet {
                state,
                cos_ref_id: Some(10369),
                name: None,
                rent_seconds,
                extras: None,
            },
        };
        let mut inventory = Inventory {
            slots: vec![
                Some(pet(0, 2, None)),
                Some(pet(1, 3, Some(10))),
                Some(pet(2, 3, None)),
            ],
            ..Default::default()
        };
        assert_eq!(inventory.rent_left(), None);
        inventory.set_cos_state(2, COS_STATE_SUMMONED);
        inventory.set_rent(2, 3);
        assert_eq!(inventory.rent_left(), Some(3));
        inventory.run_times(1);
        assert_eq!(inventory.rent_left(), Some(2));
        inventory.run_times(5);
        assert_eq!(inventory.rent_left(), Some(0));
        inventory.set_rent(2, 61);
        assert_eq!(
            [1, 1].map(|second| inventory.run_times(second)),
            [false, true]
        );
    }

    /// Worn or not, but not for one that still sleeps.
    #[test]
    fn the_time_of_a_devils_spirit_runs_out() {
        let mut inv = inventory(45, vec![equipment(13, 0), equipment(14, 0)]);
        inv.avatar_slots = vec![None; 5];
        inv.avatar_slots[4] = Some(equipment(4, 0));
        inv.set_awake(13, 2);
        inv.set_awake(4, 3);
        for (seconds, over, left) in [
            (0, false, [Some(2), None, Some(3)]),
            (1, false, [Some(1), None, Some(2)]),
            (1, true, [Some(0), None, Some(1)]),
            (5, true, [Some(0), None, Some(0)]),
            (1, false, [Some(0), None, Some(0)]),
        ] {
            assert_eq!(inv.run_times(seconds), over);
            let spirits = [inv.get(13), inv.get(14), inv.avatar_slots[4].as_ref()];
            assert_eq!(spirits.map(|item| item.and_then(awake_for)), left);
        }
    }

    fn item(slot: u8, ref_id: u32, stack: Option<u16>) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: match stack {
                Some(stack_count) => ItemTypeData::Expendable {
                    stack_count,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
                None => ItemTypeData::TransformScroll { mask_ref_id: 0 },
            },
        }
    }

    /// Both directions, and an answer that names a slot in which nothing lies.
    #[test]
    fn an_avatar_move_crosses_the_two_bands() {
        let mut inv = Inventory {
            slots: {
                let mut s = vec![None; (BAG_FIRST_SLOT + 3) as usize];
                s[BAG_FIRST_SLOT as usize] = Some(item(BAG_FIRST_SLOT, 70, None));
                s
            },
            avatar_slots: vec![None; 5],
            gold: 0,
        };

        // put on: bag -> avatar, the bag slot empties and the slot id follows
        inv.apply_avatar_move(BAG_FIRST_SLOT, 2, true);
        assert!(inv.get(BAG_FIRST_SLOT).is_none());
        let worn = inv.get_avatar(2).expect("the costume is worn");
        assert_eq!((worn.ref_id, worn.slot), (70, 2));

        // take off: avatar -> bag, the other way round
        inv.apply_avatar_move(2, BAG_FIRST_SLOT + 1, false);
        assert!(inv.get_avatar(2).is_none());
        let back = inv
            .get(BAG_FIRST_SLOT + 1)
            .expect("the costume is in the bag");
        assert_eq!((back.ref_id, back.slot), (70, BAG_FIRST_SLOT + 1));

        // an ack that names an empty source changes nothing — local drift is
        // logged and dropped, never invented around
        let before = inv.avatar_slots.clone();
        inv.apply_avatar_move(BAG_FIRST_SLOT + 2, 3, true);
        assert_eq!(inv.avatar_slots, before);
    }

    fn inventory(size: u8, items: Vec<InventoryItem>) -> Inventory {
        let mut slots = vec![None; size as usize];
        for i in items {
            let slot = i.slot as usize;
            slots[slot] = Some(i);
        }
        Inventory {
            slots,
            avatar_slots: vec![],
            gold: 0,
        }
    }

    fn stack_at(inv: &Inventory, slot: u8) -> Option<u16> {
        match inv.get(slot)?.data {
            ItemTypeData::Expendable { stack_count, .. } => Some(stack_count),
            _ => None,
        }
    }

    /// Itemdata that knows nothing. Merging needs `max_stack`, so with this the
    /// merge path always declines and `apply_move` keeps its relocate/swap —
    /// which is exactly what the non-merge tests below want to exercise, and
    /// also the production fail-safe for an item whose row is missing.
    fn no_item_data() -> crate::plugins::textdata::ClientItemData {
        crate::plugins::textdata::ClientItemData::default()
    }

    /// Itemdata declaring one stackable ref, so the merge path can engage.
    fn stackable(ref_id: i32, max_stack: u32) -> crate::plugins::textdata::ClientItemData {
        use crate::assets::textdata::itemdata::ItemData;
        let mut fields = vec![String::from("0"); 161];
        fields[57] = max_stack.to_string(); // ItemdataFields::MaxStack
        crate::plugins::textdata::ClientItemData::from_data(ItemData(
            std::collections::HashMap::from([(ref_id, crate::assets::textdata::test_row(fields))]),
        ))
    }

    #[test]
    fn page_count_from_size() {
        assert_eq!(Inventory::default().page_count(), 1);
        assert_eq!(inventory(45, vec![]).page_count(), 1); // 32 bag slots
        assert_eq!(inventory(77, vec![]).page_count(), 2);
        assert_eq!(inventory(109, vec![]).page_count(), 3);
    }

    #[test]
    fn apply_move_relocates_and_swaps() {
        let mut inv = inventory(45, vec![item(13, 100, None), item(14, 200, None)]);
        inv.apply_move(13, 20, 0, &no_item_data());
        assert_eq!(inv.get(13), None);
        assert_eq!(inv.get(20).unwrap().ref_id, 100);
        assert_eq!(inv.get(20).unwrap().slot, 20);
        inv.apply_move(20, 14, 0, &no_item_data()); // different item -> swap
        assert_eq!(inv.get(14).unwrap().ref_id, 100);
        assert_eq!(inv.get(20).unwrap().ref_id, 200);
    }

    /// The unequip direction never swaps. go-sro accepts an equip→bag move
    /// only into an empty slot, so an ack naming an occupied one means our
    /// model drifted — and swapping there is what drew a bag item's icon in
    /// the weapon hole after unequipping a sword.
    #[test]
    fn unequipping_onto_an_occupied_bag_slot_leaves_the_equipment_slot_empty() {
        let mut inv = inventory(45, vec![item(6, 100, None), item(20, 200, None)]);

        inv.apply_move(6, 20, 1, &no_item_data());

        assert_eq!(inv.get(6), None, "the weapon slot must not gain an item");
        assert_eq!(inv.get(20).unwrap().ref_id, 100);
        assert_eq!(inv.get(20).unwrap().slot, 20);
    }

    /// ...but the equip direction still does: putting a second weapon on
    /// sends the worn one back to the bag slot it came from.
    #[test]
    fn equipping_over_a_worn_item_still_swaps_it_back_into_the_bag() {
        let mut inv = inventory(45, vec![item(6, 100, None), item(20, 200, None)]);

        inv.apply_move(20, 6, 1, &no_item_data());

        assert_eq!(inv.get(6).unwrap().ref_id, 200);
        assert_eq!(inv.get(6).unwrap().slot, 6);
        assert_eq!(inv.get(20).unwrap().ref_id, 100);
        assert_eq!(inv.get(20).unwrap().slot, 20);
    }

    /// Dropping a stack onto an identical one combines them.
    ///
    /// This test used to be `apply_move_swaps_stacks_like_go_sro` and asserted
    /// the exact opposite — that same-item stacks merely trade places, because
    /// go-sro's `swapItems` never merges. The server in use is not go-sro, and
    /// to the player a swap is indistinguishable from the drag doing nothing.
    #[test]
    fn same_item_stacks_merge_instead_of_swapping() {
        let data = stackable(5, 100);
        let mut inv = inventory(45, vec![item(13, 5, Some(50)), item(15, 5, Some(10))]);

        inv.apply_move(13, 15, 50, &data);

        assert_eq!(stack_at(&inv, 15), Some(60), "the target absorbs the stack");
        assert_eq!(inv.get(13), None, "an emptied source slot is cleared");
    }

    /// `01 00 0d 11 19 00 00`, what the server answers to 25 pieces off a stack of 200.
    #[test]
    fn a_part_of_a_stack_goes_into_an_empty_slot() {
        let mut inv = inventory(45, vec![item(13, 5, Some(200))]);

        inv.apply_move(13, 17, 25, &no_item_data());

        assert_eq!(stack_at(&inv, 13), Some(175));
        assert_eq!(stack_at(&inv, 17), Some(25));
        assert_eq!(inv.get(17).unwrap().slot, 17);

        inv.apply_move(17, 20, 25, &no_item_data());

        assert_eq!(inv.get(17), None, "all of them went");
        assert_eq!(stack_at(&inv, 20), Some(25));
    }

    /// A merge stops at `max_stack`; the remainder stays where it was rather
    /// than being silently destroyed or overflowing the target.
    #[test]
    fn a_merge_past_the_stack_cap_leaves_the_rest_behind() {
        let data = stackable(5, 100);
        let mut inv = inventory(45, vec![item(13, 5, Some(50)), item(15, 5, Some(80))]);

        inv.apply_move(13, 15, 50, &data);

        assert_eq!(stack_at(&inv, 15), Some(100), "capped at max_stack");
        assert_eq!(stack_at(&inv, 13), Some(30), "the overflow stays put");
        assert_eq!(inv.get(13).unwrap().slot, 13);
    }

    /// Only *identical* items merge. Two different stackables still swap, which
    /// is what a player rearranging their bag expects.
    #[test]
    fn different_items_still_swap() {
        let data = stackable(5, 100);
        let mut inv = inventory(45, vec![item(13, 5, Some(50)), item(15, 9, Some(10))]);

        inv.apply_move(13, 15, 50, &data);

        assert_eq!(inv.get(15).unwrap().ref_id, 5);
        assert_eq!(inv.get(13).unwrap().ref_id, 9);
    }

    /// An unstackable item never merges, however many the ack claims — two
    /// identical swords are two swords, not a stack of two.
    #[test]
    fn identical_unstackables_swap_rather_than_merge() {
        let data = stackable(5, 1); // max_stack 1
        let mut inv = inventory(45, vec![item(13, 5, Some(1)), item(15, 5, Some(1))]);

        inv.apply_move(13, 15, 1, &data);

        assert!(inv.get(13).is_some(), "both slots must still hold an item");
        assert_eq!(stack_at(&inv, 15), Some(1));
    }

    /// The equipment band is never a merge target: an equip or unequip that
    /// happens to involve identical items has to keep its relocate/swap
    /// behaviour, or a weapon would be absorbed into a bag stack.
    #[test]
    fn the_equipment_band_never_merges() {
        let data = stackable(5, 100);
        let mut inv = inventory(45, vec![item(6, 5, Some(1)), item(20, 5, Some(1))]);

        inv.apply_move(6, 20, 1, &data);

        assert_eq!(inv.get(6), None, "unequip relocates, as before");
        assert_eq!(stack_at(&inv, 20), Some(1), "no absorption happened");
    }

    #[test]
    fn stacks_merge_in_the_first_slots_of_a_chest_too() {
        let data = stackable(5, 100);
        let mut chest = inventory(45, vec![item(2, 5, Some(50)), item(6, 5, Some(10))]);

        chest.shift(2, 6, 50, &data);

        assert_eq!(stack_at(&chest, 6), Some(60));
        assert_eq!(chest.get(2), None);
    }

    /// A missing itemdata row means `max_stack` is unknown, and an unknown cap
    /// must not be guessed — the move falls back to the old relocate/swap.
    #[test]
    fn an_unknown_item_falls_back_to_swapping() {
        let mut inv = inventory(45, vec![item(13, 5, Some(50)), item(15, 5, Some(10))]);

        inv.apply_move(13, 15, 50, &no_item_data());

        assert_eq!(stack_at(&inv, 13), Some(10));
        assert_eq!(stack_at(&inv, 15), Some(50));
    }

    pub(crate) fn equipment(slot: u8, durability: u32) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id: 1,
            data: ItemTypeData::Equipment(packets::agent::character_data::EquipmentData {
                opt_level: 0,
                variance: 0,
                durability,
                mag_params: vec![],
                socket_tag: 0,
                sockets: vec![],
                elixir_tag: 0,
                adv_elixirs: vec![],
            }),
        }
    }

    /// A blade of 42 points, and what has none to lose.
    #[test]
    fn the_player_is_warned_when_six_points_are_left() {
        let warned = |most: &str, durability| {
            let mut fields = vec![String::from("0"); 161];
            (fields[63], fields[64]) = (most.into(), most.into());
            let row = crate::assets::textdata::test_row(fields);
            wear(&row, &equipment(6, durability), &default())
        };
        assert_eq!(warned("42", 7), None);
        assert_eq!(warned("42", 6), Some(Wear::Low));
        assert_eq!(warned("42", 1), Some(Wear::Low));
        assert_eq!(warned("42", 0), Some(Wear::Broken));
        assert_eq!(warned("0", 0), None);
    }

    fn durability_at(inv: &Inventory, slot: u8) -> Option<u32> {
        match &inv.get(slot)?.data {
            ItemTypeData::Equipment(equipment) => Some(equipment.durability),
            _ => None,
        }
    }

    /// 0x3052, real `packet_dump/0x3052.log` bodies: slot 6 is the weapon and
    /// slot 1 the chest, both wearing down over the capture.
    #[test]
    fn durability_push_updates_the_equipment_slot() {
        let mut inv = inventory(45, vec![equipment(6, 68), equipment(1, 47)]);

        inv.set_durability(6, 67);
        inv.set_durability(1, 46);

        assert_eq!(durability_at(&inv, 6), Some(67));
        assert_eq!(durability_at(&inv, 1), Some(46));
    }

    /// The original's handler bails on `0x6f < slot` before it touches an item
    /// array (`sro_client.exe@008adf50:62`), so a push above that band is
    /// dropped rather than folded into the flat slot space.
    #[test]
    fn durability_push_above_the_original_slot_band_is_ignored() {
        let mut inv = inventory(0x80, vec![equipment(6, 49), equipment(0x70, 49)]);

        inv.set_durability(0x70, 99);
        inv.set_durability(6, 99);

        assert_eq!(durability_at(&inv, 0x70), Some(49));
        assert_eq!(durability_at(&inv, 6), Some(99));
    }

    /// A durability push naming an empty or non-equipment slot is ignored —
    /// the original casts hard there, we must not panic or corrupt the slot.
    #[test]
    fn durability_push_ignores_a_slot_without_equipment() {
        let mut inv = inventory(45, vec![item(13, 10, Some(5))]);

        inv.set_durability(13, 99);
        inv.set_durability(44, 99);

        assert_eq!(stack_at(&inv, 13), Some(5));
        assert!(inv.get(44).is_none());
    }

    /// 0x3040 type 8 carries the absolute new stack total; 0 means the stack
    /// was consumed and the slot is now empty.
    #[test]
    fn quantity_push_sets_the_stack_and_zero_clears_it() {
        let mut inv = inventory(45, vec![item(13, 10, Some(5)), item(14, 10, Some(3))]);

        inv.set_stack_count(13, 9);
        inv.set_stack_count(14, 0);

        assert_eq!(stack_at(&inv, 13), Some(9));
        assert!(inv.get(14).is_none());
    }

    /// 0x3092 grows the bag. It must never shrink it: SRO has no bag-shrink,
    /// and honouring one would drop items the server still believes we hold.
    #[test]
    fn capacity_push_grows_the_bag_but_never_shrinks_it() {
        let mut inv = inventory(45, vec![item(44, 10, Some(1))]);

        inv.set_capacity(77);
        assert_eq!(inv.size(), 77);

        inv.set_capacity(45);
        assert_eq!(inv.size(), 77);
        assert_eq!(stack_at(&inv, 44), Some(1));
    }
}
