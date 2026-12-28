//! Hero uses a ticket of the item mall, and the merchant has better terms for him until its
//! time is over.

use packets::agent::consignment::consignment_terms::COMMON;
use packets::agent::consignment::ConsignmentTicketEnd;
use packets::agent::prelude::ItemUseResponse;

use super::*;
use crate::features::consignment::goods::now;
use crate::features::consignment::ticket::{terms, Ticket, Tickets};

/// `ITEM_MALL_OPEN_MARKET_TICKET` as the user's itemdata has it, and one of another kind.
const TICKET: u32 = 35582;
const OTHER_KIND: u32 = 35583;
/// For how many seconds one runs.
const RUNS: u32 = 28 * 24 * 60 * 60;

/// Where Hero has two tickets of the one kind, and one of the other.
const TWO: u8 = 18;
const OTHER: u8 = 19;

fn ticket_data() -> RefData {
    let kind = [(9, "3"), (10, "3"), (11, "13"), (12, "19")];
    let gives = [(118, "2419200"), (120, "30"), (122, "345600"), (124, "1")];
    let tickets = [TICKET, OTHER_KIND].map(|ref_id| {
        let id = ref_id.to_string();
        row(161, &[&[(1, &*id)][..], &kind, &gives].concat())
    });
    let mut refdata = refdata();
    refdata.add_items(&tickets.join("\n")).unwrap();
    refdata
}

/// Hero with his tickets, of which he can use none while he deals with the merchant.
fn with_tickets() -> (World, SessionId, u32) {
    let mut hero = hero();
    let tickets = [item(TWO, TICKET, 2), item(OTHER, OTHER_KIND, 1)];
    hero.bag.extend(tickets);
    let (world, cast) = shard(ticket_data(), |_| {}, vec![hero]);
    let (session, uid) = cast[0];
    (world, session, uid)
}

fn use_ticket(world: &mut World, session: SessionId, slot: u8) -> Vec<Frame> {
    frames(world, session);
    world.receive(session, 0x704C, vec![slot, 0xEC, 0x9E].into());
    frames(world, session)
}

/// What `sent` says of the ticket: the opcode, and for how many seconds it runs.
fn told(sent: &[Frame]) -> (u16, u32) {
    let of_tickets = |frame: &&Frame| (0x3530..=0x3531).contains(&frame.0);
    let mut sent = sent.iter().filter(of_tickets);
    let (opcode, body) = sent.next().expect("something of a ticket");
    assert_eq!((sent.next(), &body[..4]), (None, &TICKET.to_le_bytes()[..]));
    (*opcode, u32::from_le_bytes(body[4..].try_into().unwrap()))
}

/// 40 goods in place of 10, for 7 days in place of 3, and 1 % in place of 3. With the
/// end of the ticket a good keeps what it was given.
#[test]
fn a_ticket_betters_the_terms_of_the_merchant() {
    let (mut world, session, uid) = with_tickets();
    assert_eq!(terms(&world, uid), COMMON);
    let sent = use_ticket(&mut world, session, TWO);
    assert_eq!(told(&sent), (0x3530, RUNS));

    talk(&mut world, session);
    for id in 101..139 {
        is_there(&mut world, id, blade(id, 1, consignment_state::SOLD));
    }
    let answer = ask(&mut world, session, two_goods());
    assert_eq!(opcodes(&answer), [0x304E, 0xB508]);
    let given = |world: &World| -> Vec<(u64, u32)> {
        let goods = world.state::<Goods>().of(1);
        let new = goods.filter(|(_, good)| good.state == consignment_state::FOR_SALE);
        new.map(|(_, good)| (good.selling_fee, good.ends)).collect()
    };
    let before = given(&world);
    assert_eq!(before.len(), 2);
    for (fee, ends) in &before {
        assert!(*fee == 10_000 && in_days(7) - ends < 60, "{fee} {ends}");
    }
    let offers = vec![offer(17, BOLTS, 19)];
    let one_more = ConsignmentRegisterRequest { offers };
    let refusal = ConsignmentRegisterResponse::Refused { code: 0x7017 };
    let answer = ask(&mut world, session, one_more);
    assert_eq!(answer, [wire(refusal)]);

    let over = Ticket {
        ref_id: TICKET,
        ends: now(),
    };
    let hero = hero_of(&world, uid).id;
    world.state_mut::<Tickets>().0.insert(hero, over);
    steps(&mut world, STEPS_PER_SECOND);
    let mut sent = frames(&mut world, session);
    sent.retain(|(opcode, _)| *opcode == 0x3532);
    assert_eq!(sent, [wire(ConsignmentTicketEnd { ref_id: TICKET })]);
    assert_eq!((terms(&world, uid), given(&world)), (COMMON, before));
}

/// A second ticket adds its time to the first, one of another kind has to wait. The time
/// passes on a later server too.
#[test]
fn a_ticket_runs_until_its_time_is_over() {
    let (mut world, session, _) = with_tickets();
    use_ticket(&mut world, session, TWO);
    let (opcode, seconds_left) = told(&use_ticket(&mut world, session, TWO));
    assert!(opcode == 0x3531 && 2 * RUNS - seconds_left < 60);
    let code = 0x1894;
    let answer = use_ticket(&mut world, session, OTHER);
    assert_eq!(answer, [wire(ItemUseResponse::Error { code })]);

    let mut world = on_store(world.take_store(), ticket_data(), |_| {});
    let (session, _) = enter(&mut world, "Hero");
    let (opcode, seconds_left) = told(&frames(&mut world, session));
    assert!(opcode == 0x3530 && 2 * RUNS - seconds_left < 60);
}
