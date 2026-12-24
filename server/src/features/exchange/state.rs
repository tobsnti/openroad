//! The open trades and what each trader may do when [F OpenVSRO, 3fd41c714]:
//! it puts items and gold into its offer, locks it, and agrees once both offers
//! are locked. With the second yes they change hands ([`super::deal`]).
//!
//! An offer only names what its owner gives; everything stays in the bags until
//! then. So a trade can end at any step, and nobody has lost or gained.

use crate::store::Item;

/// The most items one offer holds [F OpenVSRO, 3fd41c714].
const MOST_ITEMS: usize = 12;

// The codes a step is refused with [F OpenVSRO, 3fd41c714].
/// No item in the offer has that number.
const NO_SUCH_NUMBER: u16 = 0x1806;
const NOT_ENOUGH_GOLD: u16 = 0x180F;
/// The trade is at another step. The original ends the trade with it, too
/// [V capture, peer vSRO].
pub(super) const WRONG_STEP: u16 = 0x181F;
const OFFER_FULL: u16 = 0x1821;
const OFFER_EMPTY: u16 = 0x1824;
const ALREADY_OFFERED: u16 = 0x182D;
const NO_ROOM_AT_PARTNER: u16 = 0x1836;

/// What a trader gives if the trade completes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Offer {
    /// As they lie in its bag. The wire numbers them by their place here.
    pub items: Vec<Item>,
    pub gold: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Open,
    Locked,
    Agreed,
}

/// A trader.
pub(super) struct Side {
    pub uid: u32,
    offer: Offer,
    step: Step,
}

impl Side {
    pub fn offer(&self) -> &Offer {
        &self.offer
    }

    /// The offer, which only a trader that has not locked it may change.
    fn open_offer(&mut self) -> Result<&mut Offer, u16> {
        match self.step {
            Step::Open => Ok(&mut self.offer),
            Step::Locked | Step::Agreed => Err(WRONG_STEP),
        }
    }

    /// Adds `item` to the offer, for a partner whose bag has `room` free slots;
    /// its number there.
    pub fn put(&mut self, item: Item, room: usize) -> Result<u8, u16> {
        let items = &mut self.open_offer()?.items;
        if items.iter().any(|offered| offered.slot == item.slot) {
            return Err(ALREADY_OFFERED);
        }
        let number = items.len();
        if number == MOST_ITEMS {
            return Err(OFFER_FULL);
        }
        if room <= number {
            return Err(NO_ROOM_AT_PARTNER);
        }
        items.push(item);
        Ok(number as u8)
    }

    /// Takes the item `number` out of the offer; those behind it move up.
    pub fn take_back(&mut self, number: u8) -> Result<(), u16> {
        let items = &mut self.open_offer()?.items;
        if items.is_empty() {
            return Err(OFFER_EMPTY);
        }
        if usize::from(number) >= items.len() {
            return Err(NO_SUCH_NUMBER);
        }
        items.remove(usize::from(number));
        Ok(())
    }

    /// Offers `amount` of the `held` gold in place of what it offered before.
    pub fn offer_gold(&mut self, amount: u64, held: u64) -> Result<(), u16> {
        let offer = self.open_offer()?;
        if amount > held {
            return Err(NOT_ENOUGH_GOLD);
        }
        offer.gold = amount;
        Ok(())
    }

    /// Locks the offer. It may do so again until the partner has locked its own.
    pub fn lock(&mut self, partner: &Side) -> Result<(), u16> {
        if self.step != Step::Open && partner.step != Step::Open {
            return Err(WRONG_STEP);
        }
        self.step = Step::Locked;
        Ok(())
    }

    /// Agrees to two locked offers; whether both traders have agreed.
    pub fn agree(&mut self, partner: &Side) -> Result<bool, u16> {
        if self.step == Step::Open || partner.step == Step::Open {
            return Err(WRONG_STEP);
        }
        self.step = Step::Agreed;
        Ok(partner.step == Step::Agreed)
    }
}

/// The open trades. A character is in one at most: who trades can neither ask
/// nor be asked ([`super::invite`]).
#[derive(Default)]
pub(super) struct Trades(Vec<[Side; 2]>);

impl Trades {
    pub fn open(&mut self, asker: u32, asked: u32) {
        self.0.push([asker, asked].map(|uid| Side {
            uid,
            offer: Offer::default(),
            step: Step::Open,
        }));
    }

    /// The character `uid` as a trader, and its partner.
    pub fn of(&self, uid: u32) -> Option<(&Side, &Side)> {
        self.0.iter().find_map(|[a, b]| match uid {
            _ if a.uid == uid => Some((a, b)),
            _ if b.uid == uid => Some((b, a)),
            _ => None,
        })
    }

    pub fn of_mut(&mut self, uid: u32) -> Option<(&mut Side, &mut Side)> {
        self.0.iter_mut().find_map(|[a, b]| match uid {
            _ if a.uid == uid => Some((a, b)),
            _ if b.uid == uid => Some((b, a)),
            _ => None,
        })
    }

    /// Ends the trade of the character `uid`; the traders it had.
    pub fn close(&mut self, uid: u32) -> Option<[u32; 2]> {
        let at = self
            .0
            .iter()
            .position(|sides| sides.iter().any(|side| side.uid == uid))?;
        Some(self.0.swap_remove(at).map(|side| side.uid))
    }
}
