//! Two characters hand over what they offer. What both hold afterwards comes
//! out of one calculation, and nothing is changed before it is known: a deal
//! happens as a whole or not at all.

use packets::agent::ingame::CharacterPointsUpdate;
use packets::Packet;

use super::state::Offer;
use super::tell;
use crate::store::{Character, Item, BAG_START};
use crate::world::World;

// Why a deal is refused [F OpenVSRO, 3fd41c714].
pub(super) const NOTHING_OFFERED: u16 = 0x1823;
/// An offered item is not in the bag as it was offered, the bag has no room
/// for what the partner gives, or the gold does not cover the offer.
pub(super) const NOT_POSSIBLE: u16 = 0x1841;

/// Each of the two characters gets what the other offers for its own, or
/// nothing changes. Whose gold is another now is told how much it has; that
/// who paid and got the same is not told is [U].
pub(super) fn hand_over(world: &mut World, parties: &[(u32, Offer); 2]) -> Result<(), u16> {
    let [(a, from_a), (b, from_b)] = parties;
    let (Some(one), Some(other)) = (world.player(*a), world.player(*b)) else {
        return Err(NOT_POSSIBLE);
    };
    let holdings = settle((&one.character, from_a), (&other.character, from_b))?;
    for (uid, holding) in [*a, *b].into_iter().zip(holdings) {
        let player = world.player_mut(uid).expect("looked up above");
        player.character.bag = holding.bag;
        let before = std::mem::replace(&mut player.character.gold, holding.gold);
        if before != holding.gold {
            let gold = CharacterPointsUpdate::Gold {
                amount: holding.gold,
                display: 0,
            };
            tell(world, uid, Packet::CharacterPointsUpdate(gold));
        }
    }
    Ok(())
}

/// The part of a character a deal changes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Holding {
    pub bag: Vec<Item>,
    pub gold: u64,
}

/// What `a` and `b` hold once each has the other's offer in place of its own.
pub(super) fn settle(
    (a, from_a): (&Character, &Offer),
    (b, from_b): (&Character, &Offer),
) -> Result<[Holding; 2], u16> {
    if [from_a, from_b]
        .iter()
        .all(|offer| offer.items.is_empty() && offer.gold == 0)
    {
        return Err(NOTHING_OFFERED);
    }
    let both = after(a, from_a, from_b).zip(after(b, from_b, from_a));
    let (a, b) = both.ok_or(NOT_POSSIBLE)?;
    Ok([a, b])
}

/// The free slots of a character's bag, the first one first.
pub(super) fn free_slots(c: &Character) -> impl Iterator<Item = u8> + '_ {
    (BAG_START..c.inventory_size).filter(|slot| c.bag.iter().all(|held| held.slot != *slot))
}

/// What `c` holds once it gave `gives` and got `gets`. The items it gets land
/// in the order of the offer in the slots that were free before: the slots of
/// what it gives stay empty (both traders of 2026-08-20, their 0x3013 before
/// and after) [V capture, peer vSRO]. The gold it gets may pay for what it
/// gives [F OpenVSRO, 3fd41c714].
fn after(c: &Character, gives: &Offer, gets: &Offer) -> Option<Holding> {
    let mut bag = c.bag.clone();
    for item in &gives.items {
        let at = bag.iter().position(|held| held == item)?;
        bag.remove(at);
    }
    let mut free = free_slots(c);
    for item in &gets.items {
        let slot = free.next()?;
        bag.push(Item { slot, ..*item });
    }
    let gold = c.gold.checked_add(gets.gold)?.checked_sub(gives.gold)?;
    Some(Holding { bag, gold })
}
