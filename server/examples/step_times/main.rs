//! What a step of the world costs with many players in it, and which parts of it cost most.
//! There is no network: the players ([`bots`]) hand their packets to the world here. A step is
//! timed as the simulation thread runs it (`server::runtime`): what came in, the step itself,
//! what goes out.
//!
//! It needs the user's data, and lets everybody walk on the ground of the user's archive if it
//! finds one:
//!
//! `OPENROAD_TEXTDATA_DIR=<textdata> SRO_PK2_PATH=<folder> cargo run --release -p server
//! --example step_times -- 100 1000 5000 10000`
//!
//! After `market`, `town`, `hunt` or `travel` all the players do only that, and after `soldiers`
//! the master of each guild has called its mercenaries.

mod bots;
mod people;
mod times;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use fastrand::Rng;
use packets::agent::ingame::{
    InviteResponse, PartyInviteRequest, PARTY_SETUP_EXP_SHARED, PARTY_SETUP_ITEM_SHARED,
};
use packets::agent::inventory::ItemUseRequest;
use packets::agent::party::PartyCreationRequest;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::agent::stall::StallCreateRequest;
use packets::region::is_dungeon;
use packets::Packet;
use server::ground::Ground;
use server::refdata::RefData;
use server::store::{AccountId, Character, Position};
use server::tick::STEPS_PER_SECOND;
use server::world::{Phase, SessionId, World};

use bots::{about, position, spot, Bot, Habit, Known, Spot};
use people::{casts, leads, swordsman, Kind, People, SCROLL};
use times::Times;

/// Five minutes: then the nests are full.
const AGE: usize = 9_000;
/// A minute before what is measured, in which everybody casts its buffs, and half a minute of
/// that.
const WARM_UP: usize = 1_800;
const MEASURED: usize = 900;
/// Over how many steps the players come in: everybody regains HP and MP each four seconds from
/// its own first step on, and on a real server these are not the same for all.
const COMING: usize = 120;

/// How many of a hundred players do what, where nothing is named. A guess: nobody has counted
/// them on a real server.
const SHARES: [(Habit, usize); 4] = [
    (Habit::Market, 12),
    (Habit::Town, 18),
    (Habit::Hunt, 60),
    (Habit::Travel, 10),
];

/// How many hunt together. One of them is there for the force.
const PARTY: usize = 8;

/// The type ids of a scroll that calls mercenaries, in the request to read it.
const CALLS_SOLDIERS: u16 = 0x0E6C;

/// The middle of the market place of Jangan.
const MARKET: Position = Position::at(25000, 969.0, 0.0, 1419.0);

fn main() {
    let (mut only, mut soldiers) = (None, false);
    for word in std::env::args().skip(1) {
        match word.as_str() {
            "market" => only = Some(Habit::Market),
            "town" => only = Some(Habit::Town),
            "hunt" => only = Some(Habit::Hunt),
            "travel" => only = Some(Habit::Travel),
            "soldiers" => soldiers = true,
            players => measure(
                players.parse().expect("a number of players"),
                only,
                soldiers,
            ),
        }
    }
}

fn measure(players: usize, only: Option<Habit>, soldiers: bool) {
    let shares = match only {
        Some(habit) => vec![(habit, 100)],
        None => SHARES.to_vec(),
    };
    let of = |(habit, share): &(Habit, usize)| vec![*habit; players * share / 100];
    let habits: Vec<Habit> = shares.iter().flat_map(of).collect();
    let mut crowd = Crowd::new(&habits, soldiers);
    (0..WARM_UP).for_each(|_| crowd.turn(&mut Times::default()));
    let mut times = Times::default();
    (0..MEASURED).for_each(|_| crowd.turn(&mut times));

    let does = shares.iter().map(|(habit, _)| {
        let n = habits.iter().filter(|other| *other == habit).count();
        format!("{habit:?} {n}")
    });
    let world = &crowd.world;
    let dead = world.players().filter(|(_, player)| player.dead).count();
    let hunters = crowd.bots.iter().zip(&habits);
    let hunters = hunters.filter(|(_, habit)| **habit == Habit::Hunt);
    let buffs: Vec<usize> = hunters.map(|(bot, _)| bot.buffs.len()).collect();
    println!(
        "\n== {} players ({}), {} online, {dead} dead; {} buffs run on the {} hunters; {} monsters",
        habits.len(),
        does.collect::<Vec<_>>().join(", "),
        world.online(),
        buffs.iter().sum::<usize>(),
        buffs.len(),
        world.monsters().count(),
    );
    times.print();
}

struct Crowd {
    world: World,
    bots: Vec<Bot>,
    known: Known,
    chance: Rng,
}

