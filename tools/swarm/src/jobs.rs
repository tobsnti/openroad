//! What bots with a job do: traders take goods from one market to the other, thieves lie in wait
//! for them, and hunters go with them.
//!
//! Idea: the scene says where the two markets are, which way leads from one to the other
//! (`jobs/way.rs`) and how many bots have which job. `swarm welt --scene` makes their characters
//! from that ([`Rules::people`]), and in the world each does one thing at a time
//! (`jobs/worker.rs`). Where everybody is they know from the server's admin socket, and the rest
//! from each other ([`Known`]). How each step came out is counted ([`Jobs::print`]).

#[cfg(test)]
mod tests;
mod way;
mod worker;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Map, Value};

use self::way::{adjoin, Ferry, Point};
pub use self::worker::Worker;
use crate::ablauf::Count;
use crate::fight::{ask, place};
use crate::matches::{apart, nearest, At};

/// How far apart those of one side stand at first.
const APART: i32 = 14;
/// How far a bot sees goods on the ground and whom it strikes. Its client knows all who are so
/// near.
const SPIES: f64 = 320.0;
/// How long it remembers who struck somebody.
const REMEMBERS: Duration = Duration::from_secs(10);

/// The `[jobs]` of a scene.
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// Who sells goods and buys those of the other one, by their rows in the character data.
    pub markets: [u32; 2],
    /// Who buys what the thieves took, by its row in the character data.
    pub fence: Option<u32>,
    /// Points between which the straight way is free, also a little beside them, from the first
    /// market to the second. The first and the last are near enough to them to trade.
    pub way: Vec<Point>,
    #[serde(default)]
    pub ferry: Vec<Ferry>,
    /// How many pieces a trader takes along.
    pub load: u16,
    /// The `n`-th with a job, counted from 0, begins so many seconds times `n` after the start.
    #[serde(default)]
    pub each: f64,
    pub side: Vec<Side>,
}

/// The bots with one job.
#[derive(Clone, Debug, Deserialize)]
pub struct Side {
    #[serde(default)]
    pub job: Job,
    /// What the names of their accounts begin with.
    pub prefix: String,
    pub bots: usize,
    /// Around where they stand at first. Thieves come back there and wait.
    pub at: Point,
    /// What the world file says of them besides, in turn for one after the other.
    pub figure: Vec<Map<String, Value>>,
}

/// Thieves and hunters strike if the scene's `[fight]` has a side of their accounts too.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    #[default]
    Trader,
    Thief,
    Hunter,
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let rides = (1..self.way.len()).any(|to| self.ferry(to - 1).is_none());
        if !rides || self.load == 0 || self.each < 0.0 {
            return Err("jobs: a way to ride, load above 0, each not below 0".to_owned());
        }
        let whole = |side: &Side| side.bots > 0 && !side.figure.is_empty();
        if self.side.is_empty() || !self.side.iter().all(whole) {
            return Err("jobs: a side, and in each bots and a figure".to_owned());
        }
        if self.fence.is_none() && self.has(Job::Thief) {
            return Err("jobs: thieves need a fence".to_owned());
        }
        let mut legs = (1usize..).zip(self.way.windows(2));
        let far = legs.find(|(to, leg)| self.ferry(to - 1).is_none() && !adjoin(leg[0], leg[1]));
        far.map_or(Ok(()), |(to, _)| {
            Err(format!(
                "jobs: point {to} of the way, counted from 0, is too far for one ride"
            ))
        })
    }

    fn has(&self, job: Job) -> bool {
        self.side.iter().any(|side| side.job == job)
    }

    /// How many bots there are, and the prefixes of their accounts as `--prefix` takes them.
    pub fn crowd(&self) -> (usize, String) {
        let prefixes: Vec<&str> = self.side.iter().map(|side| &*side.prefix).collect();
        (
            self.side.iter().map(|side| side.bots).sum(),
            prefixes.join(","),
        )
    }

    /// The accounts of all sides and their characters, as the world file has them. Those of a
    /// side stand in rows.
    pub fn people(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        for side in &self.side {
            let row = (side.bots as f64).sqrt().ceil() as usize;
            let (region, x, y, z) = side.at;
            for ((n, user), figure) in side.users().enumerate().zip(side.figure.iter().cycle()) {
                let off = |nth: usize| (nth as i32 - row as i32 / 2) * APART;
                let steht = json!({"region": region, "x": x + off(n % row), "y": y,
                    "z": z + off(n / row)});
                let mut character = figure.clone();
                character.insert("name".to_owned(), json!(capital(&user)));
                character.insert("steht".to_owned(), steht);
                out.push((format!("charakter_{user}"), character.into()));
                out.push((format!("konto_{user}"), json!({ "name": user })));
            }
        }
        out
    }
}

