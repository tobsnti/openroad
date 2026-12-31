//! What bots with a job do: traders take goods from one market to the other.
//!
//! Idea: the scene says where the two markets are, which way leads from one to the other and how
//! many bots have which job. `swarm welt --scene` makes their characters from that
//! ([`Rules::people`]), and in the world each does one thing at a time. What comes next follows
//! from what the server told it ([`Trader::next`]): it calls its animal, buys, rides from point to
//! point, sells at the other end and buys there for the way back. It goes on only once the
//! server's answer came, and how each step came out is counted ([`Jobs::print`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::ingame::{
    GetUpRequest, SelectEntityRequest, TeleportRequest, TeleportResponse,
};
use packets::agent::inventory::{
    CargoBuyRequest, CargoSellRequest, InventoryOperationRequest, InventoryOperationResult,
    ItemUseRequest, ItemUseResponse,
};
use packets::agent::pet::{PetActionRequest, PetMountRequest, PetUpdate};
use packets::region::{region_id, sector, REGION_SIZE};
use packets::Packet;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::ablauf::Count;
use crate::accounts::Account;
use crate::fight::{ask, place};
use crate::scene::Rng;

/// The opcodes a trader reacts to: its own number, its death, its animal and the answers.
const HEARD: [u16; 10] = [
    0x3020, 0x3011, 0x30C8, 0x30C9, 0xB0CB, 0xB04C, 0xB045, 0xB034, 0xB021, 0xB05A,
];

/// East and north in the game's units, across regions.
type At = [f64; 2];
/// A region and x, y and z in it.
type Point = (u16, i32, i32, i32);

/// The scroll that calls the animal lies in the first slot of the bag, and its type.
const SCROLL: u8 = 13;
const CALLS_A_TRANSPORT: u16 = 0x11EC;
/// How many pieces of a good are in a full stack; no more go over the counter at once.
const STACK: u16 = 40;
/// How near to a market a trader buys and sells. The server lets it from 300.
const TRADES: f64 = 250.0;
/// How near to a point of the way a trader turns to the next one.
const REACHED: f64 = 40.0;
/// How far beside the points of the way a trader keeps, so that a caravan is no file.
const LANE: i32 = 30;
/// How long a trader stands on its way until it takes it that something is in its way, and how
/// far it goes aside then.
const HELD: Duration = Duration::from_secs(3);
const ASIDE: i32 = 120;
/// How long a bot waits for an answer, and how long it does nothing after a refusal.
const WITHIN: Duration = Duration::from_secs(10);
const REFUSED: Duration = Duration::from_secs(6);
/// How far apart those of one side stand at first.
const APART: i32 = 14;
/// `update_type` of the 0x30C9 that says that an animal is gone.
const GONE: u8 = 1;
/// `kind` of the 0x705A to another teleport point, and the status that says that it goes there.
const TO_A_POINT: u8 = 2;
const ACCEPTED: u16 = 1;

/// The `[jobs]` of a scene.
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// Who sells goods and buys those of the other one, by their rows in the character data.
    pub markets: [u32; 2],
    /// Points between which the straight way is free, also [`LANE`] beside them, from the first
    /// market to the second. The first and the last are near enough to them to trade
    /// ([`TRADES`]).
    pub way: Vec<Point>,
    #[serde(default)]
    pub ferry: Vec<Ferry>,
    /// How many pieces a trader takes along.
    pub load: u16,
    /// The `n`-th of a side sets out so many seconds times `n` after the start.
    #[serde(default)]
    pub each: f64,
    pub side: Vec<Side>,
}

/// A ferry on the way. Of two, the first stands for this side and the second for the other one.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Ferry {
    /// It goes from this point of the way to the next one, and back.
    pub from: usize,
    /// The ferrymen, by their rows in the character data.
    pub men: [u32; 2],
    /// Where they land, by the rows in the teleport data.
    pub lands: [u32; 2],
}

