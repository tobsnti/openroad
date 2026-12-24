//! Two characters hand over what they offer. What both hold afterwards comes
//! out of one calculation, and nothing is changed before it is known: a deal
//! happens as a whole or not at all.

use packets::agent::ingame::CharacterPointsUpdate;
use packets::Packet;

use crate::store::{Character, Item};
use crate::world::World;

// Why a deal is refused [F OpenVSRO, 3fd41c714].
pub(crate) const NOTHING_OFFERED: u16 = 0x1823;
/// An offered item is not in the bag as it was offered, the bag has no room
/// for what the partner gives, or the gold does not cover the offer.
pub(crate) const DEAL_IMPOSSIBLE: u16 = 0x1841;

/// What a character gives in a trade, or for what it buys of another one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Offer {
    /// As they lie in its bag.
    pub items: Vec<Item>,
    pub gold: u64,
}

/// What a deal is in the item log: the original's numbers for who gives and for
/// who gets.
#[derive(Clone, Copy)]
pub(crate) struct Deed {
    pub item: (u8, u8),
    pub gold: (u8, u8),
}

/// Each of the two characters gets what the other offers for its own, or
/// nothing changes. What changes hands goes into the item log as `deed`. Whose
/// gold is another now is told how much it has; that who paid and got the same
/// is not told is [U].
pub(crate) fn hand_over(
    world: &mut World,
    deed: Deed,
    parties: &[(u32, Offer); 2],
) -> Result<(), u16> {
    let [(a, from_a), (b, from_b)] = parties;
    let (Some(one), Some(other)) = (world.player(*a), world.player(*b)) else {
        return Err(DEAL_IMPOSSIBLE);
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
            if let Some(session) = world.session_of(uid) {
                world.send(session, Packet::CharacterPointsUpdate(gold));
            }
        }
    }
    log(world, deed, (*a, *b), from_a);
    log(world, deed, (*b, *a), from_b);
    Ok(())
}

/// Writes into the item log what `giver` gave to `taker`.
fn log(world: &mut World, deed: Deed, (giver, taker): (u32, u32), gives: &Offer) {
    for mut item in gives.items.iter().copied() {
        world.log_item(deed.item.0, (giver, Some(taker)), &mut item);
        world.log_item(deed.item.1, (taker, Some(giver)), &mut item);
    }
    if gives.gold > 0 {
        world.log_gold(deed.gold.0, (giver, Some(taker)), gives.gold);
        world.log_gold(deed.gold.1, (taker, Some(giver)), gives.gold);
    }
}

/// The part of a character a deal changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Holding {
    pub bag: Vec<Item>,
    pub gold: u64,
}

/// What `a` and `b` hold once each has the other's offer in place of its own.
pub(crate) fn settle(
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
    let (a, b) = both.ok_or(DEAL_IMPOSSIBLE)?;
    Ok([a, b])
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
    let mut free = c.free_slots();
    for item in &gets.items {
        let slot = free.next()?;
        bag.push(Item { slot, ..*item });
    }
    let gold = c.gold.checked_add(gets.gold)?.checked_sub(gives.gold)?;
    Some(Holding { bag, gold })
}
