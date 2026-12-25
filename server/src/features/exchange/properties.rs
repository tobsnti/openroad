//! What holds for every trade, whatever the clients send and whenever one of
//! them goes: no item and no gold is made or lost, and what changes hands is
//! what both windows showed.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use bytes::Bytes;
use packets::agent::character_data::{InventoryItem, ItemTypeData};
use packets::agent::exchange::ExchangeItemsUpdate;
use proptest::collection::{btree_map, vec};
use proptest::prelude::*;
use proptest::sample::subsequence;
use proptest::test_runner::{Config, RngSeed, TestRunner};

use crate::features::combat::api::kill;
use crate::features::inventory::api::{settle, Offer, DEAL_IMPOSSIBLE, NOTHING_OFFERED};
use crate::features::testing::scene::{item, itemdata, BLADE, BOLTS, POTION, TRADE_GOOD};
use crate::features::testing::{character, enter, frames, item_log, shard, steps, teleport};
use crate::persist::rows::{Row, Value};
use crate::store::{Character, Item, BAG_START};
use crate::world::{SessionId, World};

/// Runs `test` on 1000 inputs, the same ones each time.
fn holds<S: Strategy>(input: S, test: impl Fn(S::Value) -> Result<(), TestCaseError>) {
    let config = Config {
        cases: 1000,
        rng_seed: RngSeed::Fixed(2018),
        failure_persistence: None,
        ..Config::default()
    };
    if let Err(e) = TestRunner::new(config).run(&input, test) {
        panic!("{e}");
    }
}

fn bag() -> impl Strategy<Value = Vec<Item>> {
    let held = prop_oneof![
        (1..4u16).prop_map(|count| (POTION, count)),
        (1..4u16).prop_map(|count| (BOLTS, count)),
        Just((BLADE, 1)),
        Just((TRADE_GOOD, 1)),
    ];
    let slots = btree_map(BAG_START..BAG_START + 8, held, 0..8);
    let items = |(slot, (ref_id, count))| item(slot, ref_id, count);
    slots.prop_map(move |slots| slots.into_iter().map(items).collect())
}

/// A character with room for up to ten items.
fn trader(name: &'static str) -> impl Strategy<Value = Character> {
    let size = BAG_START + 8..BAG_START + 11;
    (bag(), 0..300u64, size).prop_map(move |(bag, gold, inventory_size)| Character {
        bag,
        gold,
        inventory_size,
        ..character(name, 969.0, 1419.0)
    })
}

/// A trader and what it offers: items of its bag in any order, one of them now
/// and then not as they lie there, and gold it may not have.
fn offering() -> impl Strategy<Value = (Character, Offer)> {
    trader("Ada").prop_flat_map(|character| {
        let count = 0..=character.bag.len();
        let items = subsequence(character.bag.clone(), count).prop_shuffle();
        let changed = prop::option::weighted(0.1, any::<prop::sample::Index>());
        (Just(character), items, changed, 0..300u64).prop_map(
            |(character, mut items, changed, gold)| {
                if let Some(at) = changed.filter(|_| !items.is_empty()) {
                    at.get_mut(&mut items).count += 1;
                }
                (character, Offer { items, gold })
            },
        )
    })
}

/// Ref and count of items, whatever slots they lie in.
fn kinds<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<(u32, u16)> {
    let mut kinds: Vec<_> = items.into_iter().map(|i| (i.ref_id, i.count)).collect();
    kinds.sort_unstable();
    kinds
}