/// The bots with one job.
#[derive(Clone, Debug, Deserialize)]
pub struct Side {
    /// What the names of their accounts begin with.
    pub prefix: String,
    pub bots: usize,
    /// Around where they stand at first.
    pub at: Point,
    /// What the world file says of them besides, in turn for one after the other.
    pub figure: Vec<Map<String, Value>>,
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        if self.way.len() < 2 || self.load == 0 || self.each < 0.0 {
            return Err("jobs: a way of two points, load above 0, each not below 0".to_owned());
        }
        let whole = |side: &Side| side.bots > 0 && !side.figure.is_empty();
        if self.side.is_empty() || !self.side.iter().all(whole) {
            return Err("jobs: a side, and in each bots and a figure".to_owned());
        }
        let ferried = |point: usize| self.ferry.iter().any(|ferry| ferry.from == point);
        let mut legs = (1usize..).zip(self.way.windows(2));
        let far = legs.find(|(to, leg)| !ferried(to - 1) && !adjoin(leg[0], leg[1]));
        far.map_or(Ok(()), |(to, _)| {
            Err(format!(
                "jobs: point {to} of the way, counted from 0, is too far for one ride"
            ))
        })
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
            let width = side.bots.to_string().len().max(3);
            let (region, x, y, z) = side.at;
            for (n, figure) in (0..side.bots).zip(side.figure.iter().cycle()) {
                let user = format!("{}{:0width$}", side.prefix, n + 1);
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

/// Whether two points are in one region or in two that adjoin. The server does not answer who
/// rides farther at once.
fn adjoin(a: Point, b: Point) -> bool {
    let ((east, north), (to_east, to_north)) = (sector(a.0), sector(b.0));
    east.abs_diff(to_east) <= 1 && north.abs_diff(to_north) <= 1
}

fn capital(name: &str) -> String {
    let (first, rest) = name.split_at(1);
    first.to_uppercase() + rest
}

/// One thing a bot does, as the lines at the end name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Call,
    Mount,
    Choose,
    Buy,
    Ride,
    Cross,
    Sell,
    /// All of its goods from one market to the other.
    Deliver,
}

/// What all bots with a job share.
pub struct Jobs {
    rules: Rules,
    seen: Mutex<Seen>,
    counts: Mutex<BTreeMap<Step, Count>>,
}

/// What the server's admin socket said last.
#[derive(Default)]
struct Seen {
    /// Where the characters are, by their unique ids.
    players: HashMap<u32, At>,
    /// The unique ids of the NPCs and where they are, by their rows in the character data.
    npcs: HashMap<u32, (u32, At)>,
}

/// A character or an NPC in an answer of the admin socket.
#[derive(Deserialize)]
struct Row {
    uid: u32,
    #[serde(rename = "ref", default)]
    model: u32,
    region: u16,
    x: f64,
    z: f64,
}

impl Row {
    fn at(&self) -> At {
        place(self.region, self.x, self.z)
    }
}

impl Jobs {
    pub fn new(rules: &Rules) -> Jobs {
        Jobs {
            rules: rules.clone(),
            seen: Mutex::default(),
            counts: Mutex::default(),
        }
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().expect("what is seen")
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
        let npcs = rows(&ask, "npcs")?.into_iter();
        let npcs: HashMap<u32, (u32, At)> =
            npcs.map(|npc| (npc.model, (npc.uid, npc.at()))).collect();
        let men = self.rules.ferry.iter().flat_map(|ferry| ferry.men);
        let mut needed = self.rules.markets.into_iter().chain(men);
        let missing = needed.find(|npc| !npcs.contains_key(npc));
        self.seen().npcs = npcs;
        missing.map_or(Ok(()), |npc| Err(format!("the server has no NPC {npc}")))
    }

