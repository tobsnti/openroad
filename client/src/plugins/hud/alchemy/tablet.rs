//! A tablet on the third page of the alchemy box: with the elements that it names it
//! becomes a stone.
//!
//! Idea: like the rondo that takes equipment apart, the elements come out of the bag by
//! themselves, so the tablet alone is laid on the page. Four places show the elements and how
//! many the tablet takes of each; one is dim while the bag has too few of it. That is ours,
//! for in the original the player lays each element too. As there, nothing asks before it:
//! all that is used up is on the page [F OpenVSRO, e404152d5].

use packets::agent::alchemy::{Alchemy7155Request, ALCHEMY_TYPE_MANUFACTURE};
use packets::agent::character_data::InventoryItem;

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::hud::alchemy::outcome::Row;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::textdata::ClientItemData;

pub const NO_ELEMENTS: Row = (
    "UIIT_MSG_ENCHANT_LOAD_ELEMENT_FIRST",
    "You have to put elements, whichs are listed in tablet.",
);

pub fn is_tablet(item: &ItemDataRow) -> bool {
    item.type_ids() == Some((3, 3, 11, 3))
}

pub fn is_element(item: &ItemDataRow) -> bool {
    item.type_ids() == Some((3, 3, 11, 5))
}

/// A tablet on the page.
pub struct Tablet<'a> {
    /// Its slot of the bag.
    slot: u8,
    pub row: &'a ItemDataRow,
    pub elements: Vec<Element<'a>>,
}

pub struct Element<'a> {
    pub row: &'a ItemDataRow,
    pub takes: u16,
    /// The slot of a stack that has enough of it: two that have enough together do not do.
    pub stack: Option<u8>,
}

impl<'a> Tablet<'a> {
    /// `None` if the data do not say what it takes.
    pub fn new(
        slot: u8,
        row: &'a ItemDataRow,
        bag: &Inventory,
        items: &'a ClientItemData,
    ) -> Option<Self> {
        let element = |nth| {
            let code = row.param_desc(nth)?;
            let takes = u16::try_from(row.param(nth)?).ok()?;
            let mut rows = items.data()?.0.iter();
            let (id, row) = rows.find(|(_, row)| row.code_name() == code)?;
            let enough = |item: &InventoryItem| {
                item.ref_id as i32 == *id && stack_count(item) >= Some(takes)
            };
            let mut slots = bag.slots.iter();
            let stack = slots.position(|item| item.as_ref().is_some_and(enough));
            let stack = stack.and_then(|slot| u8::try_from(slot).ok());
            Some(Element { row, takes, stack })
        };
        let elements = (1..=4).map(element).collect::<Option<_>>()?;
        Some(Self {
            slot,
            row,
            elements,
        })
    }

    /// What the server is asked for, `None` while the bag has too few of an element.
    pub fn request(&self) -> Option<Alchemy7155Request> {
        let stacks = self.elements.iter().map(|element| element.stack);
        let slots = [Some(self.slot)].into_iter().chain(stacks);
        Some(Alchemy7155Request::Slots {
            alchemy_type: ALCHEMY_TYPE_MANUFACTURE,
            slots: slots.collect::<Option<_>>()?,
        })
    }
}