/// A deal is refused only for a reason. Otherwise the gold and the items of
/// both together stay the same, what a trader keeps stays where it lies, and
/// what it gets lies in the first slots that were free, in the offer's order.
#[test]
fn a_deal_moves_the_offers_and_nothing_else() {
    let settled = Cell::new(0);
    holds((offering(), offering()), |((a, from_a), (b, from_b))| {
        let sides = [(&a, &from_a, &from_b), (&b, &from_b, &from_a)];
        let after = match settle((&a, &from_a), (&b, &from_b)) {
            Ok(after) => after,
            Err(NOTHING_OFFERED) => {
                prop_assert_eq!((from_a, from_b), (Offer::default(), Offer::default()));
                return Ok(());
            }
            Err(code) => {
                prop_assert_eq!(code, DEAL_IMPOSSIBLE);
                let possible = sides.iter().all(|(c, gives, gets)| {
                    let free = usize::from(c.inventory_size - BAG_START) - c.bag.len();
                    gives.items.iter().all(|item| c.bag.contains(item))
                        && gets.items.len() <= free
                        && gives.gold <= c.gold + gets.gold
                });
                prop_assert!(!possible);
                return Ok(());
            }
        };
        settled.set(settled.get() + 1);
        prop_assert_eq!(after[0].gold + after[1].gold, a.gold + b.gold);
        let both = |bags: [&Vec<Item>; 2]| kinds(bags.into_iter().flatten());
        prop_assert_eq!(both([&after[0].bag, &after[1].bag]), both([&a.bag, &b.bag]));
        for ((c, gives, gets), after) in sides.into_iter().zip(&after) {
            prop_assert_eq!(after.gold + gives.gold, c.gold + gets.gold);
            let (kept, got): (Vec<Item>, Vec<Item>) =
                after.bag.iter().partition(|item| c.bag.contains(item));
            let stays = |item: &&Item| !gives.items.contains(item);
            prop_assert_eq!(
                kept,
                c.bag.iter().filter(stays).copied().collect::<Vec<_>>()
            );
            let taken = |slot: &u8| c.bag.iter().any(|item| item.slot == *slot);
            let free = (BAG_START..c.inventory_size).filter(|slot| !taken(slot));
            let landed = free.zip(&gets.items).map(|(slot, i)| Item { slot, ..*i });
            prop_assert_eq!(got, landed.collect::<Vec<_>>());
        }
        Ok(())
    });
    assert!(settled.get() > 300, "{} deals settled", settled.get());
}

/// What a client does.
#[derive(Clone, Debug)]
enum Act {
    /// What brings the trade on, as far as the client knows: it says yes, locks
    /// once it offers something or the other has locked, or agrees. Without a
    /// trade it asks this one.
    GoOn(usize),
    /// Changes its offer, unless it has locked it.
    Stage(Vec<u8>),
    /// Sends this, whatever it knows.
    Send(u16, Vec<u8>),
    Teleport,
    Die,
    Disconnect,
    LogOut,
    Wait(u64),
}

const TRADERS: usize = 3;

/// Who does what. Two of the three clients do the most, mostly with each other.
fn act() -> impl Strategy<Value = (usize, Act)> {
    let gold = prop_oneof![4 => 0..200u64, 1 => any::<u64>()];
    let gold = gold.prop_map(|gold| [&[13][..], &gold.to_le_bytes()].concat());
    let staging = prop_oneof![
        4 => (12..21u8).prop_map(|slot| vec![4, slot]),
        1 => (0..3u8).prop_map(|number| vec![5, number]),
        2 => gold,
    ]
    .boxed();
    let act = prop_oneof![
        80 => Just(Act::GoOn(1)),
        10 => (0..TRADERS).prop_map(Act::GoOn),
        40 => staging.clone().prop_map(Act::Stage),
        2 => staging.prop_map(|body| Act::Send(0x7034, body)),
        2 => (0x7082..=0x7084u16).prop_map(|opcode| Act::Send(opcode, Vec::new())),
        1 => vec(any::<u8>(), 2).prop_map(|body| Act::Send(0x3080, body)),
        1 => Just(Act::Teleport),
        1 => Just(Act::Die),
        1 => Just(Act::Disconnect),
        1 => Just(Act::LogOut),
        1 => (1..1000u64).prop_map(Act::Wait),
    ];
    (prop_oneof![8 => Just(0), 8 => Just(1), 1 => Just(2)], act)
}

/// A client, and what it knows of its trade.
struct Client {
    session: SessionId,
    uid: u32,
    seen: Seen,
}

/// What a client knows of its trade from the frames it got.
#[derive(Default)]
struct Seen {
    /// It asked, and waits for the answer.
    asks: bool,
    asked: bool,
    open: bool,
    locked: bool,
    partner_locked: bool,
    gives: Offer,
    gets: Offer,
}

impl Client {
    fn new((session, uid): (SessionId, u32)) -> Client {
        let seen = Seen::default();
        Client { session, uid, seen }
    }

    /// The frame that brings its trade on, `None` while it waits for others.
    fn next(&mut self, other: u32) -> Option<(u16, Vec<u8>)> {
        match self.seen {
            Seen { asked: true, .. } => Some((0x3080, vec![1, 1])),
            Seen { asks: true, .. } => None,
            Seen { open: false, .. } => {
                self.seen.asks = true;
                Some((0x7081, other.to_le_bytes().to_vec()))
            }
            Seen { locked: false, .. } => {
                let ready = self.seen.partner_locked || self.seen.gives != Offer::default();
                ready.then(|| (0x7082, Vec::new()))
            }
            _ => self.seen.partner_locked.then(|| (0x7083, Vec::new())),
        }
    }