    fn looks(&self, ask: impl Fn(&str) -> Result<Value, String>) -> Result<(), String> {
        let players = rows(&ask, "players")?;
        self.seen().players = players.iter().map(|row| (row.uid, row.at())).collect();
        Ok(())
    }

    fn count(&self, step: Step, how: Result<Duration, String>) {
        let mut counts = self.counts.lock().expect("counts");
        counts.entry(step).or_default().add(how);
    }

    /// One line for each step that somebody took.
    pub fn print(&self) {
        for (step, count) in self.counts.lock().expect("counts").iter() {
            println!("jobs {step:?}: {count}");
        }
    }
}

fn rows(ask: &impl Fn(&str) -> Result<Value, String>, what: &str) -> Result<Vec<Row>, String> {
    serde_json::from_value(ask(what)?[what].take()).map_err(|e| format!("{what}: {e}"))
}

fn apart(a: At, b: At) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A trader.
pub struct Trader {
    jobs: Arc<Jobs>,
    uid: Option<u32>,
    lives: bool,
    /// The animal that carries its goods, and whether it sits on it.
    animal: Option<u32>,
    rides: bool,
    /// How many pieces are in each slot of the animal.
    goods: BTreeMap<u8, u16>,
    /// The market it goes to or is at, and whether it bought its goods there. Without goods it
    /// is the nearer one.
    market: usize,
    stocked: bool,
    /// The NPC it has chosen.
    chosen: Option<u32>,
    /// When it left the last market.
    left: Option<Instant>,
    /// A ferry takes it over: its animal comes along under a new number, with the goods.
    crosses: bool,
    /// The point of the way it rides to, how far beside it, and how often it set out for it.
    point: Option<usize>,
    lane: At,
    tries: usize,
    /// Where it was seen last, and since when it is there.
    stands: (At, Option<Instant>),
    /// What it asked for and when, until the answer comes.
    asked: Option<(Step, Instant)>,
    answers: Vec<Packet>,
    /// It does nothing until then: at first seconds after the start.
    late: Duration,
    rests: Option<Instant>,
    rng: Rng,
}

impl Trader {
    /// Bot `number` with the `account`, unless it is on no side.
    pub fn new(jobs: &Arc<Jobs>, number: usize, account: &Account) -> Option<Trader> {
        let mut sides = jobs.rules.side.iter();
        let side = sides.find(|side| account.user.starts_with(&side.prefix))?;
        let nth: usize = account.user[side.prefix.len()..].parse().ok()?;
        let mut rng = Rng::new(number as u64 + 1);
        let lane = [(); 2].map(|()| f64::from(rng.between(-LANE, LANE)));
        Some(Trader {
            jobs: Arc::clone(jobs),
            uid: None,
            lives: true,
            animal: None,
            rides: false,
            goods: BTreeMap::new(),
            market: 0,
            stocked: false,
            chosen: None,
            left: None,
            crosses: false,
            point: None,
            lane,
            tries: 0,
            stands: ([0.0; 2], None),
            asked: None,
            answers: Vec::new(),
            late: Duration::from_secs_f64(jobs.rules.each * nth.saturating_sub(1) as f64),
            rests: None,
            rng,
        })
    }

