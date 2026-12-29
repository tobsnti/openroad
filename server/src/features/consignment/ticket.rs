//! The ticket of the item mall: the merchant takes more goods of who used one, offers them
//! for longer and keeps less of the price. Its time passes in the game and out of it, and a
//! second one adds its own [F OpenVSRO, e404152d5].
//!
//! With the end of a ticket the original takes 30 s from the time of each good for sale: it
//! reads the wrong one of the item's numbers. Here a good keeps the time it was given.

use packets::agent::consignment::consignment_terms::{Terms, COMMON};
use packets::agent::consignment::{
    ConsignmentTicketEnd, ConsignmentTicketExtend, ConsignmentTicketStart,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::goods::now;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_tickets.sql")];
    r.persist::<Tickets>("consignment_tickets", steps);
    r.item_use((3, 3, 13, 19), may_use, used);
    r.on_enter(resume);
    r.timer(Stage::Timers, run_out);
    r.on_erase(|world, character| {
        world.state_mut::<Tickets>().0.remove(character.id);
    });
}

/// "Cannot be used", for one whose terms the itemdata does not have.
const UNKNOWN: u16 = 0x183E;
/// A ticket of another kind runs.
const OTHER_ONE: u16 = 0x1894;

/// The tickets that run, by the ids of their characters in the store.
pub(super) struct Tickets(pub Kept<Ticket>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ticket {
    pub ref_id: u32,
    /// In seconds since 1970.
    pub ends: u32,
}

/// For how many seconds the ticket `ref_id` runs, and the terms it gives.
fn ticket(world: &World, ref_id: u32) -> Option<(u32, Terms)> {
    let row = world.refdata().item(ref_id);
    row.and_then(ItemDataRow::consignment_ticket)
}

/// The terms on which the merchant takes goods of the character `uid` now.
pub(super) fn terms(world: &World, uid: u32) -> Terms {
    let running = running(world, uid).and_then(|running| ticket(world, running.ref_id));
    running.map_or(COMMON, |(_, terms)| terms)
}

fn running(world: &World, uid: u32) -> Option<Ticket> {
    let character = world.player(uid)?.character.id;
    let ticket = world.state::<Tickets>().0.get(character)?;
    (ticket.ends > now()).then_some(*ticket)
}

fn may_use(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    ticket(world, ref_id).ok_or(UNKNOWN)?;
    let other = running(world, uid).is_some_and(|running| running.ref_id != ref_id);
    (!other).then_some(()).ok_or(OTHER_ONE)
}

fn used(world: &mut World, uid: u32, ref_id: u32) {
    let (lasts, _) = ticket(world, ref_id).expect("it was asked whether it is one");
    let before = running(world, uid);
    let now = now();
    let ends = before.map_or(now, |running| running.ends);
    let ends = ends.saturating_add(lasts);
    let player = world.player(uid).expect("who uses an item is a player");
    let (session, character) = (player.session, player.character.id);
    let tickets = &mut world.state_mut::<Tickets>().0;
    tickets.insert(character, Ticket { ref_id, ends });
    let seconds_left = ends - now;
    let told = match before {
        None => Packet::ConsignmentTicketStart(ConsignmentTicketStart {
            ref_id,
            seconds_left,
        }),
        Some(_) => Packet::ConsignmentTicketExtend(ConsignmentTicketExtend {
            ref_id,
            seconds_left,
        }),
    };
    world.send(session, told);
}

/// The character `uid` came into the game, where its client knows of no ticket yet.
fn resume(world: &mut World, uid: u32) {
    let session = world.session_of(uid);
    if let Some((session, ticket)) = session.zip(running(world, uid)) {
        let told = ConsignmentTicketStart {
            ref_id: ticket.ref_id,
            seconds_left: ticket.ends - now(),
        };
        world.send(session, Packet::ConsignmentTicketStart(told));
    }
}

/// Once a second: the tickets whose time is over are gone, and their characters in the game
/// are told.
fn run_out(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let now = now();
    let tickets = world.state::<Tickets>().0.iter();
    let over = tickets.filter(|(_, ticket)| ticket.ends <= now);
    let over: Vec<(u32, u32)> = over.map(|(id, ticket)| (id, ticket.ref_id)).collect();
    for (character, ref_id) in over {
        world.state_mut::<Tickets>().0.remove(character);
        let its = world
            .players()
            .find(|(_, player)| player.character.id == character)
            .map(|(_, player)| player.session);
        if let Some(session) = its {
            let told = ConsignmentTicketEnd { ref_id };
            world.send(session, Packet::ConsignmentTicketEnd(told));
        }
    }
}