impl Side {
    /// The names of its accounts.
    fn users(&self) -> impl Iterator<Item = String> + '_ {
        let width = self.bots.to_string().len().max(3);
        (1..=self.bots).map(move |nth| format!("{}{nth:0width$}", self.prefix))
    }
}

fn capital(name: &str) -> String {
    let (first, rest) = name.split_at(1);
    first.to_uppercase() + rest
}

/// One thing a bot does, as the lines at the end name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// Its animal, which it sits on then.
    Call,
    Mount,
    Dismount,
    Dismiss,
    Choose,
    Buy,
    Ride,
    Walk,
    Cross,
    /// Goods from the ground.
    Take,
    /// It reads the scroll to the thieves' den.
    Escape,
    /// It reads the scroll back from there.
    Return,
    Sell,
    /// All that its animal carries, from where it got the first of it to where it sold the last.
    Deliver,
}

/// What all bots with a job share.
pub struct Jobs {
    rules: Rules,
    known: Mutex<Known>,
    counts: Mutex<BTreeMap<(Job, Step), Count>>,
}

/// What everybody knows. Where somebody or something is, the server's admin socket said last.
struct Known {
    /// The characters, by their unique ids.
    players: HashMap<u32, At>,
    /// The unique ids of the NPCs and where they are, by their rows in the character data.
    npcs: HashMap<u32, (u32, At)>,
    /// The goods on the ground that an animal of a bot carried.
    goods: Vec<(u32, At)>,
    /// All animals that the bots called.
    animals: HashSet<u32>,
    /// The bots, side after side.
    people: Vec<Person>,
}

/// What a bot tells the others.
struct Person {
    /// The name of its account.
    user: String,
    job: Job,
    /// Its unique id while it is in the world and lives.
    uid: Option<u32>,
    /// Its animal carries goods.
    laden: bool,
    /// Who struck it or its animal, and when last.
    struck_by: HashMap<u32, Instant>,
    /// The goods on the ground that it goes for.
    takes: Option<u32>,
}

/// A character, an NPC or something on the ground in an answer of the admin socket.
#[derive(Deserialize)]
struct Row {
    uid: u32,
    #[serde(rename = "ref", default)]
    model: u32,
    /// Whose it was.
    #[serde(default)]
    from: u32,
    region: u16,
    x: f64,
    y: f64,
    z: f64,
}

impl Row {
    fn at(&self) -> At {
        let [east, north] = place(self.region, self.x, self.z);
        [east, self.y, north]
    }
}

impl Known {
    fn new(rules: &Rules) -> Known {
        let mut people = Vec::new();
        for side in &rules.side {
            people.extend(side.users().map(|user| Person {
                user,
                job: side.job,
                uid: None,
                laden: false,
                struck_by: HashMap::new(),
                takes: None,
            }));
        }
        Known {
            players: HashMap::new(),
            npcs: HashMap::new(),
            goods: Vec::new(),
            animals: HashSet::new(),
            people,
        }
    }

    /// Where bot `who` is.
    fn at(&self, who: usize) -> Option<At> {
        self.players.get(&self.people[who].uid?).copied()
    }

    /// Whom bot `who` strikes, each with how far it is: who struck it or its `ward`, and whom
    /// its job is against. A monster counts as where the one is that it struck.
    fn foes(&self, who: usize, ward: Option<usize>, now: Instant) -> Vec<(u32, f64)> {
        let Some(at) = self.at(who) else {
            return Vec::new();
        };
        let mut foes = Vec::new();
        for victim in [Some(who), ward].into_iter().flatten() {
            let Some(there) = self.at(victim) else {
                continue;
            };
            let struck_by = self.people[victim].struck_by.iter();
            for (uid, _) in struck_by.filter(|(_, when)| now < **when + REMEMBERS) {
                let stands = self.players.get(uid).unwrap_or(&there);
                foes.push((*uid, apart(at, *stands)));
            }
        }
        let own = self.people[who].job;
        for foe in self.people.iter().filter(|other| own.is_against(other)) {
            let stands = foe.uid.and_then(|uid| Some((uid, self.players.get(&uid)?)));
            foes.extend(stands.map(|(uid, stands)| (uid, apart(at, *stands))));
        }
        foes.retain(|(_, far)| *far <= SPIES);
        foes
    }

