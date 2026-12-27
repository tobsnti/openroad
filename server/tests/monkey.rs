//! Four clients that send whatever comes to mind to a server with all its
//! modules. A panic of the world ends the server for everybody
//! ([`server::runtime::end_on_panic`]), and so does a store that is given an
//! item twice, so no request may lead to either, however little sense it makes.
//!
//! Idea: a body is a row of fields, and most fields are numbers that mean
//! something here: the uid of who is near, a slot of the bag, a small count.
//! The rows that read as a request of their opcode are kept ([`Monkey::learn`])
//! and sent again with other values, so most requests reach their handler.
//!
//! A failure prints the last requests. If the store ends the process, run it
//! alone with `--nocapture` and `MONKEY_SHOWS=1`, which prints each as it is sent.

mod common;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use common::{character_row, item_row, level_10};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::judge::{decode_exact, Verdict};
use packets::Packet;
use server::refdata::RefData;
use server::store::{Character, Item, MemoryStore, Position, Store, BAG_START};
use server::world::{Event, Phase, Reason, SessionId, World};

const NAMES: [&str; 4] = ["Ada", "Ben", "Cid", "Dot"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Byte,
    Word,
    Long,
    Huge,
    /// With its length in front of it.
    Text,
}

const FIELDS: [Field; 5] = [
    Field::Byte,
    Field::Word,
    Field::Long,
    Field::Huge,
    Field::Text,
];

struct Monkey {
    chance: fastrand::Rng,
    world: World,
    store: Arc<MemoryStore>,
    sessions: Vec<SessionId>,
    /// The rows of fields that read as a request, by its opcode.
    forms: BTreeMap<u16, Vec<Vec<Field>>>,
    /// Refs of items and skills.
    refs: Vec<u32>,
    /// How often a request of an opcode reached its handler.
    handled: BTreeMap<u16, u32>,
    sent: VecDeque<String>,
}

impl Drop for Monkey {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let sent = self.sent.make_contiguous().join("\n");
            eprintln!("the last requests, after {:?}:\n{sent}", self.handled);
        }
    }
}

impl Monkey {
    fn new(seed: u64, refdata: RefData, refs: Vec<u32>, cast: Vec<Character>) -> Monkey {
        let mut store = MemoryStore::default();
        for character in cast {
            store.add_account(&character.name.clone(), "", vec![character]);
        }
        let store = Arc::new(store);
        let world = World::seeded(store.clone(), refdata, seed);
        let mut monkey = Monkey {
            chance: fastrand::Rng::with_seed(seed),
            world,
            store,
            sessions: Vec::new(),
            forms: BTreeMap::new(),
            refs,
            handled: BTreeMap::new(),
            sent: VecDeque::new(),
        };
        for name in NAMES {
            let session = monkey.enter(name);
            monkey.sessions.push(session);
        }
        monkey.learn();
        monkey
    }

    /// The character `name` comes into the game, if there still is one.
    fn enter(&mut self, name: &str) -> SessionId {
        let account = self.store.account(name).unwrap().expect("seeded").0;
        let session = self.world.connect();
        let Some(token) = self.world.admit(account, name) else {
            return session;
        };
        let login = Packet::AgentLoginRequest(AgentLoginRequest {
            token,
            username: name.to_owned(),
            password: String::new(),
            content_id: 22,
            mac_address: [0; 6],
        });
        let join = Packet::CharacterJoinRequest(CharacterJoinRequest {
            character_name: name.to_owned(),
        });
        let (opcode, body) = login.into_serialize();
        self.world.receive(session, opcode, body);
        self.world
            .receive(session, 0x7007, Bytes::from_static(&[0x02]));
        let (opcode, body) = join.into_serialize();
        self.world.receive(session, opcode, body);
        self.world.receive(session, 0x3012, Bytes::new());
        session
    }

    /// Finds rows of fields that read as a request, for every opcode there is.
    fn learn(&mut self) {
        for opcode in 0x2000..0x8000 {
            if matches!(decode_exact(opcode, &[]), Err(Verdict::Unwired)) {
                continue;
            }
            let mut forms = BTreeSet::new();
            for _ in 0..600 {
                let fields = self.chance.usize(0..8);
                let form: Vec<Field> = (0..fields)
                    .map(|_| FIELDS[self.chance.usize(0..FIELDS.len())])
                    .collect();
                if decode_exact(opcode, &self.body(&form)).is_ok() {
                    forms.insert(form);
                }
            }
            self.forms.insert(opcode, forms.into_iter().collect());
        }
    }