impl Crowd {
    /// A world five minutes old with a player for each of `habits` in it, and with `soldiers`
    /// at the sides of the masters of the guilds.
    fn new(habits: &[Habit], soldiers: bool) -> Crowd {
        let refdata = refdata();
        let nests = refdata.nests.iter().map(|nest| nest.ref_id);
        let sellers: BTreeSet<u32> = nests.filter(|id| refdata.has_store(*id)).collect();
        let kinds = kinds(habits);
        let mut kits = BTreeMap::new();
        let characters = (1..).zip(&kinds).map(|(id, kind)| {
            let kit = kits.entry(*kind);
            let kit = kit.or_insert_with(|| swordsman(&refdata, *kind));
            Character {
                id,
                name: format!("P{id}"),
                ..kit.clone()
            }
        });
        let people = Arc::new(People::new(characters.collect()));
        let mut known = Known::default();
        for (kind, kit) in &kits {
            known.casts.insert(*kind, casts(&refdata, &kit.skills));
        }

        let mut world = World::seeded(people.clone(), refdata, 1);
        (0..AGE).for_each(|_| world.step());
        let mut chance = Rng::with_seed(1);
        let homes = homes(&world, habits, &kinds, &sellers, &mut chance);
        for (n, character) in people.all().iter_mut().enumerate() {
            let (home, room) = &homes[n];
            let room = if habits[n] == Habit::Market {
                *room
            } else {
                10.0
            };
            character.position = position(about(spot(home), room, &mut chance), home);
        }

        let mut crowd = Crowd {
            world,
            bots: Vec::new(),
            known,
            chance,
        };
        let characters = people.all().clone();
        for (n, character) in characters.iter().enumerate() {
            let home = (spot(&homes[n].0), homes[n].1);
            crowd.enter(character, kinds[n], habits[n], home);
            let come = |n| n * COMING / characters.len();
            for _ in come(n)..come(n + 1) {
                crowd.world.step();
                crowd.hear();
            }
        }
        if soldiers {
            crowd.call_soldiers();
        }
        crowd.settle_down(habits);
        crowd.hear();
        // From now on what is to be written comes out as orders, as in the running server.
        crowd.world.take_store();
        crowd
    }

    fn enter(&mut self, character: &Character, kind: Kind, habit: Habit, home: (Spot, f32)) {
        let world = &mut self.world;
        let user = format!("u{}", character.id);
        let token = world.admit(AccountId(character.id), &user);
        let session = world.connect();
        let login = AgentLoginRequest {
            token: token.expect("nobody has the account"),
            username: user,
            password: String::new(),
            content_id: 22,
            mac_address: [0; 6],
        };
        send(world, session, login.into());
        world.receive(session, 0x7007, Bytes::from_static(&[0x02]));
        let join = CharacterJoinRequest {
            character_name: character.name.clone(),
        };
        send(world, session, join.into());
        world.receive(session, 0x3012, Bytes::new());
        let Some(Phase::Game { uid, .. }) = world.phase(session) else {
            panic!("{} does not get into the game", character.name);
        };
        let me = &world.player(uid).expect("it is in the game").character;
        let first = world.steps() + self.chance.u64(..90);
        let casts = &self.known.casts[&kind];
        let bot = Bot::new((session, uid), me, casts, habit, home, first);
        self.bots.push(bot);
    }

    /// The master of each guild reads its scroll.
    fn call_soldiers(&mut self) {
        let world = &mut self.world;
        for (bot, id) in self.bots.iter().zip(1..) {
            if !leads(id) {
                continue;
            }
            let read = ItemUseRequest::Simple {
                slot: SCROLL,
                type_id: CALLS_SOLDIERS,
            };
            send(world, bot.session, read.into());
            let frames = world.take_frames(bot.session);
            let answer = frames.iter().find(|frame| frame.opcode == 0xB04C);
            let come = answer.is_some_and(|frame| frame.body[0] == 1);
            assert!(come, "the soldiers of character {id} do not come");
        }
    }

    /// The parties are made, and every other on the market opens a stall.
    fn settle_down(&mut self, habits: &[Habit]) {
        let doing = |habit| {
            let bots = self.bots.iter().zip(habits);
            let bots = bots.filter(move |(_, does)| **does == habit);
            bots.map(|(bot, _)| (bot.session, bot.uid)).collect()
        };
        let (hunters, traders): (Vec<_>, Vec<_>) = (doing(Habit::Hunt), doing(Habit::Market));
        let world = &mut self.world;
        for party in hunters.chunks(PARTY) {
            let setup = PARTY_SETUP_EXP_SHARED | PARTY_SETUP_ITEM_SHARED;
            for (n, &(session, unique_id)) in party.iter().enumerate().skip(1) {
                let ask = match n {
                    1 => PartyCreationRequest { unique_id, setup }.into(),
                    _ => PartyInviteRequest { unique_id }.into(),
                };
                send(world, party[0].0, ask);
                send(world, session, InviteResponse::ACCEPT.into());
            }
        }
        for (session, uid) in traders.into_iter().step_by(2) {
            let title = "Everything must go".to_owned();
            send(world, session, StallCreateRequest { title }.into());
            self.bots
                .iter_mut()
                .filter(|bot| bot.uid == uid)
                .for_each(Bot::rest);
        }
    }

