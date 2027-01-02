//! Alchemy material on the third page of the alchemy box: monsters leave it behind, and
//! each piece comes apart into the four elements that a tablet takes.
//!
//! Idea: eight stacks can lie on the page. The server takes the first apart at once and each
//! other one some seconds after the one before, and tells of each. Until the last did, the
//! page stays as it is and its button stops what is left. As in the original nothing asks
//! before it: material is good for nothing else [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::alchemy::{
    Alchemy7155Request, Alchemy7155Response, Alchemy7155Step, Alchemy7155Stopped,
    ALCHEMY_TYPE_DISJOIN,
};

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::hud::alchemy::model::{AlchemyPage, AlchemyState};
use crate::plugins::hud::alchemy::outcome::{fill, MSG_CANCELLED};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::textdata::{ClientItemData, Tables};

pub fn is_material(item: &ItemDataRow) -> bool {
    item.type_ids() == Some((3, 3, 11, 4))
}

/// A stack of it on the page.
pub struct Stack<'a> {
    /// Its place there, and its slot of the bag.
    pub place: usize,
    pub slot: u8,
    pub count: u16,
    pub row: &'a ItemDataRow,
}

impl Stack<'_> {
    /// How much rondo it takes to take all of it apart.
    pub fn takes(&self) -> u64 {
        u64::from(self.count) * self.row.void_rondo()
    }
}

/// The stacks on the page, in the order of their places.
pub fn stacks<'a>(
    state: &AlchemyState,
    bag: &Inventory,
    items: &'a ClientItemData,
) -> Vec<Stack<'a>> {
    let stack = |(place, slot)| {
        let item = bag.get(slot)?;
        let row = items.get(&(item.ref_id as i32))?;
        is_material(row).then(|| Stack {
            place,
            slot,
            count: stack_count(item).unwrap_or(1),
            row,
        })
    };
    state.laid().filter_map(stack).collect()
}

/// What the server is asked for.
pub fn request(stacks: &[Stack]) -> Alchemy7155Request {
    Alchemy7155Request::Slots {
        alchemy_type: ALCHEMY_TYPE_DISJOIN,
        slots: stacks.iter().map(|stack| stack.slot).collect(),
    }
}

/// A stack that came apart leaves the page. After the last, or when the server took no
/// more of them, the page is the player's again.
pub fn follow_stacks(
    mut answers: MessageReader<Alchemy7155Response>,
    mut stopped: MessageReader<Alchemy7155Stopped>,
    mut state: ResMut<AlchemyState>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    let waits = |state: &AlchemyState| state.pending && state.page == AlchemyPage::Elementation;
    for answer in answers.read() {
        let ran = match answer {
            Alchemy7155Response::Accepted(Alchemy7155Step::Ran { slot, .. }) => Some(*slot),
            Alchemy7155Response::Accepted(Alchemy7155Step::Closed) => {
                log.tell(fill(&tables.ui_strings, MSG_CANCELLED, &[]));
                None
            }
            Alchemy7155Response::Refused { .. } => None,
        };
        if waits(&state) {
            if let Some(slot) = ran {
                state.release(slot);
            }
            state.pending = ran.is_some() && state.laid().next().is_some();
        }
    }
    if stopped.read().count() > 0 && waits(&state) {
        state.pending = false;
    }
}