    fn body(&mut self, form: &[Field]) -> Vec<u8> {
        let mut body = Vec::new();
        for field in form {
            self.write(*field, &mut body);
        }
        body
    }

    fn write(&mut self, field: Field, body: &mut Vec<u8>) {
        let way = self.chance.u8(0..16);
        match field {
            Field::Byte => body.push(match way {
                0..=9 => self.chance.u8(0..8),
                10..=13 => self.chance.u8(8..48),
                _ => self.chance.u8(..),
            }),
            Field::Word => body.extend(match way {
                0..=9 => self.chance.u16(0..20).to_le_bytes(),
                10 => 25000_u16.to_le_bytes(),
                _ => self.chance.u16(..).to_le_bytes(),
            }),
            Field::Long => body.extend(match way {
                0..=8 => self.somebody().to_le_bytes(),
                9..=11 => self.refs[self.chance.usize(0..self.refs.len())].to_le_bytes(),
                12 | 13 => self.chance.u32(0..20).to_le_bytes(),
                14 => self.chance.u32(..).to_le_bytes(),
                _ => u32::MAX.to_le_bytes(),
            }),
            Field::Huge => body.extend(match way {
                0..=9 => self.chance.u64(0..2_000).to_le_bytes(),
                10..=13 => self.chance.u64(..).to_le_bytes(),
                _ => u64::MAX.to_le_bytes(),
            }),
            Field::Text => {
                let text = match way {
                    0..=7 => NAMES[usize::from(way) % NAMES.len()].as_bytes().to_vec(),
                    8..=13 => (0..way).map(|_| self.chance.alphabetic() as u8).collect(),
                    _ => (0..self.chance.usize(0..300))
                        .map(|_| self.chance.u8(..))
                        .collect(),
                };
                body.extend((text.len() as u16).to_le_bytes());
                body.extend(text);
            }
        }
    }

    /// The uid of anybody or anything in the world.
    fn somebody(&mut self) -> u32 {
        let players = self.world.players().map(|(uid, _)| uid);
        let items = self.world.ground_items().map(|(uid, _)| uid);
        let near: Vec<u32> = players.chain(items).collect();
        let others: Vec<u32> = match self.chance.bool() {
            true => self.world.monsters().map(|(uid, _)| uid).take(40).collect(),
            false => self.world.npcs().map(|(uid, _)| uid).take(400).collect(),
        };
        let from = match self.chance.bool() && !others.is_empty() {
            true => others,
            false => near,
        };
        match from.is_empty() {
            true => 0,
            false => from[self.chance.usize(0..from.len())],
        }
    }

    /// A request of `opcode`, which now and then is none.
    fn request(&mut self, opcode: u16) -> Vec<u8> {
        let forms = self.forms[&opcode].clone();
        if forms.is_empty() || self.chance.u8(0..20) == 0 {
            return (0..self.chance.usize(0..24))
                .map(|_| self.chance.u8(..))
                .collect();
        }
        let mut body = Vec::new();
        for _ in 0..12 {
            let form = &forms[self.chance.usize(0..forms.len())];
            body = self.body(form);
            if decode_exact(opcode, &body).is_ok() {
                break;
            }
        }
        body
    }

    /// One of the clients sends something, and the world goes on, mostly for
    /// no time or a step, now and then for seconds.
    fn act(&mut self, opcode: u16) {
        let who = self.chance.usize(0..NAMES.len());
        let session = self.sessions[who];
        let phase = self.world.phase(session);
        let gone = !matches!(phase, Some(Phase::Game { .. }));
        if self.chance.u16(..) < if gone { 2_000 } else { 60 } {
            self.note(format!("{} comes anew", NAMES[who]));
            self.world.disconnect(session);
            self.sessions[who] = self.enter(NAMES[who]);
        }
        let session = self.sessions[who];
        let body = self.request(opcode);
        let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
        self.note(format!("{} {opcode:#06x} {hex}", NAMES[who]));
        self.world.receive(session, opcode, Bytes::from(body));
        for event in self.world.take_events() {
            let Event::Rejected { reason, .. } = event else {
                continue;
            };
            if reason != Reason::Forbidden {
                *self.handled.entry(opcode).or_default() += 0;
                return self.go_on();
            }
        }
        *self.handled.entry(opcode).or_default() += 1;
        self.go_on();
    }

