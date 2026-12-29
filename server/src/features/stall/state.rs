//! What stands in a stall, who is at it, and what its owner may change when
//! [F OpenVSRO, 3fd41c714].
//!
//! A stall only names what its owner sells. The items stay in the owner's bag
//! until they are bought, so a stall can close at any time and nobody has lost
//! or gained.

use std::collections::BTreeMap;

use crate::store::Item;

/// The slots of a stall [F OpenVSRO, 3fd41c714].
pub(super) const SLOTS: usize = 10;
/// The most visitors at a time; with the owner they are eight
/// [F OpenVSRO, 3fd41c714].
const MOST_VISITORS: usize = 7;
/// The longest title and the longest note, in bytes [F OpenVSRO, 3fd41c714].
const LONGEST_TEXT: usize = 64;
/// The highest price of a slot [F OpenVSRO, 3fd41c714].
const HIGHEST_PRICE: u64 = 9_999_999_999;

// The codes a change is refused with, `{2, code}` [F OpenVSRO, 3fd41c714].
const NO_ITEM: u16 = 0x3C06;
const WRONG_QUANTITY: u16 = 0x3C07;
const WRONG_PRICE: u16 = 0x3C08;
const WRONG_TITLE: u16 = 0x3C09;
const NOTE_TOO_LONG: u16 = 0x3C0A;
/// No slot has that number, or it is empty.
const NO_WARE: u16 = 0x3C10;
const ALREADY_IN: u16 = 0x3C13;
/// The stall is on sale; a mode there is not gets the same code.
const ON_SALE: u16 = 0x3C2B;
pub(super) const NOT_TRADABLE: u16 = 0x3C2D;
const NO_FREE_SLOT: u16 = 0x3C30;
const NEITHER_ON_NOR_OFF: u16 = 0x3C31;
const NO_GROUP: u16 = 0x3C3C;

/// An item for sale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ware {
    /// As it lies in the owner's bag. It is sold as a whole.
    pub item: Item,
    /// Of the whole item, not of a piece of the stack.
    pub price: u64,
}

/// What a client wants to put in, and what the server knows of it.
pub(super) struct NewWare {
    pub slot: u8,
    /// The item in the bag slot it names.
    pub item: Option<Item>,
    /// Whether that can go on sale, or why it cannot.
    pub sells: Result<(), u16>,
    pub quantity: u16,
    pub price: u64,
    /// The group of the market search. The original takes any but 0.
    pub group: u32,
}

#[derive(Debug, Default)]
pub(super) struct Stall {
    title: String,
    note: String,
    on_sale: bool,
    /// Which it is only while it is on sale.
    in_network: bool,
    mode: u8,
    wares: [Option<Ware>; SLOTS],
    /// The unique ids of the visitors, in the order they came.
    visitors: Vec<u32>,
}