    /// The goods on the ground nearest to bot `who` that nobody else goes for.
    fn loot(&self, who: usize) -> Option<u32> {
        let at = self.at(who)?;
        let far = |(_, lies): &&(u32, At)| apart(at, *lies);
        let free = |(uid, _): &&(u32, At)| {
            let mut others = self.people.iter().enumerate();
            !others.any(|(other, one)| other != who && one.takes == Some(*uid))
        };
        let near = self.goods.iter().filter(|goods| far(goods) <= SPIES);
        nearest(near.filter(free), far).map(|(uid, _)| *uid)
    }
}

impl Job {
    /// Whether one with this job strikes the `other` one.
    fn is_against(self, other: &Person) -> bool {
        match (self, other.job) {
            (Job::Thief, Job::Trader) => other.laden,
            (Job::Thief, Job::Hunter) | (Job::Hunter, Job::Thief) => true,
            _ => false,
        }
    }
}

impl Jobs {
    pub fn new(rules: &Rules) -> Jobs {
        Jobs {
            rules: rules.clone(),
            known: Mutex::new(Known::new(rules)),
            counts: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().expect("what is known")
    }

    /// The unique id of an NPC and where it is.
    fn npc(&self, row: u32) -> Option<(u32, At)> {
        self.known().npcs.get(&row).copied()
    }

    /// Asks the admin socket every second where everybody is.
    pub fn watch(&self, socket: &str) -> Result<(), String> {
        let ask = |command: &str| ask(socket, command);
        self.finds(ask)?;
        loop {
            self.looks(ask)?;
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// The NPCs. They stay where they are.
    fn finds(&self, ask: impl Fn(&str) -> Result<Value, String>) -> Result<(), String> {
        let npcs = rows(&ask, "npcs", "npcs")?.into_iter();
        let npcs: HashMap<u32, (u32, At)> =
            npcs.map(|npc| (npc.model, (npc.uid, npc.at()))).collect();
        let Rules {
            markets,
            fence,
            ferry,
            ..
        } = &self.rules;
        let men = ferry.iter().flat_map(|ferry| ferry.men);
        let mut needed = markets.iter().copied().chain(*fence).chain(men);
        let missing = needed.find(|npc| !npcs.contains_key(npc));
        self.known().npcs = npcs;
        missing.map_or(Ok(()), |npc| Err(format!("the server has no NPC {npc}")))
    }

    fn looks(&self, ask: impl Fn(&str) -> Result<Value, String>) -> Result<(), String> {
        let players = rows(&ask, "players", "players")?;
        self.known().players = players.iter().map(|row| (row.uid, row.at())).collect();
        if self.rules.has(Job::Thief) {
            let mut goods = rows(&ask, "loot", "drops")?;
            let mut known = self.known();
            goods.retain(|row| known.animals.contains(&row.from));
            known.goods = goods.iter().map(|row| (row.uid, row.at())).collect();
        }
        Ok(())
    }

    fn count(&self, job: Job, step: Step, how: Result<Duration, String>) {
        let mut counts = self.counts.lock().expect("counts");
        counts.entry((job, step)).or_default().add(how);
    }

    /// One line for each step that somebody took.
    pub fn print(&self) {
        for ((job, step), count) in self.counts.lock().expect("counts").iter() {
            println!("jobs {job:?} {step:?}: {count}");
        }
    }
}

/// What the answer of the admin socket to `command` has under `key`.
fn rows(
    ask: &impl Fn(&str) -> Result<Value, String>,
    command: &str,
    key: &str,
) -> Result<Vec<Row>, String> {
    serde_json::from_value(ask(command)?[key].take()).map_err(|e| format!("{command}: {e}"))
}
