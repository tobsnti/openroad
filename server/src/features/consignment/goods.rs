//! The goods that lie with the merchant, and what time makes of them.

use std::collections::BTreeMap;

use packets::agent::consignment::{
    consignment_state, consignment_terms, ConsignedGood, ConsignmentChange, ConsignmentUpdate,
    FoundGood,
};
use packets::Packet;

use crate::clock::unix_now;
use crate::persist::Kept;
use crate::store::Item;
use crate::tick::{fires, STEPS_PER_SECOND};
use crate::world::{SessionId, World};

/// By their numbers, which grow.
pub(super) struct Goods(pub Kept<Good>);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Good {
    /// Each character of the account has the good.
    pub account: u32,
    /// The name of the character that left it.
    pub seller: String,
    pub ref_id: u32,
    pub pieces: u16,
    /// `None` once it is sold. Its slot says nothing here.
    pub item: Option<Item>,
    pub price: u64,
    pub deposit: u64,
    pub selling_fee: u64,
    /// Of [`consignment_state`].
    pub state: u8,
    /// When the state ends, in seconds since 1970.
    pub ends: u32,
}

impl Goods {
    /// What the account has here, the oldest first.
    pub fn of(&self, account: u32) -> impl Iterator<Item = (u32, &Good)> {
        let goods = self.0.iter();
        goods.filter(move |(_, good)| good.account == account)
    }
}

impl Good {
    pub fn entry(&self, id: u32) -> ConsignedGood {
        ConsignedGood {
            id,
            state: self.state,
            ref_id: self.ref_id,
            pieces: self.pieces.into(),
            price: self.price,
            deposit: self.deposit,
            selling_fee: self.selling_fee,
            ends: self.ends,
        }
    }

    /// As a search shows it.
    pub fn found(&self, id: u32) -> FoundGood {
        FoundGood {
            id,
            seller: self.seller.clone(),
            state: self.state,
            ref_id: self.ref_id,
            pieces: self.pieces.into(),
            price: self.price,
            ends: self.ends,
        }
    }

    pub fn change(&self, id: u32) -> ConsignmentChange {
        ConsignmentChange {
            id,
            ref_id: self.ref_id,
            state: self.state,
            ends: self.ends,
        }
    }
}

/// The time so many days from now. The original counts in the local time of its
/// server, this one in UTC.
pub(super) fn in_days(days: u32) -> u32 {
    now() + in_seconds(days)
}

pub(super) fn now() -> u32 {
    u32::try_from(unix_now()).expect("the year is below 2106")
}

fn in_seconds(days: u32) -> u32 {
    days * 24 * 60 * 60
}

/// Once a minute: what was not sold in time waits for its seller, and what waited
/// too long is gone. The players it belongs to are told. How often the original
/// looks is [U].
pub(super) fn run_out(world: &mut World) {
    if !fires(world.steps(), 60 * STEPS_PER_SECOND) {
        return;
    }
    let now = now();
    let goods = &mut world.state_mut::<Goods>().0;
    let over = goods.iter().filter(|(_, good)| good.ends <= now);
    let over: Vec<u32> = over.map(|(id, _)| id).collect();
    let mut news: BTreeMap<u32, Vec<ConsignmentChange>> = BTreeMap::new();
    for id in over {
        let good = goods.get_mut(id).expect("found above");
        if good.state == consignment_state::FOR_SALE {
            good.state = consignment_state::EXPIRED;
            good.ends += in_seconds(consignment_terms::DAYS_TO_FETCH);
        } else {
            good.state = consignment_state::GONE;
        }
        let (account, change) = (good.account, good.change(id));
        if good.state == consignment_state::GONE {
            goods.remove(id);
        }
        news.entry(account).or_default().push(change);
    }
    for (account, changes) in news {
        tell(world, account, changes);
    }
}

/// The player of the account, if a character of it is in the game, hears what
/// became of its goods.
pub(super) fn tell(world: &mut World, account: u32, goods: Vec<ConsignmentChange>) {
    if let Some(session) = playing(world, account) {
        let update = ConsignmentUpdate { goods };
        world.send(session, Packet::ConsignmentUpdate(update));
    }
}

/// The session of the account's player, if a character of it is in the game.
fn playing(world: &World, account: u32) -> Option<SessionId> {
    let mut players = world.players();
    let own = players.find(|(uid, _)| world.jid(*uid) == Some(account));
    Some(own?.1.session)
}