impl Stall {
    /// A new stall: empty and not on sale.
    pub fn new(title: String) -> Result<Stall, u16> {
        Ok(Stall {
            title: checked_title(title)?,
            ..Stall::default()
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn is_on_sale(&self) -> bool {
        self.on_sale
    }

    pub fn is_in_network(&self) -> bool {
        self.in_network
    }

    pub fn mode(&self) -> u8 {
        self.mode
    }

    pub fn visitors(&self) -> &[u32] {
        &self.visitors
    }

    pub fn is_full(&self) -> bool {
        self.visitors.len() == MOST_VISITORS
    }

    pub fn enter(&mut self, uid: u32) {
        self.visitors.push(uid);
    }

    pub fn leave(&mut self, uid: u32) {
        self.visitors.retain(|visitor| *visitor != uid);
    }

    /// The items for sale and their slots, the first slot first.
    pub fn wares(&self) -> impl Iterator<Item = (u8, &Ware)> {
        (0..)
            .zip(&self.wares)
            .filter_map(|(slot, ware)| Some((slot, ware.as_ref()?)))
    }

    /// The item for sale in `slot`.
    pub fn ware(&self, slot: u8) -> Result<Ware, u16> {
        let ware = self.wares.get(usize::from(slot)).copied().flatten();
        ware.ok_or(NO_WARE)
    }

    /// The title changes only while the stall is not on sale, as do the items
    /// and their prices.
    pub fn rename(&mut self, title: String) -> Result<(), u16> {
        self.not_on_sale()?;
        self.title = checked_title(title)?;
        Ok(())
    }

    pub fn put(&mut self, new: NewWare) -> Result<(), u16> {
        self.not_on_sale()?;
        let slot = self.slot_for(new.slot)?;
        let item = new.item.ok_or(NO_ITEM)?;
        if self.wares().any(|(_, ware)| ware.item.slot == item.slot) {
            return Err(ALREADY_IN);
        }
        new.sells?;
        let price = checked(item, new.quantity, new.price)?;
        if new.group == 0 {
            return Err(NO_GROUP);
        }
        self.wares[slot] = Some(Ware { item, price });
        Ok(())
    }

    /// Where an item for `slot` goes: another one if that has an item already.
    fn slot_for(&self, slot: u8) -> Result<usize, u16> {
        match self.wares.get(usize::from(slot)) {
            None => Err(NO_WARE),
            Some(None) => Ok(usize::from(slot)),
            Some(Some(_)) => {
                let free = self.wares.iter().position(Option::is_none);
                free.ok_or(NO_FREE_SLOT)
            }
        }
    }

    pub fn reprice(&mut self, slot: u8, quantity: u16, price: u64) -> Result<(), u16> {
        self.not_on_sale()?;
        let item = self.ware(slot)?.item;
        let price = checked(item, quantity, price)?;
        self.wares[usize::from(slot)] = Some(Ware { item, price });
        Ok(())
    }

    /// The owner takes the item of `slot` out.
    pub fn take_out(&mut self, slot: u8) -> Result<(), u16> {
        self.not_on_sale()?;
        self.ware(slot)?;
        self.sold(slot);
        Ok(())
    }

    /// The item of `slot` is not for sale any more.
    pub fn sold(&mut self, slot: u8) {
        self.wares[usize::from(slot)] = None;
    }

    pub fn set_mode(&mut self, mode: u8) -> Result<(), u16> {
        if mode > 2 {
            return Err(ON_SALE);
        }
        self.mode = mode;
        Ok(())
    }

    /// Puts the stall on sale, and into the stall network if it `joins` it, or takes it off.
    pub fn put_on_sale(&mut self, on_sale: u8, joins: bool) -> Result<(), u16> {
        self.on_sale = match on_sale {
            0 => false,
            1 => true,
            _ => return Err(NEITHER_ON_NOR_OFF),
        };
        self.in_network = self.on_sale && joins;
        Ok(())
    }

    pub fn set_note(&mut self, note: String) -> Result<(), u16> {
        if note.len() > LONGEST_TEXT {
            return Err(NOTE_TOO_LONG);
        }
        self.note = note;
        Ok(())
    }

    fn not_on_sale(&self) -> Result<(), u16> {
        match self.on_sale {
            true => Err(ON_SALE),
            false => Ok(()),
        }
    }
}

fn checked_title(title: String) -> Result<String, u16> {
    match title.len() {
        1..=LONGEST_TEXT => Ok(title),
        _ => Err(WRONG_TITLE),
    }
}

/// The price of `item`, which goes as a whole: `quantity` is its count.
fn checked(item: Item, quantity: u16, price: u64) -> Result<u64, u16> {
    if quantity != item.count {
        return Err(WRONG_QUANTITY);
    }
    if price > HIGHEST_PRICE {
        return Err(WRONG_PRICE);
    }
    Ok(price)
}

/// The stalls by the unique id of their owner. A character is at one at most:
/// who is at one can neither open nor enter another (`occupation`).
#[derive(Default)]
pub(super) struct Stalls(BTreeMap<u32, Stall>);

impl Stalls {
    pub fn open(&mut self, owner: u32, stall: Stall) {
        self.0.insert(owner, stall);
    }

    pub fn close(&mut self, owner: u32) -> Option<Stall> {
        self.0.remove(&owner)
    }

    /// The stall of `owner`.
    pub fn of(&self, owner: u32) -> Option<&Stall> {
        self.0.get(&owner)
    }

    pub fn of_mut(&mut self, owner: u32) -> Option<&mut Stall> {
        self.0.get_mut(&owner)
    }

    /// The stalls in the stall network and their owners.
    pub fn in_network(&self) -> impl Iterator<Item = (u32, &Stall)> {
        let stalls = self.0.iter().map(|(owner, stall)| (*owner, stall));
        stalls.filter(|(_, stall)| stall.in_network)
    }

    /// The owner of the stall the character `uid` visits.
    pub fn visited_by(&self, uid: u32) -> Option<u32> {
        let mut stalls = self.0.iter();
        stalls
            .find(|(_, stall)| stall.visitors.contains(&uid))
            .map(|(owner, _)| *owner)
    }

    /// Who is at the stall the character `uid` is at, its owner first.
    pub fn company_of(&self, uid: u32) -> Option<Vec<u32>> {
        let owner = match self.of(uid) {
            Some(_) => uid,
            None => self.visited_by(uid)?,
        };
        let visitors = self.of(owner)?.visitors();
        Some([&[owner][..], visitors].concat())
    }
}