    fn go_on(&mut self) {
        let steps = match self.chance.u8(..) {
            0..=180 => 0,
            181..=250 => 1,
            _ => 90,
        };
        for _ in 0..steps {
            self.world.step();
        }
        for session in self.sessions.clone() {
            self.world.take_frames(session);
        }
    }

    fn note(&mut self, line: String) {
        if std::env::var_os("MONKEY_SHOWS").is_some() {
            eprintln!("{line}");
        }
        self.sent.push_back(line);
        if self.sent.len() > 30 {
            self.sent.pop_front();
        }
    }

    /// `requests` requests, of every opcode as often. Those that never reached
    /// a handler.
    fn run(&mut self, requests: usize) -> Vec<u16> {
        let opcodes: Vec<u16> = self.forms.keys().copied().collect();
        for _ in 0..requests {
            let opcode = opcodes[self.chance.usize(0..opcodes.len())];
            self.act(opcode);
        }
        let never = self.handled.iter().filter(|(_, times)| **times == 0);
        never.map(|(opcode, _)| *opcode).collect()
    }
}

/// A character with gold and `items` in its bag.
fn rich(name: &str, position: Position, items: &[(u32, u16)]) -> Character {
    let slots = BAG_START..;
    let bag = slots.zip(items);
    Character {
        position,
        gold: 5_000_000,
        bag: bag
            .map(|(slot, (ref_id, count))| Item::new(slot, *ref_id, *count))
            .collect(),
        ..level_10(name)
    }
}

/// Four characters with a few items among a few monsters.
#[test]
fn no_request_ends_a_small_world() {
    let mut refdata = common::refdata_with_items();
    let mut monster: Vec<String> = character_row(1933, 8.0, 22.0)
        .split('\t')
        .map(str::to_owned)
        .collect();
    for (column, value) in [(10, "2"), (11, "1"), (12, "1"), (57, "1"), (59, "54")] {
        monster[column] = value.to_owned();
    }
    refdata.add_characters(&monster.join("\t")).unwrap();
    let bolts = item_row(0x288F, "ITEM_ETC_AMMO_BOLT_01", [3, 3, 4, 2], (0, 0));
    refdata.add_items(&bolts).unwrap();
    let here = level_10("").position;
    let held = [(3632, 1), (3637, 1), (4, 20), (0x288F, 200), (4, 3)];
    let cast = NAMES.map(|name| rich(name, here, &held));
    let refs = vec![3632, 3637, 5893, 4, 0x288F, 1907, 1933, 2];
    let mut monkey = Monkey::new(1, refdata, refs, cast.to_vec());
    for n in 0..12_u8 {
        let x = here.x + f32::from(n) * 9.0 - 50.0;
        monkey.world.place_monster(1933, Position { x, ..here });
    }
    let never = monkey.run(10_000);
    let handled = monkey.handled.len() - never.len();
    eprintln!("{handled} opcodes reached a handler, never: {never:04x?}");
    assert!(handled > 40, "{handled}");
}

/// The same in the user's world, before the merchants of the start town, with
/// items of every kind.
#[test]
#[ignore = "needs the user's data: OPENROAD_TEXTDATA_DIR=<textdata> cargo test -p server --test monkey -- --ignored"]
fn no_request_ends_the_users_world() {
    let textdata = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
    let load = || RefData::load(Path::new(&textdata)).expect("the textdata loads");
    let seeds = std::env::var("MONKEY_SEEDS").map_or(4, |n| n.parse().expect("a number"));
    for seed in 1..=seeds {
        let refdata = load();
        let mut all: Vec<i32> = refdata.items().keys().copied().collect();
        all.sort_unstable();
        fastrand::Rng::with_seed(seed).shuffle(&mut all);
        let some = all.iter().take(300);
        let refs: Vec<u32> = some.map(|id| u32::try_from(*id).unwrap()).collect();
        let near = level_10("").position;
        let here = Position {
            x: 980.0,
            z: 1060.0,
            ..near
        };
        let cast = NAMES.iter().enumerate().map(|(n, name)| {
            let items = refs.iter().skip(n * 25).take(25).map(|id| (*id, 1));
            rich(name, here, &items.collect::<Vec<_>>())
        });
        let mut monkey = Monkey::new(seed, refdata, refs.clone(), cast.collect());
        let never = monkey.run(100_000);
        let handled = monkey.handled.len() - never.len();
        eprintln!("seed {seed}: {handled} opcodes reached a handler, never: {never:04x?}");
    }
}
