//! State the stall window renders from (#779).
//!
//! The window is driven entirely from this resource, and only what the server
//! sends changes it (`net.rs`, `owner.rs`). The wire itself is modelled in
//! `packets/src/agent/stall.rs`.

use bevy::prelude::*;

use packets::agent::character_data::InventoryItem;

/// The two states of `GDR_STALL_OWNERSTATE_*`. Both strings and both icons
/// ship (`UIIT_STT_TRADING_NOW` / `UIIT_STT_STALL_MODIFYING`,
/// `stl_condition_icon_01/_02.ddj`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StallTradingState {
    /// "Trading now" — the stall is open for business.
    #[default]
    Open,
    /// "Modifying" — the owner is editing the stall.
    Modifying,
}

/// One occupied grid cell: the wire's row (`StallItemRow`) and the item's name.
#[derive(Debug, Clone, PartialEq)]
pub struct StallRow {
    /// The item as the listing carries it; its `slot` is the **stall** slot. The
    /// take-down carry draws it, and a buyer's client puts this very item into
    /// its own bag (`net::on_stall_buy_response`).
    pub item: InventoryItem,
    /// Where the item lies in the owner's bag until it is sold.
    pub inventory_slot: u8,
    pub name: String,
    /// Drawn by the row template's quantity cell `GDR_STALLSLOT_AMOUNT`
    /// (`ifstallslot.txt:44`).
    pub quantity: u16,
    pub price: u64,
}

/// The stall window's model.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct StallState {
    pub open: bool,
    /// The character whose stall the window shows, ours or another's.
    pub unique_id: Option<u32>,
    /// True while the stall on screen is **ours** (`0xB0B1` accepted our
    /// create, #781). The window is one shell for both roles — owner-only
    /// controls are runtime-toggled, not a second window
    /// (`docs/re/ui/hud-stall-window.md` §4) — so this flag is what tells a
    /// buy from an edit.
    pub owner: bool,
    /// `UIIT_STT_STALL_DEFAULT_TITLE` is `[%s]'s stall.` — the default is
    /// filled in by whoever knows the owner's name, not here.
    pub title: String,
    /// `UIIT_STT_STALL_DEFAULT_OWNERMSG`, same reasoning.
    pub greeting: String,
    pub trading: StallTradingState,
    /// Our stall is in the stall network.
    pub in_network: bool,
    /// Ten cells, matching the grid and the wire capacity
    /// (`docs/re/systems/stall.md:78-80`).
    pub slots: Vec<Option<StallRow>>,
}

impl Default for StallState {
    fn default() -> Self {
        Self {
            open: false,
            unique_id: None,
            owner: false,
            title: String::new(),
            greeting: String::new(),
            trading: StallTradingState::Open,
            in_network: false,
            slots: vec![None; super::ui::STALL_SLOTS],
        }
    }
}

impl StallState {
    /// Whether our own stall has the item of the bag's `slot` for sale: it lies there still, and
    /// stays out of reach until it is sold or taken back [F OpenVSRO, e404152d5:
    /// `CNetProcessIn::ReadStallItems`].
    pub fn offers(&self, slot: u8) -> bool {
        let mut rows = self.slots.iter().flatten();
        self.owner && rows.any(|row| row.inventory_slot == slot)
    }
}

/// Whether the player stands at a stall, its own or another's. The server
/// takes no step of it until the stall is closed or left
/// [F OpenVSRO, 3fd41c714].
pub fn is_at_a_stall(state: Option<Res<StallState>>) -> bool {
    state.is_some_and(|state| state.open)
}

#[cfg(test)]
pub(crate) fn test_row(name: &str, quantity: u16, price: u64) -> StallRow {
    use packets::agent::character_data::{ItemTypeData, RentInfo};
    StallRow {
        item: InventoryItem {
            slot: 0,
            rent: RentInfo::default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: quantity,
                assimilation_prob: None,
                mag_params: vec![],
            },
        },
        inventory_slot: 13,
        name: name.into(),
        quantity,
        price,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// The model's capacity is the grid's capacity is the wire's capacity —
    /// three numbers that must never drift apart.
    #[test]
    fn a_fresh_stall_has_exactly_ten_empty_slots() {
        let state = StallState::default();
        assert_eq!(state.slots.len(), 10);
        assert!(state.slots.iter().all(Option::is_none));
        assert!(!state.open);
        assert_eq!(state.trading, StallTradingState::Open);
    }
}