    /// Takes in what it was sent: the opcodes, and the trade it completed.
    fn read(&mut self, world: &mut World) -> (Vec<u16>, Option<(Offer, Offer)>) {
        let (mut opcodes, mut completed) = (Vec::new(), None);
        for (opcode, body) in frames(world, self.session) {
            let (seen, classes) = (&mut self.seen, world.refdata().items());
            match (opcode, &body[..]) {
                (0x3080, [1, ..]) => seen.asked = true,
                (0xB081, [2, ..]) => seen.asks = false,
                (0xB081, [1, ..]) | (0x3085, _) => {
                    *seen = Seen {
                        open: true,
                        ..Seen::default()
                    }
                }
                (0x308C, _) => {
                    let list = ExchangeItemsUpdate::try_from(Bytes::from(body)).unwrap();
                    if list.player_unique_id == self.uid {
                        let own = list.own_items(classes).unwrap().into_iter();
                        let own = own.map(|staged| held(staged.bag_slot, &staged.item));
                        seen.gives.items = own.collect();
                    } else {
                        let items = list.items(classes).unwrap();
                        seen.gets.items = items.iter().map(|i| held(i.slot, i)).collect();
                    }
                }
                (0x3089, [2, gold @ ..]) => seen.gets.gold = number(gold),
                (0xB034, [1, 13, gold @ ..]) => seen.gives.gold = number(gold),
                (0xB082, [1]) => seen.locked = true,
                (0x3086, _) => seen.partner_locked = true,
                (0x3087, _) => {
                    let done = std::mem::take(seen);
                    completed = Some((done.gives, done.gets));
                }
                (0x3088, _) => *seen = Seen::default(),
                _ => {}
            }
            opcodes.push(opcode);
        }
        (opcodes, completed)
    }
}

fn number(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().expect("eight bytes"))
}

fn held(slot: u8, shown: &InventoryItem) -> Item {
    let count = match shown.data {
        ItemTypeData::Expendable { stack_count, .. } => stack_count,
        _ => 1,
    };
    item(slot, shown.ref_id, count)
}

/// Three clients do 100 things in any order. After each, all gold and all items
/// are there once, each item under its serial number; a bag and its gold are as
/// before, or, for whom the trade completed, as its window showed it. Every
/// request of a trade is answered. In the end the item log has what the trades
/// moved, and nothing else.
#[test]
fn trades_make_and_lose_nothing_whatever_the_clients_do() {
    let cast = ["Ada", "Bela", "Cleo"].map(|name| character(name, 969.0, 1419.0));
    let (world, entered) = shard(itemdata(), |_| {}, cast.to_vec());
    let clients: Vec<Client> = entered.into_iter().map(Client::new).collect();
    let table = RefCell::new((world, clients, Vec::new()));
    let (completed, called_off) = (Cell::new(0), Cell::new(0));
    let start = (trader("Ada"), trader("Bela"), trader("Cleo"));
    holds((start, vec(act(), 100)), |((ada, bela, cleo), acts)| {
        let (world, clients, moved) = &mut *table.borrow_mut();
        for client in clients.iter() {
            world.receive(client.session, 0x7084, Bytes::new());
        }
        world.act(|world| {
            for (client, start) in clients.iter().zip([ada, bela, cleo]) {
                let c = &mut world.player_mut(client.uid).unwrap().character;
                (c.bag, c.gold, c.inventory_size) = (start.bag, start.gold, start.inventory_size);
            }
        });
        for client in clients.iter_mut() {
            frames(world, client.session);
            client.seen = Seen::default();
        }
        for (who, act) in acts {
            let before = characters(world, clients);
            let other = |other: usize| clients[other].uid;
            let request = match &act {
                Act::GoOn(to) => {
                    let to = other(*to);
                    clients[who].next(to)
                }
                Act::Stage(body) if !clients[who].seen.locked => Some((0x7034, body.clone())),
                Act::Send(opcode, body) => Some((*opcode, body.clone())),
                Act::LogOut => Some((0x7005, vec![1])),
                _ => None,
            };
            let (session, uid) = (clients[who].session, clients[who].uid);
            if let Some((opcode, body)) = &request {
                world.receive(session, *opcode, Bytes::copy_from_slice(body));
            }
            match act {
                Act::Teleport => clients[who].uid = teleport(world, session, 969.0, 1419.0),
                Act::Die => assert!(kill(world, uid)),
                Act::LogOut => world.receive(session, 0x7006, Bytes::new()),
                Act::Wait(n) => steps(world, n),
                _ => {}
            }
            if matches!(act, Act::Die | Act::Disconnect) {
                world.disconnect(session);
                clients[who] = Client::new(enter(world, &before[who].name));
            }
            let read = clients.iter_mut().map(|client| client.read(world));
            let read: Vec<_> = read.collect();
            let after = characters(world, clients);
            let gold = |all: &[Character]| all.iter().map(|c| c.gold).sum::<u64>();
            prop_assert_eq!(gold(&after), gold(&before));
            let items = |all: &[Character]| numbered(all.iter().flat_map(|c| &c.bag));
            let held = items(&after);
            prop_assert!(held.windows(2).all(|two| two[0].0 < two[1].0));
            prop_assert_eq!(held, items(&before));
            for ((before, after), (_, trade)) in before.iter().zip(&after).zip(&read) {
                let (bag, gold) = match trade {
                    Some((gives, gets)) => traded(before, gives, gets),
                    None => (by_slot(&before.bag), before.gold),
                };
                prop_assert_eq!(by_slot(&after.bag), bag);
                prop_assert_eq!(after.gold, gold);
                prop_assert_eq!(after.bag.len(), by_slot(&after.bag).len());
            }
            let traders = before.iter().zip(&read);
            let traders = traders.filter_map(|(c, (_, trade))| Some((c, &trade.as_ref()?.0)));
            if let [(a, from_a), (b, from_b)] = traders.collect::<Vec<_>>()[..] {
                moved.extend(lines(a, b, from_a));
                moved.extend(lines(b, a, from_b));
            }
            if let Some((opcode @ (0x7034 | 0x7082..=0x7084), _)) = request {
                let answers = read[who].0.iter().filter(|op| **op == opcode + 0x4000);
                prop_assert_eq!(answers.count(), 1);
            }
            let told = |opcode| read.iter().filter(|(ops, _)| ops.contains(&opcode)).count();
            prop_assert!(matches!(told(0x3087), 0 | 2));
            completed.set(completed.get() + told(0x3087) / 2);
            called_off.set(called_off.get() + told(0x3088).min(1));
        }
        Ok(())
    });
    let (completed, called_off) = (completed.get(), called_off.get());
    assert!(
        completed > 1000 && called_off > 1000,
        "{completed} trades completed, {called_off} called off"
    );
    let (world, _, mut moved) = table.into_inner();
    let mut log = item_log(world);
    log.sort_unstable();
    moved.sort_unstable();
    let differ = log.iter().zip(&moved).find(|(line, moved)| line != moved);
    assert_eq!((log.len(), differ), (moved.len(), None));
}