    /// A packet came in.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &Bytes) {
        if !HEARD.contains(&opcode) {
            return;
        }
        let Ok(packet) = Packet::deserialize(opcode, data.clone()) else {
            return;
        };
        match packet {
            Packet::CelestialPosition(own) => {
                (self.uid, self.lives, self.point) = (Some(own.unique_id), true, None);
                (self.rides, self.chosen) = (false, None);
            }
            Packet::CharacterDied(_) => {
                self.lives = false;
                self.answers.push(GetUpRequest::return_to_town().into());
            }
            Packet::PetData(pet) => {
                (self.animal, self.crosses) = (Some(pet.unique_id), false);
                self.done(now, Step::Call);
            }
            Packet::PetUpdate(PetUpdate {
                unique_id,
                update_type: GONE,
                ..
            }) if self.animal == Some(unique_id) => {
                (self.animal, self.rides, self.point) = (None, false, None);
                if !self.crosses && !std::mem::take(&mut self.goods).is_empty() {
                    let lost = Err("its animal is gone".to_owned());
                    self.jobs.count(Step::Deliver, lost);
                }
            }
            Packet::PetPlayerMounted(seat) => {
                if let Some(code) = seat.error_code {
                    self.refused(now, Some(code));
                } else if seat.player_unique_id == self.uid {
                    self.rides = seat.is_mounting == Some(true);
                    self.done(now, Step::Mount);
                }
            }
            Packet::ItemUseResponse(ItemUseResponse::Error { code }) => {
                self.refused(now, Some(code));
            }
            Packet::SelectEntityResponse(chosen) => {
                if chosen.result == 1 {
                    self.chosen = Some(chosen.unique_id);
                    self.done(now, Step::Choose);
                } else {
                    self.refused(now, None);
                }
            }
            Packet::InventoryOperationResponse(answer) => match answer.operation {
                Some(InventoryOperationResult::BuyIntoPet {
                    destinations,
                    quantity,
                    ..
                }) => {
                    let lands = destinations.into_iter().map(|slot| (slot, quantity));
                    self.goods.extend(lands);
                    self.stocked = true;
                    self.done(now, Step::Buy);
                }
                Some(InventoryOperationResult::SellFromPet { slot, .. }) => {
                    self.goods.remove(&slot);
                    self.done(now, Step::Sell);
                    if let Some(left) = self.left.take_if(|_| self.goods.is_empty()) {
                        self.jobs.count(Step::Deliver, Ok(now - left));
                    }
                }
                Some(_) => {}
                None => self.refused(now, answer.error),
            },
            Packet::MovementResponse(goes) if self.animal == Some(goes.unique_id) => {
                self.done(now, Step::Ride);
            }
            Packet::TeleportResponse(TeleportResponse::Success) => {
                self.crosses = true;
                self.done(now, Step::Cross);
            }
            Packet::TeleportResponse(TeleportResponse::Status { code }) if code != ACCEPTED => {
                self.refused(now, Some(code));
            }
            _ => {}
        }
    }

    /// The answer to `step` came, if that is what it asked for.
    fn done(&mut self, now: Instant, step: Step) {
        if let Some((step, since)) = self.asked.take_if(|(asked, _)| *asked == step) {
            self.jobs.count(step, Ok(now - since));
        }
    }

    /// The server refused what it asked for.
    fn refused(&mut self, now: Instant, code: Option<u16>) {
        let Some((step, _)) = self.asked.take() else {
            return;
        };
        let why = code.map_or("refused".to_owned(), |code| format!("{code:#06X}"));
        self.jobs.count(step, Err(why));
        self.rests = Some(now + REFUSED);
        if step == Step::Buy && !self.goods.is_empty() {
            self.leaves(now);
        }
    }

    /// It goes to the other market with what it has.
    fn leaves(&mut self, now: Instant) {
        self.market = 1 - self.market;
        (self.stocked, self.left, self.point) = (false, Some(now), None);
    }

    /// What it sends now. The scene's clock runs from `signal` on.
    pub fn act(&mut self, now: Instant, signal: Option<Instant>) -> Vec<Packet> {
        let mut out = std::mem::take(&mut self.answers);
        if let Some((step, _)) = self.asked.take_if(|(_, since)| now >= *since + WITHIN) {
            self.jobs.count(step, Err("no answer".to_owned()));
        }
        let begins = signal.is_some_and(|signal| now >= signal + self.late);
        let rests = self.crosses || self.rests.is_some_and(|until| now < until);
        if self.asked.is_none() && self.lives && begins && !rests {
            if let Some((step, packet)) = self.next(now) {
                self.asked = Some((step, now));
                out.push(packet);
            }
        }
        out
    }

