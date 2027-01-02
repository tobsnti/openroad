//! Bots in a world that has copies: the party goes into a tomb of a pharaoh or into the Forgotten
//! World, strikes what is there, finds a door shut and then open, and comes out again.
//!
//! Idea: a bot asks with the packets of a player, and knows gates and doors from its spawn packets
//! as the client does. Only where everybody is, and in which copy, the admin socket says
//! ([`Worlds`]). What is not as it has to be is one line `amiss` at the end, and the swarm ends
//! with 1 then.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::ingame::{GetUpRequest, SelectEntityRequest, TeleportRequest};
use packets::agent::party_call::{
    Callable, PartyCallAnswer, PartyCallListRequest, PartyCallListResponse, PartyCallRequest,
};
use packets::agent::world_exit::WorldExitRequest;
use packets::Packet;
use serde::Deserialize;

use crate::ablauf::{Board, WITHIN};
use crate::fight::ask;
use crate::groups::{refused, sends, Goes, WAITS};
use crate::matches::{apart, At, Map, LEVEL, NEAR, REACHED};
use crate::sieges::{at, building, crosses, number, passes, rows, Route, Row, Target};

/// How often a bot looks where it is and what it does next.
const LOOKS: Duration = Duration::from_secs(1);
/// How long it waits for an answer before it asks again, and how long for a member that it called.
const ASKS: Duration = Duration::from_secs(4);
const COMES: Duration = Duration::from_secs(25);
/// How long the dead lie.
const LIES: Duration = Duration::from_secs(4);
/// How long it walks against a door.
const AGAINST: Duration = Duration::from_secs(6);
/// How near it goes to an NPC or a gate.
const ASKS_IN: f64 = 40.0;
/// How far from the ways it still looks for monsters.
const BESIDE: f64 = 260.0;
/// The layer that all share ([V capture], `server/src/layer.rs`).
const SHARED: u32 = 0x0001_0001;

/// The `[world]` of a scene.
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// So many bots are a party, the first of them its leader.
    pub party: usize,
    /// What the leader uses for a gate to open beside it: the body of 0x704C.
    pub hole: Option<Vec<u8>>,
    pub gate: Way,
    pub out: Way,
    /// The model of the NPC in the world at which the leader calls the others, and where it is.
    pub caller: Option<Way>,
    /// The models of the monsters whose end is that of a fight.
    #[serde(default)]
    pub bosses: Vec<u32>,
    #[serde(default)]
    pub doors: Vec<Target>,
    /// The ways in the world.
    pub ways: Map,
}

/// A gate or an NPC that lets a bot in or out.
#[derive(Clone, Debug, Deserialize)]
pub struct Way {
    /// Its row in `characterdata` or `teleportbuilding.txt`.
    pub model: u32,
    /// Where the gate leads, a number in `teleportdata.txt`. Without one it leads to one place.
    pub to: Option<u32>,
    pub at: (u16, f64, f64, f64),
}

/// One step of a bot in such a world. A door is named by its number in `eventzonedata.txt`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum WorldStep {
    /// The bot uses what opens a gate beside it.
    Opens,
    /// It goes in through the gate.
    Enters,
    /// It goes in again, and has to come into the copy that it left.
    Returns,
    /// The leader calls the others in, one after another.
    Calls,
    /// Its whole party is in one copy with it.
    Together,
    /// It strikes monsters until a boss falls, for so many seconds at most.
    Fights(u32),
    /// It strikes monsters until the door stands open.
    Clears(u32),
    /// It walks against the door, which has to hold it.
    Holds(u32),
    /// It walks through the door, which has to let it.
    Passes(u32),
    Leaves,
}

impl WorldStep {
    pub fn within(self) -> Duration {
        match self {
            WorldStep::Fights(seconds) => Duration::from_secs(u64::from(seconds) + 60),
            WorldStep::Clears(_) => Duration::from_secs(3600),
            WorldStep::Enters | WorldStep::Returns | WorldStep::Calls => Duration::from_secs(180),
            WorldStep::Together | WorldStep::Leaves => Duration::from_secs(240),
            WorldStep::Holds(_) | WorldStep::Passes(_) => Duration::from_secs(300),
            WorldStep::Opens => WITHIN,
        }
    }
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let sides = self.doors.iter().all(|door| door.sides.len() == 2);
        let links = self.ways.links.iter().flatten();
        let far = links.copied().max().is_some_and(|point| point >= self.ways.points.len());
        if self.party == 0 || !sides || far || self.ways.points.is_empty() {
            return Err("world: a party of one or more, two sides for each door, and links \
                        between points that there are"
                .to_owned());
        }
        Ok(())
    }

    fn door(&self, place: u32) -> Result<(&Target, [At; 2]), String> {
        let its = self.doors.iter().find(|door| door.place == place);
        let its = its.ok_or_else(|| format!("no door {place} in the scene"))?;
        Ok((its, [at(its.sides[0]), at(its.sides[1])]))
    }
}

/// What the bots know together of the worlds.
#[derive(Default)]
pub struct Worlds {
    pub rules: Option<Rules>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// By its unique id where a character is, and in which layer.
    players: HashMap<u32, (At, u32)>,
    monsters: HashMap<u32, Row>,
    /// How many bosses fell, by the layer.
    fell: BTreeMap<u32, usize>,
    /// How often a bot died, and what was not as it has to be, with how often that was.
    deaths: usize,
    amiss: BTreeMap<String, usize>,
}

impl Worlds {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().expect("what is known of the worlds")
    }

    /// Asks the admin socket every second where everybody is.
    pub fn watch(&self, socket: &str) -> Result<(), String> {
        loop {
            let players = rows("players", ask(socket, "players")?)?;
            let monsters = rows("mobs", ask(socket, "mobs")?)?;
            self.sees(players, monsters);
            std::thread::sleep(LOOKS);
        }
    }

    fn sees(&self, players: Vec<Row>, monsters: Vec<Row>) {
        let Some(rules) = &self.rules else {
            return;
        };
        let mut known = self.known();
        let players = players.iter().map(|one| (one.uid, (one.at(), one.layer)));
        known.players = players.collect();
        let monsters = monsters.into_iter().map(|one| (one.uid, one));
        let before = std::mem::replace(&mut known.monsters, monsters.collect());
        for (uid, one) in before {
            let is_boss = rules.bosses.contains(&one.model);
            // When nobody is left in a copy, it closes with all its monsters.
            let is_there = known.players.values().any(|(_, layer)| *layer == one.layer);
            if is_boss && is_there && !known.monsters.contains_key(&uid) {
                *known.fell.entry(one.layer).or_default() += 1;
            }
        }
    }

    /// What became of it. Whether all was as it has to be.
    pub fn print(&self) -> bool {
        let known = self.known();
        if self.rules.is_none() {
            return true;
        }
        println!("world: {} bosses fell, {} bots died", known.fell.values().sum::<usize>(), known.deaths);
        for (what, times) in &known.amiss {
            println!("world amiss: {what}: {times} times");
        }
        known.amiss.is_empty()
    }
}