    /// Everybody reads what there is to read.
    fn hear(&mut self) {
        for bot in &self.bots {
            self.world.take_frames(bot.session);
        }
    }

    /// One step as the simulation thread runs it, added to `times`.
    fn turn(&mut self, times: &mut Times) {
        if self.world.steps().is_multiple_of(STEPS_PER_SECOND) {
            self.known.look(&self.world);
        }
        let mut sent = Vec::new();
        for bot in &mut self.bots {
            if let Some(packet) = bot.act(&self.world, &self.known, &mut self.chance) {
                sent.push((bot.session, packet.into_serialize()));
            }
        }
        times.begin();
        for (session, (opcode, body)) in sent {
            self.world.receive(session, opcode, body);
            times.received(opcode);
        }
        self.world.step_in_parts(|part| times.part(part));
        let bots = self.bots.iter();
        let frames: Vec<_> = bots
            .map(|bot| self.world.take_frames(bot.session))
            .collect();
        times.frames();
        let orders = self.world.take_orders();
        let events = self.world.take_events();
        times.end();
        drop(orders);
        for (bot, frames) in self.bots.iter_mut().zip(&frames) {
            bot.read(frames);
        }
        times.count(frames.into_iter().flatten(), events);
    }
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

fn refdata() -> RefData {
    let textdata = std::env::var("OPENROAD_TEXTDATA_DIR").expect("OPENROAD_TEXTDATA_DIR");
    let mut refdata = RefData::load(Path::new(&textdata)).expect("the user's data");
    if let Ok(folder) = std::env::var("SRO_PK2_PATH") {
        let ground = Ground::read(Path::new(&folder), &refdata.regions);
        refdata.ground = ground.expect("the user's archive");
    }
    refdata
}

/// What each player is. A party has one level, and the parties are of all levels.
fn kinds(habits: &[Habit]) -> Vec<Kind> {
    let mut hunters = 0;
    let kind = |(n, habit): (usize, &Habit)| {
        if *habit != Habit::Hunt {
            return (1 + (n * 7 % 90) as u8, false);
        }
        let (party, place) = (hunters / PARTY, hunters % PARTY);
        hunters += 1;
        (5 + (party * 37 % 86) as u8, place == 0)
    };
    habits.iter().enumerate().map(kind).collect()
}

/// Where each player stays and how far it goes from there.
fn homes(
    world: &World,
    habits: &[Habit],
    kinds: &[Kind],
    sellers: &BTreeSet<u32>,
    chance: &mut Rng,
) -> Vec<(Position, f32)> {
    let npcs = world
        .npcs()
        .filter(|(_, npc)| sellers.contains(&npc.ref_id));
    let merchants: Vec<Position> = npcs.map(|(_, npc)| npc.position).collect();
    let traders = habits
        .iter()
        .filter(|habit| **habit == Habit::Market)
        .count();
    // A trader has four square metres.
    let market = 10.0 * (traders as f32).sqrt();

    let mut nests: BTreeMap<(i32, i32), Vec<(u8, Position)>> = BTreeMap::new();
    let mut wilds = Vec::new();
    for (_, monster) in world.monsters() {
        let at = monster.position;
        if monster.data.rarity == 0 && monster.structure.is_none() && !is_dungeon(at.region) {
            let (east, north) = spot(&at);
            let field = ((east / 500.0) as i32, (north / 500.0) as i32);
            nests
                .entry(field)
                .or_default()
                .push((monster.data.level, at));
            wilds.push(at);
        }
    }
    // A party goes where most monsters of its level are for each party that is there already.
    let mut parties: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    let mut ground = |level: u8| {
        let fits = |of: &u8| (level.saturating_sub(4)..=level).contains(of);
        let fields = nests.iter().filter_map(|(field, monsters)| {
            let fitting = monsters.iter().filter(|(level, _)| fits(level));
            let there = parties.get(field).copied().unwrap_or(0);
            Some((fitting.count() * 100 / (there + 1), *field)).filter(|(share, _)| *share > 0)
        });
        let (_, field) = fields.max().expect("every level has monsters");
        *parties.entry(field).or_default() += 1;
        let mut monsters = nests[&field].iter().filter(|(level, _)| fits(level));
        monsters.next().expect("they were counted").1
    };

    let (mut hunters, mut fields) = (0, Vec::new());
    let home = |(n, habit): (usize, &Habit)| match habit {
        Habit::Market => (MARKET, market),
        Habit::Town => (merchants[n % merchants.len()], 250.0),
        Habit::Travel => (wilds[chance.usize(..wilds.len())], 0.0),
        Habit::Hunt => {
            if hunters % PARTY == 0 {
                fields.push(ground(kinds[n].0));
            }
            hunters += 1;
            (*fields.last().expect("the party has one"), 150.0)
        }
    };
    habits.iter().enumerate().map(home).collect()
}