    /// What it does next.
    fn next(&mut self, now: Instant) -> Option<(Step, Packet)> {
        let (at, npc, stands) = {
            let seen = self.jobs.seen();
            let at = *seen.players.get(&self.uid?)?;
            let [first, second] = self.jobs.rules.markets.map(|npc| seen.npcs.get(&npc));
            let markets = [*first?, *second?];
            if self.goods.is_empty() {
                let [first, second] = markets.map(|(_, stands)| apart(at, stands));
                self.market = usize::from(second < first);
            }
            let (npc, stands) = markets[self.market];
            (at, npc, stands)
        };
        let Some(animal) = self.animal else {
            let (slot, type_id) = (SCROLL, CALLS_A_TRANSPORT);
            return Some((Step::Call, ItemUseRequest::Simple { slot, type_id }.into()));
        };
        if apart(at, stands) > TRADES {
            if !self.rides {
                let get_on = PetMountRequest {
                    mount_state: 1,
                    cos_unique_id: animal,
                };
                return Some((Step::Mount, get_on.into()));
            }
            return self.goes(now, at, animal);
        }
        if self.chosen != Some(npc) {
            return Some((Step::Choose, SelectEntityRequest { unique_id: npc }.into()));
        }
        let first = self.goods.iter().next().filter(|_| !self.stocked);
        if let Some((&slot, &quantity)) = first {
            let sale = CargoSellRequest {
                cos_unique_id: animal,
                slot,
                quantity,
                npc_unique_id: npc,
            };
            return Some((
                Step::Sell,
                InventoryOperationRequest::SellFromPet(sale).into(),
            ));
        }
        let has: u16 = self.goods.values().sum();
        let quantity = self.jobs.rules.load.saturating_sub(has).min(STACK);
        if quantity == 0 {
            self.leaves(now);
            return None;
        }
        let purchase = CargoBuyRequest {
            cos_unique_id: animal,
            tab: 0,
            slot: 0,
            quantity,
            npc_unique_id: npc,
        };
        Some((
            Step::Buy,
            InventoryOperationRequest::BuyIntoPet(purchase).into(),
        ))
    }

    /// On its way to its market it rides to the next point, unless it is already about it, or
    /// first aside, if it does not get on. At a ferry it goes over.
    fn goes(&mut self, now: Instant, at: At, animal: u32) -> Option<(Step, Packet)> {
        let jobs = Arc::clone(&self.jobs);
        let (way, last) = (&jobs.rules.way, jobs.rules.way.len() - 1);
        let [east, north] = self.lane;
        let on_lane = |point: usize| {
            let (_, _, y, _) = way[point];
            let [x, z] = spot(way[point]);
            point_at([x + east, z + north], y)
        };
        let far = |point: usize| apart(at, spot(on_lane(point)));
        let mut point = self.point.unwrap_or_else(|| {
            let nearest = (0..way.len()).min_by(|a, b| far(*a).total_cmp(&far(*b)));
            nearest.expect("a way has points")
        });
        if far(point) <= REACHED {
            let on = [point.saturating_sub(1), (point + 1).min(last)][self.market];
            let mut ferries = jobs.rules.ferry.iter();
            let ferry = ferries.find(|ferry| on != point && ferry.from == on.min(point));
            if let Some(Ferry { men, lands, .. }) = ferry {
                let there = self.market;
                let over = TeleportRequest {
                    npc_unique_id: jobs.seen().npcs.get(&men[1 - there])?.0,
                    kind: TO_A_POINT,
                    destination_id: Some(lands[there]),
                    extra: None,
                };
                return Some((Step::Cross, over.into()));
            }
            point = on;
        }
        let since = match self.stands {
            (seen, Some(since)) if seen == at => since,
            _ => now,
        };
        self.stands = (at, Some(since));
        if self.point != Some(point) {
            (self.point, self.tries) = (Some(point), 0);
        } else if now < since + HELD {
            return None;
        } else {
            self.tries += 1;
        }
        self.stands.1 = Some(now);
        let to = on_lane(point);
        if self.tries % 2 == 0 {
            return Some((Step::Ride, rides(animal, to)));
        }
        let mut off = || f64::from(self.rng.between(-ASIDE, ASIDE));
        let aside = [at[0] + off(), at[1] + off()];
        Some((Step::Ride, rides(animal, point_at(aside, to.2))))
    }
}