/// The lines of the item log for what `giver` gave to `taker`, as
/// [`item_log`] has them: one for each of the two.
fn lines(giver: &Character, taker: &Character, gives: &Offer) -> Vec<Row> {
    let line = |operation: u64, whose: &Character, other: &Character, what: [u64; 3]| {
        let whose = [operation, whose.id.into(), other.id.into()];
        whose.into_iter().chain(what).map(Value::from).collect()
    };
    let items = gives.items.iter().map(|shown| {
        let item = giver.bag.iter().find(|item| item.slot == shown.slot);
        let item = item.expect("it was offered");
        (57, [item.serial, item.ref_id.into(), item.count.into()])
    });
    let gold = (gives.gold > 0).then_some((59, [0, 0, gives.gold]));
    let lines = items.chain(gold).flat_map(|(operation, what)| {
        [
            line(operation, giver, taker, what),
            line(operation + 1, taker, giver, what),
        ]
    });
    lines.collect()
}

/// Serial number, ref and count of items, by the number.
fn numbered<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<(u64, u32, u16)> {
    let items = items.into_iter();
    let mut numbered: Vec<_> = items.map(|i| (i.serial, i.ref_id, i.count)).collect();
    numbered.sort_unstable();
    numbered
}

fn characters(world: &World, clients: &[Client]) -> Vec<Character> {
    let character = |client: &Client| world.player(client.uid).unwrap().character.clone();
    clients.iter().map(character).collect()
}

fn by_slot(bag: &[Item]) -> BTreeMap<u8, (u32, u16)> {
    bag.iter().map(|i| (i.slot, (i.ref_id, i.count))).collect()
}

/// What `c` holds after a trade, by what its window showed: what it gives is
/// gone, and what it gets fills the slots that were free.
fn traded(c: &Character, gives: &Offer, gets: &Offer) -> (BTreeMap<u8, (u32, u16)>, u64) {
    let mut bag = by_slot(&c.bag);
    let free: Vec<u8> = (BAG_START..)
        .filter(|slot| !bag.contains_key(slot))
        .take(12)
        .collect();
    bag.retain(|slot, _| gives.items.iter().all(|item| item.slot != *slot));
    let got = free.iter().zip(&gets.items);
    bag.extend(got.map(|(slot, item)| (*slot, (item.ref_id, item.count))));
    (bag, c.gold + gets.gold - gives.gold)
}