/// Where a point is in the game's units.
fn spot((region, x, _, z): Point) -> At {
    place(region, x.into(), z.into())
}

/// The point at a place, `y` high.
fn point_at([east, north]: At, y: i32) -> Point {
    let size = f64::from(REGION_SIZE);
    let region = region_id((east / size) as u8, (north / size) as u8);
    (region, (east % size) as i32, y, (north % size) as i32)
}

/// The rider of `animal` rides `to` a point.
fn rides(animal: u32, (region, x, y, z): Point) -> Packet {
    PetActionRequest::Movement {
        pet_unique_id: animal,
        region,
        x,
        y,
        z,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::from_fixture;
    use crate::scene::Scene;
    use packets::agent::ingame::MovementResponse;
    use packets::agent::inventory::InventoryOperationResponse;

    const RULES: &str = r#"
markets = [2010, 2059]
way = [[25000, 100, 0, 100], [25000, 900, 0, 100], [25005, 100, 0, 900], [25005, 100, 0, 100]]
ferry = [{ from = 1, men = [2119, 2120], lands = [9, 6] }]
load = 60
each = 0.5

[[side]]
prefix = "zug"
bots = 5
at = [25000, 200, 11, 400]
figure = [{ level = 20 }, { level = 30, gold = 7 }]
"#;
    const OWN: u32 = 7;
    const ANIMAL: u32 = 70;

    fn rules() -> Rules {
        toml::from_str(RULES).unwrap()
    }

    fn hears(bot: &mut Trader, now: Instant, opcode: u16, body: &[&[u8]]) {
        bot.hear(now, opcode, &Bytes::from(body.concat()));
    }

    /// The frames `bot` sends at `now`, as the bench writes them.
    fn sends(bot: &mut Trader, now: Instant) -> Vec<String> {
        let frames = bot.act(now, Some(now)).into_iter();
        let frames = frames.map(|packet| packet.into_serialize());
        frames
            .map(|(opcode, body)| format!("{opcode:04X}:{body:X}"))
            .collect()
    }

    /// The first trader on its animal, and what sets it down somewhere.
    fn trader(now: Instant) -> (Trader, impl Fn(Point)) {
        let jobs = Arc::new(Jobs::new(&rules()));
        let npcs = json!({"npcs": [
            {"uid": 64, "ref": 2010, "region": 25000, "x": 100, "z": 200},
            {"uid": 50, "ref": 2059, "region": 25005, "x": 100, "z": 200},
            {"uid": 20, "ref": 2119, "region": 25000, "x": 900, "z": 200},
            {"uid": 21, "ref": 2120, "region": 25005, "x": 100, "z": 990},
        ]});
        jobs.finds(|_| Ok(npcs.clone())).unwrap();
        let mut accounts = from_fixture(&world(), "zug").unwrap().into_iter();
        let mut bot = Trader::new(&jobs, 0, &accounts.next().unwrap()).unwrap();
        bot.lane = [0.0; 2];
        let stands = move |(region, x, _, z): Point| {
            let row = json!({"uid": OWN, "region": region, "x": x, "z": z});
            let players = json!({ "players": [row] });
            jobs.looks(|_| Ok(players.clone())).unwrap();
        };
        stands((25000, 100, 0, 100));
        hears(&mut bot, now, 0x3020, &[&OWN.to_le_bytes(), &[0; 4]]);
        assert_eq!(sends(&mut bot, now), ["704C:0DEC11"]);
        gets_on(&mut bot, now);
        (bot, stands)
    }

    /// Its animal comes, and it sits on it.
    fn gets_on(bot: &mut Trader, now: Instant) {
        hears(bot, now, 0x30C8, &[&ANIMAL.to_le_bytes(), &[0; 4]]);
        let seat: [&[u8]; 4] = [&[1], &OWN.to_le_bytes(), &[1], &ANIMAL.to_le_bytes()];
        hears(bot, now, 0xB0CB, &seat);
    }

    fn world() -> Value {
        let mut world = json!({"konto": {"name": "test", "passwort": "test"}});
        world.as_object_mut().unwrap().extend(rules().people());
        world
    }

    fn chooses(bot: &mut Trader, now: Instant, npc: u32) {
        hears(bot, now, 0xB045, &[&[1], &npc.to_le_bytes()]);
    }

    fn trades(bot: &mut Trader, now: Instant, operation: InventoryOperationResult) {
        let answer = InventoryOperationResponse {
            result: 1,
            operation: Some(operation),
            error: None,
        };
        bot.hear(now, 0xB034, &answer.into());
    }

    fn bought(slot: u8, quantity: u16) -> InventoryOperationResult {
        InventoryOperationResult::BuyIntoPet {
            cos_unique_id: ANIMAL,
            tab: 0,
            slot: 0,
            destinations: vec![slot],
            quantity,
        }
    }

    fn sold(slot: u8, quantity: u16) -> InventoryOperationResult {
        InventoryOperationResult::SellFromPet {
            cos_unique_id: ANIMAL,
            slot,
            quantity,
            npc_unique_id: 50,
            number: 0,
        }
    }

    fn goes(bot: &mut Trader, now: Instant) {
        let answer = MovementResponse {
            unique_id: ANIMAL,
            has_destination: true,
            ..Default::default()
        };
        bot.hear(now, 0xB021, &answer.into());
    }

    /// How the steps came out, as the lines at the end say it.
    fn counted(bot: &Trader, step: Step) -> String {
        let counts = bot.jobs.counts.lock().unwrap();
        counts.get(&step).map(Count::to_string).unwrap_or_default()
    }

    #[test]
    fn a_trader_buys_rides_to_the_other_market_and_sells_there() {
        let now = Instant::now();
        let (mut bot, stands) = trader(now);
        assert_eq!(sends(&mut bot, now), ["7045:40000000"]);
        assert!(sends(&mut bot, now).is_empty(), "it waits for the answer");
        chooses(&mut bot, now, 64);
        assert_eq!(sends(&mut bot, now), ["7034:13460000000000280040000000"]);
        trades(&mut bot, now, bought(0, 40));
        assert_eq!(sends(&mut bot, now), ["7034:13460000000000140040000000"]);
        trades(&mut bot, now, bought(1, 20));
        assert!(sends(&mut bot, now).is_empty(), "it has its load");
        assert_eq!(sends(&mut bot, now), ["70C5:460000000101A861840300006400"]);
        goes(&mut bot, now);
        assert!(sends(&mut bot, now).is_empty(), "it is on its way");
        stands((25000, 880, 0, 100));
        assert_eq!(sends(&mut bot, now), ["705A:140000000206000000"]);
        hears(&mut bot, now, 0xB05A, &[&[2, 1, 0]]);
        hears(&mut bot, now, 0xB05A, &[&[1]]);
        hears(&mut bot, now, 0x30C9, &[&ANIMAL.to_le_bytes(), &[GONE]]);
        assert!(sends(&mut bot, now).is_empty(), "it goes over");
        hears(&mut bot, now, 0x3020, &[&OWN.to_le_bytes(), &[0; 4]]);
        gets_on(&mut bot, now);
        stands((25005, 120, 0, 900));
        assert_eq!(sends(&mut bot, now), ["70C5:460000000101AD61640000006400"]);
        goes(&mut bot, now);
        stands((25005, 100, 0, 100));
        assert_eq!(sends(&mut bot, now), ["7045:32000000"]);
        chooses(&mut bot, now, 50);
        assert_eq!(sends(&mut bot, now), ["7034:144600000000280032000000"]);
        trades(&mut bot, now, sold(0, 40));
        assert_eq!(sends(&mut bot, now), ["7034:144600000001140032000000"]);
        trades(&mut bot, now, sold(1, 20));
        assert!(counted(&bot, Step::Deliver).starts_with("done 1 "));
        assert_eq!(sends(&mut bot, now), ["7034:13460000000000280032000000"]);
    }

    #[test]
    fn who_does_not_get_on_goes_aside_and_then_on() {
        let now = Instant::now();
        let (mut bot, stands) = trader(now);
        bot.goods.insert(0, 40);
        bot.leaves(now);
        stands((25000, 600, 0, 100));
        let goal = "70C5:460000000101A861840300006400";
        assert_eq!(sends(&mut bot, now), [goal]);
        goes(&mut bot, now);
        let later = |held: u32| now + HELD * held;
        let aside = sends(&mut bot, later(1));
        assert!(aside.len() == 1 && aside[0] != goal, "{aside:?}");
        goes(&mut bot, later(1));
        assert!(sends(&mut bot, later(1)).is_empty());
        assert_eq!(sends(&mut bot, later(2)), [goal]);
    }

    #[test]
    fn a_refusal_and_no_answer_are_counted_and_it_leaves_with_what_it_has() {
        let now = Instant::now();
        let (mut bot, stands) = trader(now);
        sends(&mut bot, now);
        assert!(sends(&mut bot, now + WITHIN).is_empty() || bot.asked.is_some());
        assert!(counted(&bot, Step::Choose).ends_with(r#"{"no answer": 1}"#));
        chooses(&mut bot, now, 64);
        sends(&mut bot, now);
        trades(&mut bot, now, bought(0, 40));
        sends(&mut bot, now);
        hears(&mut bot, now, 0xB034, &[&[2, 0x07, 0x48]]);
        assert!(counted(&bot, Step::Buy).ends_with(r#"{"0x4807": 1}"#));
        assert!(sends(&mut bot, now).is_empty(), "it rests");
        stands((25000, 900, 0, 100));
        assert_eq!(bot.market, 1);
        hears(&mut bot, now, 0x30C9, &[&ANIMAL.to_le_bytes(), &[GONE]]);
        assert!(counted(&bot, Step::Deliver).ends_with(r#"{"its animal is gone": 1}"#));
        assert_eq!(sends(&mut bot, now + REFUSED), ["704C:0DEC11"]);
    }

    #[test]
    fn the_world_has_as_many_as_the_scene_says_and_each_at_its_own_place() {
        assert_eq!(rules().crowd(), (5, "zug".to_owned()));
        let world = world();
        let accounts = from_fixture(&world, "zug").unwrap();
        assert_eq!(accounts.len(), 5);
        assert_eq!(accounts[4].user, "zug005");
        let places: Vec<(i32, i32)> = accounts
            .iter()
            .map(|account| account.place.unwrap())
            .map(|at| (at.x as i32, at.z as i32))
            .collect();
        assert_eq!(
            places[..4],
            [(186, 386), (200, 386), (214, 386), (186, 400)]
        );
        assert_eq!(world["charakter_zug002"]["level"], 30);
        assert_eq!(world["charakter_zug003"]["name"], "Zug003");
    }

    #[test]
    fn a_way_goes_farther_than_the_next_region_only_with_a_ferry() {
        Scene::parse(include_str!("../szenen/karawane.toml")).unwrap();
        let mut rules = rules();
        assert!(rules.check().is_ok());
        rules.ferry.clear();
        assert!(rules.check().unwrap_err().contains("point 2 "));
    }
}
