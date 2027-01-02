//! Bots that take a fortress (`[siege]` of a scene): the first guild holds it, the others come from
//! the town, go in through a gate before it, and strike down one structure after another until the
//! heart falls and the fortress is theirs.
//!
//! Idea: they do it with the packets of a player alone. Where everybody is comes from the admin
//! socket, as for the matches ([`crate::matches`]); what stands comes from what the server tells
//! who is in the fortress. Each place where a bot did not get on is in the account at the end, so
//! that a wall that the original does not have shows by where it is.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt::Write;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::ingame::{GetUpRequest, SelectEntityRequest, TeleportRequest};
use packets::agent::siege::SiegeUpdate;
use packets::agent::siege_request::{
    SiegeAsk, SiegeDone, SiegeRequest, SiegeResponse, SiegeReturnRequest,
};
use packets::region::{region_id, REGION_SIZE};
use packets::Packet;
use serde::Deserialize;
use serde_json::Value;

use crate::ablauf::{refusal, Board, Count, WITHIN};
use crate::fight::{ask, place};
use crate::groups::{refused, sends, Goes, WAITS};
use crate::matches::{apart, foot, nearest, At, Map, LEVEL, NEAR, REACHED};

/// How often a bot looks where it is and what it does next. Where everybody is, is a second old.
const LOOKS: Duration = Duration::from_secs(2);
/// A war puts everybody out who does not hold the fortress 5 seconds after it began.
const OUSTED: Duration = Duration::from_secs(8);
/// For so long nobody gets in who was put out when the fortress fell.
const SHUT: Duration = Duration::from_secs(305);
/// For so long nobody can strike the heart after the last tower fell.
const SEALED: Duration = Duration::from_secs(181);
/// How near to the building at the gate a bot asks it to let it in.
const ASKS_IN: f64 = 200.0;
/// How far from the middle of a structure its walls may still hold a bot.
const WALLS: f64 = 150.0;
/// From this far off every way nobody walks to the fortress: it is set down before it again.
const FAR: f64 = 3000.0;
/// For so long a bot walks against a barricade.
const AGAINST: Duration = Duration::from_secs(6);
/// Who is so near to the middle of a barricade strikes it, others go before its middle first.
const STRIKES_IN: f64 = 60.0;
/// So near it has come to a point of the ways. Some of them are in narrow places.
const AT_POINT: f64 = 3.0;
/// So often it tries the same way again that it did not get on.
const TRIES: usize = 2;
/// The bit of the war aide among the helpers that a fortress hires.
const AIDE: u8 = 1;
/// For so long a bot strikes at somebody. The server does not say whom it cannot reach.
const FIGHTS: Duration = Duration::from_secs(30);
/// How long a dead bot lies there.
const LIES: Duration = Duration::from_secs(4);

/// The `[siege]` of a scene.
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// By its number in the server's `siegefortress.txt`.
    pub fortress: u32,
    /// So many bots are a guild, the first of them its master. The first guild holds the fortress.
    pub guild: usize,
    /// The model of the NPC that takes the applications for the war.
    pub official: u32,
    pub doors: Vec<Door>,
    /// What is struck down, one after the other. The last one is the heart.
    pub targets: Vec<Target>,
    /// What else nobody gets through while it stands.
    #[serde(default)]
    pub barricades: Vec<Target>,
    pub works: Option<Works>,
    /// The ways from the town to the gates, and those in the fortress.
    pub ways: Vec<Map>,
}

/// What the guild that holds the fortress has built in there before the war.
#[derive(Clone, Debug, Deserialize)]
pub struct Works {
    /// The model of the NPC that hires the war aide, and that of the war aide, who builds.
    pub manager: u32,
    pub aide: u32,
    /// The places of the barricades.
    pub places: Vec<u32>,
}

/// A building before the fortress that leads into it.
#[derive(Clone, Debug, Deserialize)]
pub struct Door {
    /// Its model, a row of `teleportbuilding.txt`.
    pub model: u32,
    /// Where it leads, a number in `teleportdata.txt`.
    pub to: u32,
    /// Where who comes to it arrives: a region and x, y and z in it.
    pub at: (u16, f64, f64, f64),
}

/// A structure, by its number in `eventzonedata.txt`.
#[derive(Clone, Debug, Deserialize)]
pub struct Target {
    pub place: u32,
    pub name: String,
    pub at: (u16, f64, f64, f64),
    /// From where it is struck. Of a gate and a barricade one is before it and one behind it.
    #[serde(default)]
    pub sides: Vec<(u16, f64, f64, f64)>,
    /// Half of its length.
    #[serde(default)]
    pub wide: f64,
}

/// One step of a bot in a siege.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SiegeStep {
    /// The admin socket gives the fortress to the guild of the bot.
    Holds,
    /// The bot goes into the fortress once its guild holds it (0x705D).
    Returns,
    /// The master goes to the NPC that takes the applications, and applies for the attack.
    Applies,
    /// The admin socket sets the bot down before the first gate. For a fortress that is too far
    /// from the town to walk there.
    SetDown,
    /// The bot goes to the nearest gate before the fortress.
    Goes,
    /// The bot walks over the place of a barricade that nobody has built yet, and back.
    Crosses(u32),
    /// The master has the war aide hired and, once all places have been crossed, the barricades
    /// built.
    Builds,
    /// The bot walks against a barricade as soon as it stands, which has to hold it.
    StopsAt(u32),
    /// Once all others are ready for it, a war of so many minutes begins.
    Begins(u32),
    /// The bot is in the war until another guild has the fortress.
    War,
}

impl SiegeStep {
    pub fn within(self) -> Duration {
        match self {
            SiegeStep::Returns | SiegeStep::Goes => Duration::from_secs(900),
            SiegeStep::Crosses(_) | SiegeStep::Builds | SiegeStep::StopsAt(_) => {
                Duration::from_secs(900)
            }
            SiegeStep::Applies => Duration::from_secs(300),
            SiegeStep::Begins(_) => Duration::from_secs(1800),
            SiegeStep::War => Duration::from_secs(4 * 3600),
            _ => WITHIN,
        }
    }
}

pub(crate) fn at((region, x, y, z): (u16, f64, f64, f64)) -> At {
    let [x, z] = place(region, x, z);
    [x, y, z]
}

impl Target {
    fn spots(&self) -> Vec<At> {
        let spots = self.sides.iter().copied().map(at).collect::<Vec<At>>();
        if spots.is_empty() {
            vec![at(self.at)]
        } else {
            spots
        }
    }
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let is_whole = self.guild > 0 && !self.doors.is_empty() && !self.targets.is_empty();
        let has_ways = !self.ways.is_empty();
        if is_whole && has_ways {
            Ok(())
        } else {
            Err("siege: a guild, a door, a target and a way or more".to_owned())
        }
    }

    fn heart(&self) -> At {
        at(self.targets[self.targets.len() - 1].at)
    }

    /// Whether `place` is in the fortress: its heart is nearer than every gate before it.
    fn is_inside(&self, place: At) -> bool {
        let heart = apart(place, self.heart());
        let mut doors = self.doors.iter();
        doors.all(|door| heart < apart(place, at(door.at)))
    }

    /// The ways that pass nearest to `place`.
    fn ways(&self, place: At) -> &Map {
        nearest(self.ways.iter(), |map| map.off(place)).expect("a siege has ways")
    }

    fn all(&self) -> impl Iterator<Item = &Target> {
        self.targets.iter().chain(&self.barricades)
    }

    /// Before and behind what is at `place`.
    fn sides(&self, place: u32) -> Result<[At; 2], String> {
        let its = self.all().find(|its| its.place == place);
        match its.map(|its| &its.sides[..]) {
            Some(&[before, behind]) => Ok([at(before), at(behind)]),
            _ => Err(format!("the scene has no two sides of {place}")),
        }
    }
}

/// What a bot does in the war, one line each in the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Deed {
    Enters,
    Returns,
    Dies,
}

/// Where a bot did not get on: a region, the ten units of x and z in it, and where it went.
type Halt = (u16, i32, i32, String);

/// The war for the fortress, as all bots of the scene know it together.
#[derive(Default)]
pub struct Sieges {
    pub rules: Option<Rules>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// The NPCs by their models, and the characters by their unique ids.
    npcs: HashMap<u32, (u32, At)>,
    players: HashMap<u32, At>,
    /// The buildings before the fortress by their models.
    doors: HashMap<u32, (u32, At)>,
    /// The unique ids of the structures by their places, and whether they stand.
    uids: HashMap<u32, u32>,
    stands: HashMap<u32, bool>,
    /// The bots that are ready for the war.
    ready: BTreeSet<usize>,
    began: Option<Instant>,
    /// When the last tower fell.
    bare: Option<Instant>,
    /// When another guild took the fortress, and the name of its master.
    taken: Option<(Instant, String)>,
    ended: bool,
    fell: BTreeMap<u32, Duration>,
    deeds: BTreeMap<Deed, Count>,
    halts: BTreeMap<Halt, (usize, BTreeSet<usize>)>,
    walls: usize,
    /// Who went through what stands: how often, by its place.
    through: BTreeMap<u32, usize>,
    /// The places of barricades that a bot walked over before they were built, and how many bots
    /// each held after that.
    crossed: BTreeSet<u32>,
    held: BTreeMap<u32, usize>,
}

/// A character, an NPC or a monster in an answer of the admin socket.
#[derive(Deserialize)]
pub(crate) struct Row {
    pub(crate) uid: u32,
    #[serde(rename = "ref", default)]
    pub(crate) model: u32,
    region: u16,
    x: f64,
    y: f64,
    z: f64,
    /// Which copy of the world it is in.
    #[serde(default)]
    pub(crate) layer: u32,
    #[serde(default)]
    pub(crate) hp: u32,
}

impl Row {
    pub(crate) fn at(&self) -> At {
        at((self.region, self.x, self.y, self.z))
    }
}

impl Sieges {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().expect("what is known of the siege")
    }

    /// Asks the admin socket every second where everybody is.
    pub fn watch(&self, socket: &str) -> Result<(), String> {
        let rows = |command: &str| rows(command, ask(socket, command)?);
        let npcs = rows("npcs")?.into_iter();
        self.known().npcs = npcs
            .map(|npc| (npc.model, (npc.uid, npc.at())))
            .collect();
        loop {
            let players = rows("players")?.into_iter();
            let players = players.map(|one| (one.uid, one.at()));
            self.moves(players.collect());
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Everybody is where `players` says now, and has gone there from where it was.
    fn moves(&self, players: HashMap<u32, At>) {
        let Some(rules) = &self.rules else {
            return;
        };
        let mut known = self.known();
        for target in rules.all() {
            if known.stands.get(&target.place) != Some(&true) {
                continue;
            }
            let passed = players.iter().filter(|(uid, now)| {
                let was = known.players.get(uid);
                was.is_some_and(|was| passes(*was, **now, target))
            });
            let passed = passed.count();
            if passed > 0 {
                *known.through.entry(target.place).or_default() += passed;
            }
        }
        known.players = players;
    }

    /// Whether the fortress was taken so long ago that every bot is done with the war.
    pub fn is_over(&self, now: Instant) -> bool {
        let known = self.known();
        let taken = known.taken.as_ref();
        taken.is_some_and(|(when, _)| now > *when + OUSTED + 2 * LOOKS)
    }

    /// What the server told one bot about the fortress.
    fn hears(&self, now: Instant, update: SiegeUpdate) {
        let Some(rules) = &self.rules else {
            return;
        };
        let mut known = self.known();
        match update {
            SiegeUpdate::WarBegins => {
                known.began.get_or_insert(now);
            }
            SiegeUpdate::WarEnds => known.ended = known.began.is_some(),
            SiegeUpdate::Taken {
                fortress_id,
                master,
                ..
            } if fortress_id == rules.fortress && known.began.is_some() => {
                if known.taken.is_none() {
                    let heart = rules.targets[rules.targets.len() - 1].place;
                    known.falls(now, heart);
                    known.taken = Some((now, master));
                }
            }
            SiegeUpdate::SealBroken { fortress_id } if fortress_id == rules.fortress => {
                known.bare.get_or_insert(now);
            }
            SiegeUpdate::StructureChanged {
                fortress_id,
                uid,
                place,
                state,
                ..
            } if fortress_id == rules.fortress => {
                known.uids.insert(place, uid);
                known.stands.insert(place, state == 0);
                if state & 1 != 0 {
                    known.falls(now, place);
                }
            }
            SiegeUpdate::Structures {
                fortress_id,
                structures,
            } if fortress_id == rules.fortress => {
                // Where nothing is built, it names nothing.
                let places = rules.all().map(|its| (its.place, false));
                let stand = structures
                    .iter()
                    .map(|one| (one.place, one.state == 0 && one.hp > 0));
                known.stands = places.chain(stand).collect();
            }
            _ => {}
        }
    }

    /// Looks in a spawn packet for the buildings and the structures of the siege.
    fn sees(&self, data: &[u8]) {
        let Some(rules) = &self.rules else {
            return;
        };
        let doors = rules.doors.iter().filter_map(|door| {
            let (uid, its) = building(data, door.model, door.at.0)?;
            Some((door.model, (uid, its)))
        });
        let doors: Vec<(u32, (u32, At))> = doors.collect();
        let uids = rules
            .all()
            .filter_map(|its| Some((its.place, structure(data, its)?)));
        let uids: Vec<(u32, u32)> = uids.collect();
        if !doors.is_empty() || !uids.is_empty() {
            let mut known = self.known();
            known.doors.extend(doors);
            known.uids.extend(uids);
        }
    }

    /// The account of the siege. Whether another guild took the fortress, and nobody went through
    /// what stood; true without a siege.
    pub fn print(&self, board: &Board) -> bool {
        let Some(rules) = &self.rules else {
            return true;
        };
        let (known, id) = (self.known(), rules.fortress);
        let name = |place: u32| {
            let its = rules.all().find(|its| its.place == place);
            its.map_or_else(|| place.to_string(), |its| format!("{} {place}", its.name))
        };
        for (deed, count) in &known.deeds {
            println!("siege {id} {deed:?}: {count}");
        }
        for ((region, x, z, whither), (times, bots)) in &known.halts {
            println!(
                "siege {id} halt: region {region} x {x} z {z}, on the way to {whither}: \
                 {times} times, bots {bots:?}"
            );
        }
        println!("siege {id}: {} times a wall stopped a bot", known.walls);
        for (place, bots) in &known.held {
            let was = match known.crossed.contains(place) {
                true => "crossed before it was built",
                false => "never crossed before",
            };
            println!("siege {id} held {bots} bots at {}, {was}", name(*place));
        }
        for (place, times) in &known.through {
            println!("siege {id} WENT THROUGH {}: {times} times", name(*place));
        }
        let mut fell: Vec<(&u32, &Duration)> = known.fell.iter().collect();
        fell.sort_by_key(|(_, after)| **after);
        let line = fell.iter().fold(String::new(), |mut line, (place, after)| {
            let _ = write!(line, " {} after {} s,", name(**place), after.as_secs());
            line
        });
        println!("siege {id} fell:{line} of {}", rules.targets.len());
        let taken = known.taken.as_ref().zip(known.began);
        match taken {
            Some(((when, master), began)) => {
                let guild = board.named(master).map(|bot| bot / rules.guild);
                let after = when.saturating_duration_since(began).as_secs();
                println!("siege {id}: TAKEN by guild {guild:?} ({master}) after {after} s");
            }
            None if known.began.is_some() => println!("siege {id}: NOT TAKEN"),
            None => println!("siege {id}: NOT TAKEN, the war did not begin"),
        }
        taken.is_some() && known.through.is_empty()
    }
}

impl Known {
    fn falls(&mut self, now: Instant, place: u32) {
        let after = self.began.map(|began| now.saturating_duration_since(began));
        self.fell.entry(place).or_insert(after.unwrap_or_default());
    }

    fn has(&mut self, deed: Deed, how: Result<Duration, String>) {
        self.deeds.entry(deed).or_default().add(how);
    }

    fn halts(&mut self, bot: usize, from: At, whither: &str) {
        let size = f64::from(REGION_SIZE);
        let region = region_id((from[0] / size) as u8, (from[2] / size) as u8);
        let tens = |units: f64| (units % size / 10.0) as i32 * 10;
        let halt = (region, tens(from[0]), tens(from[2]), whither.to_owned());
        let (times, bots) = self.halts.entry(halt).or_default();
        *times += 1;
        bots.insert(bot);
    }

    /// The barricade that stands and can hold who is `here`.
    fn bars(&self, rules: &Rules, here: At) -> Option<u32> {
        let stand = rules.barricades.iter();
        let stand =
            stand.filter(|its| its.sides.len() == 2 && self.stands.get(&its.place) == Some(&true));
        let can = stand.filter(|its| {
            let middle = at(its.at);
            let is_near = apart(here, middle) <= its.wide + 2.0 * REACHED;
            is_near && (here[1] - middle[1]).abs() < LEVEL
        });
        Some(nearest(can, |its| apart(here, at(its.at)))?.place)
    }
}

pub(crate) fn rows(command: &str, mut answer: Value) -> Result<Vec<Row>, String> {
    serde_json::from_value(answer[command].take()).map_err(|e| format!("{command}: {e}"))
}

/// Whether who went from `was` to `now` in a second went through `its` place: across it, or past
/// its middle if the scene does not say where its sides are.
pub(crate) fn passes(was: At, now: At, its: &Target) -> bool {
    let is_step = (20.0..250.0).contains(&apart(was, now));
    let on = match its.sides.len() {
        2 => crossing(was, now, its),
        _ => Some(foot(was, now, at(its.at))),
    };
    let is_between = |on: At| apart(was, on) > 8.0 && apart(now, on) > 8.0;
    is_step && on.is_some_and(|on| is_between(on) && is_on(on, its, its.wide.max(10.0)))
}

/// Where the straight way from `from` to `to` crosses the line of `its` place, which lies between
/// its two sides.
fn crossing(from: At, to: At, its: &Target) -> Option<At> {
    let [before, behind] = its.sides[..] else {
        return None;
    };
    let (before, behind, middle) = (at(before), at(behind), at(its.at));
    let (x, z) = (behind[0] - before[0], behind[2] - before[2]);
    let over = |to: At| ((to[0] - middle[0]) * x + (to[2] - middle[2]) * z) / x.hypot(z);
    let (start, end) = (over(from), over(to));
    let part = start / (start - end);
    let on = [0, 1, 2].map(|axis| from[axis] + (to[axis] - from[axis]) * part);
    (start * end < 0.0).then_some(on)
}

/// Whether `on` is on the level of `its` place and not `wide` from its middle.
fn is_on(on: At, its: &Target, wide: f64) -> bool {
    let middle = at(its.at);
    apart(on, middle) < wide && (on[1] - middle[1]).abs() < LEVEL
}

pub(crate) fn number(data: &[u8], from: usize) -> Option<u32> {
    let four = data.get(from..from + 4)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

fn short(data: &[u8], from: usize) -> Option<u16> {
    let two = data.get(from..from + 2)?;
    Some(u16::from_le_bytes(two.try_into().ok()?))
}

fn float(data: &[u8], from: usize) -> Option<f64> {
    number(data, from).map(|bits| f64::from(f32::from_bits(bits)))
}

/// A region and x, y and z in it, as an entity has them in a spawn packet.
pub(crate) fn spot(data: &[u8], from: usize) -> Option<(u16, f64, f64, f64)> {
    let of = |nth: usize| float(data, from + 2 + 4 * nth);
    Some((short(data, from)?, of(0)?, of(1)?, of(2)?))
}

/// The unique id and the place of the building of the `model` in a spawn packet: its model, its
/// id, and where it is.
pub(crate) fn building(data: &[u8], model: u32, region: u16) -> Option<(u32, At)> {
    (0..data.len()).find_map(|from| {
        let is_it = number(data, from)? == model && near(short(data, from + 8)?, region);
        let its = || Some((number(data, from + 4)?, at(spot(data, from + 8)?)));
        is_it.then(its).flatten()
    })
}

/// Whether two regions are one or next to each other.
fn near(a: u16, b: u16) -> bool {
    let [[x, z], [u, v]] = [a, b].map(|region| region.to_le_bytes());
    x.abs_diff(u) <= 1 && z.abs_diff(v) <= 1
}

/// The unique id of a structure in a spawn packet: its model, its HP, its place, its state, its
/// id, and where it is.
fn structure(data: &[u8], its: &Target) -> Option<u32> {
    (8..data.len()).find_map(|from| {
        let (region, x, _, z) = its.at;
        let is_it = number(data, from)? == its.place && short(data, from + 10)? == region;
        let (_, east, _, north) = is_it.then(|| spot(data, from + 10)).flatten()?;
        let is_there = (east - x).abs() < 2.0 && (north - z).abs() < 2.0;
        is_there.then(|| number(data, from + 6)).flatten()
    })
}

/// The way of a bot to one of some places.
#[derive(Default)]
pub(crate) struct Route {
    /// The points that it has not come to yet.
    points: VecDeque<At>,
    spots: Vec<At>,
    /// How far it is from the last point to the nearest of the places.
    rest: f64,
    /// Where it was when it was last asked for, and how often it has not got on since.
    was: Option<At>,
    tries: usize,
}

impl Route {
    /// Where who is `here` goes next on the way along `map` to the nearest of `spots`, `None` once
    /// it is there.
    pub(crate) fn next(&mut self, map: &Map, here: At, spots: &[At]) -> Option<At> {
        let was = self.was.replace(here);
        let is_held = !self.points.is_empty() && was.is_some_and(|was| apart(was, here) < 1.0);
        self.tries = if is_held { self.tries + 1 } else { 0 };
        let short = |from: At| {
            spots
                .iter()
                .map(|spot| apart(from, *spot))
                .fold(f64::MAX, f64::min)
        };
        let strays = self.points.is_empty() && short(here) > self.rest + WALLS;
        if self.spots != spots || strays || is_held {
            self.points = plan(map, here, spots, self.tries);
            self.spots = spots.to_vec();
            self.rest = self.points.back().map_or(0.0, |last| short(*last));
        }
        while (self.points.front()).is_some_and(|point| apart(*point, here) <= AT_POINT) {
            self.points.pop_front();
        }
        self.points.front().copied()
    }
}

/// The points of `map` on the shortest way from `here` to one of `spots`. Who has not got on
/// `tries` times goes to one after another of the points around it first.
fn plan(map: &Map, here: At, spots: &[At], tries: usize) -> VecDeque<At> {
    let points: Vec<At> = (0..map.points.len()).map(|point| map.at(point)).collect();
    let off = |a: At, b: At| apart(a, b) + (a[1] - b[1]).abs();
    let mut far = vec![f64::MAX; points.len()];
    let mut next = vec![None; points.len()];
    for spot in spots {
        let ends = 0..points.len();
        if let Some(end) = nearest(ends, |point| off(points[*point], *spot)) {
            far[end] = off(points[end], *spot);
        }
    }
    for _ in &points {
        for &[a, b] in &map.links {
            let long = apart(points[a], points[b]);
            for (from, to) in [(a, b), (b, a)] {
                if far[to] + long < far[from] {
                    (far[from], next[from]) = (far[to] + long, Some(to));
                }
            }
        }
    }
    let first = if tries < TRIES {
        let beside = |link: &&[usize; 2]| off(foot(points[link[0]], points[link[1]], here), here);
        let link = nearest(map.links.iter(), beside).into_iter().flatten();
        nearest(link.copied(), |end| apart(here, points[*end]) + far[*end])
    } else {
        let others = (0..points.len()).filter(|point| apart(points[*point], here) > REACHED);
        let mut others: Vec<usize> = others.collect();
        others.sort_by(|a, b| off(points[*a], here).total_cmp(&off(points[*b], here)));
        let turn = (tries - TRIES) % others.len().max(1);
        others.get(turn).copied()
    };
    let way = std::iter::successors(first, |point| next[*point]);
    way.map(|point| points[point]).collect()
}

/// One bot in the siege.
pub struct Siege {
    me: usize,
    board: Arc<Board>,
    doing: Option<SiegeStep>,
    route: Route,
    /// When it looks again.
    again: Option<Instant>,
    /// Since when it is dead.
    died: Option<Instant>,
    /// Where it set out from last, for where and for what.
    sent: Option<(At, At, String)>,
    /// When it asked to be let in, and whether it has been inside since.
    asked: Option<Instant>,
    /// When it asked to come into the fortress of its guild.
    returned: Option<Instant>,
    /// Whom it strikes, each with how far it is.
    foes: Vec<(u32, f64)>,
    /// Since when each bot of the other guild has been near.
    met: HashMap<u32, Instant>,
    /// The NPC it has selected.
    selected: Option<u32>,
    /// Whether the war aide is hired, and how many barricades are built.
    hires: bool,
    built: usize,
    /// How often it has come to a side of the place it crosses.
    legs: usize,
    /// Since when it walks against a barricade.
    against: Option<Instant>,
    /// The barricade that stopped it in the war.
    barred: Option<u32>,
}

impl Siege {
    pub fn new(me: usize, board: &Arc<Board>) -> Siege {
        Siege {
            me,
            board: Arc::clone(board),
            doing: None,
            route: Route::default(),
            again: None,
            died: None,
            sent: None,
            asked: None,
            returned: None,
            foes: Vec::new(),
            met: HashMap::new(),
            selected: None,
            hires: false,
            built: 0,
            legs: 0,
            against: None,
            barred: None,
        }
    }

    /// Whom the bot strikes, `None` while no war tells it.
    pub fn foes(&self) -> Option<Vec<(u32, f64)>> {
        (self.doing == Some(SiegeStep::War)).then(|| self.foes.clone())
    }

    /// The bot takes `step` on.
    pub fn begin(&mut self, step: SiegeStep) -> Goes {
        self.doing = Some(step);
        self.again = None;
        self.sent = None;
        self.legs = 0;
        self.against = None;
        let goes = self.asks(step).unwrap_or_else(Goes::Not);
        self.ends(goes)
    }

    fn asks(&mut self, step: SiegeStep) -> Result<Goes, String> {
        let board = Arc::clone(&self.board);
        let rules = board
            .siege
            .rules
            .as_ref()
            .ok_or("the scene has no [siege]")?;
        let fortress_id = rules.fortress;
        match step {
            SiegeStep::Holds => {
                let own = self.uid().ok_or("not in the world")?;
                let command = format!("fortress {fortress_id} {own}");
                let answer = self.board.admin.ask(&command)?;
                match answer["error"].as_str() {
                    Some(why) => Err(why.to_owned()),
                    None => Ok(Goes::Done),
                }
            }
            SiegeStep::SetDown => {
                let own = self.uid().ok_or("not in the world")?;
                let (region, x, y, z) = rules.doors[0].at;
                // Not all in one place.
                let aside = (self.me % 8) as f64 * 6.0;
                let command = format!("teleport {own} {region} {} {y} {z}", x + aside);
                let answer = self.board.admin.ask(&command)?;
                let why = answer["error"].as_str();
                why.map_or(Ok(Goes::Done), |why| Err(why.to_owned()))
            }
            SiegeStep::War => {
                board.siege.known().ready.insert(self.me);
                Ok(WAITS)
            }
            _ => Ok(WAITS),
        }
    }

    /// A step that is over is not taken any more.
    fn ends(&mut self, goes: Goes) -> Goes {
        if !matches!(goes, Goes::On(_)) {
            self.doing = None;
            self.foes.clear();
        }
        goes
    }

    fn uid(&self) -> Option<u32> {
        self.board.who(self.me)?.0
    }

    /// A packet came in.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &[u8]) -> Goes {
        if self.board.siege.rules.is_none() {
            return WAITS;
        }
        match opcode {
            0x3015 | 0x3019 => self.board.siege.sees(data),
            0x3011 => {
                if self.doing == Some(SiegeStep::War) {
                    self.board.siege.known().has(Deed::Dies, Ok(Duration::ZERO));
                }
                self.died.get_or_insert(now);
            }
            0x3020 => self.died = None,
            0xB023 if number(data, 0) == self.uid() && self.sent.is_some() => {
                self.board.siege.known().walls += 1;
            }
            0x385F => {
                let read = Packet::deserialize(opcode, Bytes::copy_from_slice(data));
                if let Ok(Packet::SiegeUpdate(update)) = read {
                    let begins = matches!(self.doing, Some(SiegeStep::Begins(_)));
                    let is_begun = begins && update == SiegeUpdate::WarBegins;
                    self.board.siege.hears(now, update);
                    if is_begun {
                        return self.ends(Goes::Done);
                    }
                }
            }
            0xB045 if self.is_asking() => {
                if let [2, lo, hi, ..] = data {
                    return self.ends(refused(u16::from_le_bytes([*lo, *hi])));
                }
                self.selected = number(data, 1);
                self.again = None;
            }
            0xB05E if self.is_asking() => {
                let read = Packet::deserialize(opcode, Bytes::copy_from_slice(data));
                let goes = match read {
                    Ok(Packet::SiegeResponse(SiegeResponse::Done(done))) => self.gets(&done),
                    Ok(Packet::SiegeResponse(SiegeResponse::Refused { error_code, .. })) => {
                        refused(error_code)
                    }
                    _ => Goes::Not("another answer".to_owned()),
                };
                return self.ends(goes);
            }
            0xB05D => {
                if let [2, lo, hi, ..] = data {
                    let code = u16::from_le_bytes([*lo, *hi]);
                    self.has(Deed::Returns, Err(refusal(code)));
                }
            }
            0xB05A => {
                if let [2, lo, hi, ..] = data {
                    let code = u16::from_le_bytes([*lo, *hi]);
                    // 1 is no refusal: who gets in is told so too.
                    if code != 1 && self.asked.take().is_some() {
                        self.has(Deed::Enters, Err(refusal(code)));
                    }
                }
            }
            _ => {}
        }
        WAITS
    }

    /// Whether its step asks an NPC of the siege for something.
    fn is_asking(&self) -> bool {
        matches!(self.doing, Some(SiegeStep::Applies | SiegeStep::Builds))
    }

    /// An NPC did what it was asked for.
    fn gets(&mut self, done: &SiegeDone) -> Goes {
        self.again = None;
        match (self.doing, done) {
            (Some(SiegeStep::Applies), SiegeDone::Applied { .. }) => return Goes::Done,
            (Some(SiegeStep::Builds), SiegeDone::HelpersHired { .. }) => self.hires = true,
            (Some(SiegeStep::Builds), SiegeDone::Built { .. }) => self.built += 1,
            _ => return Goes::Not("another answer".to_owned()),
        }
        WAITS
    }

    fn has(&self, deed: Deed, how: Result<Duration, String>) {
        self.board.siege.known().has(deed, how);
    }

    /// What it does now, as far as its step asks for more than one answer.
    pub fn again(&mut self, now: Instant) -> Goes {
        let Some(step) = self.doing.filter(|_| self.again.is_none_or(|at| at <= now)) else {
            return WAITS;
        };
        self.again = Some(now + LOOKS);
        if let Some(since) = self.died {
            self.foes.clear();
            self.sent = None;
            // It asks again after a while, should it still lie there.
            if now >= since + LIES {
                self.died = Some(now);
                return sends(GetUpRequest::return_to_town());
            }
            return WAITS;
        }
        let board = Arc::clone(&self.board);
        let Some(rules) = &board.siege.rules else {
            return WAITS;
        };
        let own = self.uid();
        let here = own.and_then(|uid| board.siege.known().players.get(&uid).copied());
        let Some(here) = here else {
            return WAITS;
        };
        self.counts_halt(here);
        let goes = match step {
            SiegeStep::Goes => self.comes_to_gate(rules, here),
            SiegeStep::Returns if rules.is_inside(here) => {
                self.comes_in(now);
                Goes::Done
            }
            SiegeStep::Returns => self.goes_home(now, rules, LOOKS * 4),
            SiegeStep::Applies => {
                let (fortress_id, side) = (rules.fortress, 0);
                let ask = SiegeAsk::Apply { fortress_id, side };
                self.asks_npc(rules, here, rules.official, ask)
            }
            SiegeStep::Crosses(place) => self.crosses(rules, here, place),
            SiegeStep::Builds => self.builds(rules, here),
            SiegeStep::StopsAt(place) => self.stops_at(now, rules, here, place),
            SiegeStep::Begins(minutes) => self.begins(minutes),
            SiegeStep::War => self.wars(now, rules, here),
            _ => WAITS,
        };
        self.ends(goes)
    }

    /// It set out from where it still is.
    fn counts_halt(&mut self, here: At) {
        let Some((from, to, whither)) = self.sent.take() else {
            return;
        };
        if apart(from, here) >= 1.0 || apart(here, to) <= REACHED {
            return;
        }
        let mut known = self.board.siege.known();
        let rules = self.board.siege.rules.as_ref();
        self.barred = rules.and_then(|rules| known.bars(rules, here));
        if self.barred.is_none() {
            known.halts(self.me, here, &whither);
        }
    }

    /// It is in the fortress: how long that took since it asked.
    fn comes_in(&mut self, now: Instant) {
        let took = |since: Instant| Ok(now.saturating_duration_since(since));
        if let Some(since) = self.asked.take() {
            self.has(Deed::Enters, took(since));
        }
        if let Some(since) = self.returned.take() {
            self.has(Deed::Returns, took(since));
        }
    }

    /// The first bot begins the war when the others are ready for it.
    fn begins(&mut self, minutes: u32) -> Goes {
        let bots = self.board.bots();
        let ready = self.board.siege.known().ready.len();
        if ready + 1 < bots {
            return WAITS;
        }
        // The server says that it began to everybody (0x385F).
        self.again = Some(Instant::now() + Duration::from_secs(30));
        match self.board.admin.ask(&format!("war {minutes}")) {
            Ok(answer) => match answer["error"].as_str() {
                Some(why) => Goes::Not(why.to_owned()),
                None => WAITS,
            },
            Err(why) => Goes::Not(why),
        }
    }

    /// To the NPC of this model, and there it asks once: an NPC does nothing for whoever has not
    /// selected it.
    fn asks_npc(&mut self, rules: &Rules, here: At, model: u32, ask: SiegeAsk) -> Goes {
        let npc = self.board.siege.known().npcs.get(&model).copied();
        let Some((target, its)) = npc else {
            return Goes::Not(format!("no NPC {model}"));
        };
        if apart(here, its) > 2.0 * REACHED {
            return self.goes(rules, here, its, &format!("the NPC {model}"));
        }
        self.again = Some(Instant::now() + WITHIN);
        if self.selected != Some(target) {
            return sends(SelectEntityRequest { unique_id: target });
        }
        sends(SiegeRequest { target, ask })
    }

    fn builds(&mut self, rules: &Rules, here: At) -> Goes {
        let Some(works) = &rules.works else {
            return Goes::Not("the scene has no [siege.works]".to_owned());
        };
        let fortress_id = rules.fortress;
        if !self.hires {
            let hired = AIDE;
            let ask = SiegeAsk::HireHelpers { fortress_id, hired };
            return self.asks_npc(rules, here, works.manager, ask);
        }
        let Some(&place) = works.places.get(self.built) else {
            return Goes::Done;
        };
        let known = self.board.siege.known();
        let is_crossed = works
            .places
            .iter()
            .all(|place| known.crossed.contains(place));
        drop(known);
        if !is_crossed {
            return WAITS;
        }
        let ask = SiegeAsk::Build { fortress_id, place };
        self.asks_npc(rules, here, works.aide, ask)
    }

    /// From before the place to behind it, and back.
    fn crosses(&mut self, rules: &Rules, here: At, place: u32) -> Goes {
        let [before, behind] = match rules.sides(place) {
            Ok(sides) => sides,
            Err(why) => return Goes::Not(why),
        };
        let side = |legs: usize| if legs == 1 { behind } else { before };
        if apart(here, side(self.legs)) <= REACHED {
            self.legs += 1;
        }
        let to = side(self.legs);
        match self.legs {
            0 => self.goes(rules, here, to, &format!("the place {place}")),
            1 | 2 => {
                self.sent = Some((here, to, format!("the other side of the place {place}")));
                sends(rules.ways(here).request(to))
            }
            _ => {
                self.board.siege.known().crossed.insert(place);
                Goes::Done
            }
        }
    }

    fn stops_at(&mut self, now: Instant, rules: &Rules, here: At, place: u32) -> Goes {
        let [before, behind] = match rules.sides(place) {
            Ok(sides) => sides,
            Err(why) => return Goes::Not(why),
        };
        let Some(since) = self.against else {
            let stands = self.board.siege.known().stands.get(&place).copied();
            if stands != Some(true) {
                return WAITS;
            }
            if apart(here, before) > REACHED {
                return self.goes(rules, here, before, &format!("the place {place}"));
            }
            self.against = Some(now);
            return sends(rules.ways(here).request(behind));
        };
        if now < since + AGAINST {
            return WAITS;
        }
        if apart(here, behind) < apart(here, before) {
            return Goes::Not(format!("{place} let it through"));
        }
        let mut known = self.board.siege.known();
        *known.held.entry(place).or_default() += 1;
        Goes::Done
    }

    /// To the nearest gate before the fortress.
    fn comes_to_gate(&mut self, rules: &Rules, here: At) -> Goes {
        let Some(door) = nearest(rules.doors.iter(), |door| apart(here, at(door.at))) else {
            return WAITS;
        };
        let to = at(door.at);
        if apart(here, to) <= 4.0 * REACHED {
            return Goes::Done;
        }
        self.goes(rules, here, to, &format!("the gate {}", door.model))
    }

    /// It goes on along the ways to the nearest of `spots`, `None` once it is there.
    fn walks(&mut self, rules: &Rules, here: At, spots: &[At], whither: &str) -> Option<Goes> {
        let map = rules.ways(here);
        let next = self.route.next(map, here, spots)?;
        self.sent = Some((here, next, whither.to_owned()));
        Some(sends(map.request(next)))
    }

    /// It goes on to `to`, and straight to it on the last part of the way.
    fn goes(&mut self, rules: &Rules, here: At, to: At, whither: &str) -> Goes {
        if let Some(goes) = self.walks(rules, here, &[to], whither) {
            return goes;
        }
        self.sent = Some((here, to, whither.to_owned()));
        sends(rules.ways(here).request(to))
    }

    fn wars(&mut self, now: Instant, rules: &Rules, here: At) -> Goes {
        self.foes.clear();
        let board = Arc::clone(&self.board);
        let guild = self.me / rules.guild;
        let (began, ended, taken) = {
            let known = board.siege.known();
            (known.began, known.ended, known.taken.clone())
        };
        if ended {
            return Goes::Not("the war ended and nobody took it".to_owned());
        }
        if let Some((when, _)) = taken {
            // So much longer it stands there, for what the server says to all behind it.
            return if now >= when + OUSTED {
                Goes::Done
            } else {
                WAITS
            };
        }
        if rules.is_inside(here) {
            self.comes_in(now);
            return self.storms(now, rules, here, guild);
        }
        if guild == 0 {
            return self.goes_home(now, rules, SHUT);
        }
        let is_open = began.is_some_and(|began| now >= began + OUSTED);
        if !is_open {
            return WAITS;
        }
        let door = at(rules.doors[0].at);
        if apart(here, door) > FAR && rules.ways.iter().all(|map| map.off(door) > FAR) {
            let set_down = self.asks(SiegeStep::SetDown);
            return set_down.map_or_else(Goes::Not, |_| WAITS);
        }
        self.goes_in(now, rules, here)
    }

    /// Who holds the fortress gets back into it once in ten minutes. It asks every `each`.
    fn goes_home(&mut self, now: Instant, rules: &Rules, each: Duration) -> Goes {
        if self.returned.is_some_and(|since| now < since + each) {
            return WAITS;
        }
        self.returned = Some(now);
        let fortress_id = rules.fortress;
        sends(SiegeReturnRequest { fortress_id })
    }

    /// Before the fortress: to the building at the nearest gate, which lets it in.
    fn goes_in(&mut self, now: Instant, rules: &Rules, here: At) -> Goes {
        let Some(door) = nearest(rules.doors.iter(), |door| apart(here, at(door.at))) else {
            return WAITS;
        };
        let whither = format!("the gate {}", door.model);
        let known = self.board.siege.known().doors.get(&door.model).copied();
        let Some((npc_unique_id, its)) = known else {
            return self.goes(rules, here, at(door.at), &whither);
        };
        if apart(here, its) > ASKS_IN {
            let arrives = at(door.at);
            if apart(here, arrives) > 4.0 * REACHED && apart(here, arrives) < apart(here, its) {
                return self.goes(rules, here, arrives, &whither);
            }
            self.sent = Some((here, its, whither));
            return sends(rules.ways(here).request(its));
        }
        if self
            .asked
            .is_some_and(|since| now < since + Duration::from_secs(10))
        {
            return WAITS;
        }
        if self.asked.replace(now).is_some() {
            self.has(Deed::Enters, Err("no answer".to_owned()));
        }
        sends(TeleportRequest {
            npc_unique_id,
            kind: 2,
            destination_id: Some(door.to),
            extra: None,
        })
    }

    /// In the fortress: it strikes who is near and no friend, or what stands on its way, and the
    /// guild that holds the fortress waits for them there.
    fn storms(&mut self, now: Instant, rules: &Rules, here: At, guild: usize) -> Goes {
        let mut near = self.near(rules, here, guild);
        let since = |uid| (uid, self.met.get(&uid).copied().unwrap_or(now));
        self.met = near.iter().map(|(uid, _)| since(*uid)).collect();
        near.retain(|(uid, _)| now < self.met[uid] + FIGHTS);
        if !near.is_empty() {
            self.route = Route::default();
            self.foes = near;
            return WAITS;
        }
        if let Some(goes) = self.clears(rules, here, guild) {
            return goes;
        }
        let known = self.board.siege.known();
        let stands = |its: &&Target| known.stands.get(&its.place) != Some(&false);
        let (heart, others) = rules.targets.split_last().expect("a siege has targets");
        let target = others.iter().find(stands);
        let is_sealed = known.bare.is_some_and(|since| now < since + SEALED);
        let target = target.unwrap_or(heart);
        let uid = known.uids.get(&target.place).copied();
        drop(known);
        let (to, whither) = (at(target.at), format!("{} {}", target.name, target.place));
        if let Some(goes) = self.walks(rules, here, &target.spots(), &whither) {
            return goes;
        }
        if guild == 0 {
            return WAITS;
        }
        if uid.is_none() || apart(here, to) > WALLS {
            self.sent = Some((here, to, format!("{whither}, which it strikes")));
        }
        let Some(uid) = uid else {
            // It has not seen it yet: nearer.
            return sends(rules.ways(here).request(to));
        };
        // The server walks the last part of the way to who is struck.
        if target.place != heart.place || !is_sealed {
            self.foes = vec![(uid, apart(here, to))];
        }
        WAITS
    }

    /// A barricade that stands has stopped it: who attacks goes before its middle and strikes it.
    fn clears(&mut self, rules: &Rules, here: At, guild: usize) -> Option<Goes> {
        let place = self.barred?;
        let known = self.board.siege.known();
        let stands = known.stands.get(&place) == Some(&true);
        let uid = known.uids.get(&place).copied();
        drop(known);
        self.route = Route::default();
        if !stands {
            self.barred = None;
            return None;
        }
        let its = rules.barricades.iter().find(|its| its.place == place)?;
        let far = apart(here, at(its.at));
        if guild == 0 {
            return Some(WAITS);
        }
        let side = rules.sides(place).ok()?.into_iter();
        let side = nearest(side, |side| apart(here, *side))?;
        if far > STRIKES_IN {
            return Some(sends(rules.ways(here).request(side)));
        }
        self.foes = uid.map(|uid| (uid, far)).into_iter().collect();
        Some(WAITS)
    }

    /// The bots of the other guilds that are near, and not behind a gate that is shut.
    fn near(&self, rules: &Rules, here: At, guild: usize) -> Vec<(u32, f64)> {
        let bots = 0..self.board.bots();
        let others = bots.filter(|bot| bot / rules.guild != guild);
        let others = others.filter(|bot| *bot / rules.guild == 0 || guild == 0);
        let uids: Vec<u32> = others.filter_map(|bot| self.board.who(bot)?.0).collect();
        let known = self.board.siege.known();
        let there = uids
            .into_iter()
            .filter_map(|uid| Some((uid, *known.players.get(&uid)?)));
        let there = there.filter(|(_, at)| (at[1] - here[1]).abs() <= LEVEL);
        let stands = |its: &&Target| known.stands.get(&its.place) == Some(&true);
        let shut: Vec<&Target> = rules.all().filter(stands).collect();
        let parts = |its: &Target, at| {
            let on = crossing(here, at, its);
            on.is_some_and(|on| is_on(on, its, NEAR))
        };
        let there = there.filter(|(_, at)| !shut.iter().any(|its| parts(its, *at)));
        let there = there.map(|(uid, at)| (uid, apart(at, here)));
        there.filter(|(_, far)| *far <= NEAR).collect()
    }

    /// The time of its step is up: what it waited for.
    pub fn gives_up(&mut self) -> Option<String> {
        let step = self.doing.take()?;
        self.foes.clear();
        let known = self.board.siege.known();
        Some(match step {
            SiegeStep::Begins(_) => format!("{} bots were ready", known.ready.len()),
            SiegeStep::Goes => "it did not get there".to_owned(),
            SiegeStep::War => "the war goes on".to_owned(),
            _ => "no answer".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::ingame::SelectEntityResponse;
    use packets::agent::siege::{LastName, StructureStatus};
    use serde_json::json;

    use super::*;
    use crate::ablauf::frame;
    use crate::scene::Scene;

    fn fortresses() -> [Rules; 4] {
        let scenes = [
            include_str!("../szenen/festung_hotan.toml"),
            include_str!("../szenen/festung_jangan.toml"),
            include_str!("../szenen/festung_bijeokdan.toml"),
            include_str!("../szenen/festung_jangan_barrikaden.toml"),
        ];
        scenes.map(|scene| Scene::parse(scene).unwrap().siege.unwrap())
    }

    /// The bots `a`, whose guild holds the fortress, and `b` with the unique ids 1 and 2.
    fn bots(rules: Rules) -> ([Siege; 2], Arc<Board>) {
        let mut board = Board::new(2);
        board.siege.rules = Some(Rules { guild: 1, ..rules });
        for (bot, name) in ["a", "b"].into_iter().enumerate() {
            board.enters(bot, name);
            board.is(bot, bot as u32 + 1);
        }
        let board = Arc::new(board);
        ([0, 1].map(|me| Siege::new(me, &board)), board)
    }

    fn hears(bot: &mut Siege, now: Instant, packet: impl Into<Packet>) -> Goes {
        let (opcode, body) = frame(packet);
        bot.hear(now, opcode, &body)
    }

    /// What the bot does next when it finds itself `here`.
    fn looks(bot: &mut Siege, now: &mut Instant, here: At) -> Goes {
        *now += LOOKS;
        let uid = bot.uid().unwrap();
        bot.board.siege.known().players.insert(uid, here);
        bot.again(*now)
    }

    /// The bot is at the NPC with this unique id and asks it for `ask`, once it has selected it.
    fn asks(bot: &mut Siege, now: &mut Instant, target: u32, ask: SiegeAsk) {
        let here = bot.board.siege.known().npcs[&target].1;
        if bot.selected != Some(target) {
            let selects = SelectEntityRequest { unique_id: target };
            assert_eq!(looks(bot, now, here), sends(selects));
            let selected = SelectEntityResponse {
                result: 1,
                unique_id: target,
                tail: Bytes::new(),
            };
            assert_eq!(hears(bot, *now, selected), WAITS);
        }
        let asks = SiegeRequest { target, ask };
        assert_eq!(looks(bot, now, here), sends(asks));
    }

    /// The NPCs of these models have them as their unique ids.
    fn stand_there(board: &Board, models: &[u32], its: At) {
        let npcs = models.iter().map(|model| (*model, (*model, its)));
        board.siege.known().npcs = npcs.collect();
    }

    #[test]
    fn an_attacker_strikes_one_after_the_other_and_the_heart_when_its_seal_is_gone() {
        for rules in fortresses() {
            let ([_, mut bot], board) = bots(rules);
            let rules = board.siege.rules.as_ref().unwrap();
            let (fortress_id, map) = (rules.fortress, rules.ways(rules.heart()));
            let places: Vec<u32> = rules.targets.iter().map(|its| its.place).collect();
            let stand = |place: &u32| StructureStatus {
                place: *place,
                hp: 1,
                ..Default::default()
            };
            let structures = places.iter().map(stand).collect();
            let stand = SiegeUpdate::Structures {
                fortress_id,
                structures,
            };
            board.siege.known().uids = places.iter().map(|place| (*place, *place)).collect();
            let (mut now, mut here) = (Instant::now(), map.at(0));
            bot.begin(SiegeStep::War);
            hears(&mut bot, now, stand);
            hears(&mut bot, now, SiegeUpdate::WarBegins);
            let (mut struck, mut bare) = (Vec::new(), None);
            for _ in 0..500 {
                let goes = looks(&mut bot, &mut now, here);
                let mut points = (0..map.points.len()).map(|point| map.at(point));
                if let Some(next) = points.find(|point| goes == sends(map.request(*point))) {
                    here = next;
                }
                let Some(&(place, _)) = bot.foes().unwrap().first() else {
                    continue;
                };
                struck.push(place);
                if struck.len() == places.len() {
                    break;
                }
                let falls = SiegeUpdate::StructureChanged {
                    fortress_id,
                    uid: place,
                    place,
                    state: 1,
                    guild: LastName::default(),
                };
                hears(&mut bot, now, falls);
                if struck.len() + 1 == places.len() {
                    bare = Some(now);
                    hears(&mut bot, now, SiegeUpdate::SealBroken { fortress_id });
                }
            }
            assert_eq!(struck, places);
            assert!(now >= bare.unwrap() + SEALED);
        }
    }

    #[test]
    fn a_siege_is_won_when_the_fortress_falls_and_nobody_went_through_what_stands() {
        let [rules, ..] = fortresses();
        let (gate, fortress_id) = (rules.targets[0].clone(), rules.fortress);
        let ([mut bot, _], board) = bots(rules);
        let taken = SiegeUpdate::Taken {
            fortress_id,
            guild: String::new(),
            master: "b".to_owned(),
            greeting: String::new(),
            guild_id: 0,
            crest: 0,
            union_id: 0,
            union_crest: 0,
        };
        let now = Instant::now();
        // The guild that holds it before the war has not taken it.
        hears(&mut bot, now, taken.clone());
        hears(&mut bot, now, SiegeUpdate::WarBegins);
        assert!(!board.siege.print(&board));
        assert!(!board.siege.is_over(now + SHUT));
        hears(&mut bot, now, taken);
        assert!(board.siege.print(&board));
        assert!(!board.siege.is_over(now + OUSTED));
        assert!(board.siege.is_over(now + 2 * OUSTED));

        let [before, behind] = [0, 1].map(|side| HashMap::from([(1, gate.spots()[side])]));
        board.siege.moves(before.clone());
        board.siege.moves(behind.clone());
        assert!(board.siege.print(&board), "the gate did not stand");
        board.siege.known().stands.insert(gate.place, true);
        board.siege.moves(before);
        assert!(!board.siege.print(&board));
    }

    #[test]
    fn a_barricade_is_gone_through_between_its_ends_only() {
        let its = Target {
            place: 1,
            name: String::new(),
            at: (25000, 500.0, 0.0, 500.0),
            sides: vec![(25000, 500.0, 0.0, 450.0), (25000, 500.0, 0.0, 550.0)],
            wide: 50.0,
        };
        let goes = |from: [f64; 2], to: [f64; 2]| {
            let [from, to] = [from, to].map(|[x, z]| at((25000, x, 0.0, z)));
            passes(from, to, &its)
        };
        assert!(goes([460.0, 450.0], [530.0, 550.0]));
        assert!(!goes([580.0, 450.0], [580.0, 550.0]), "past its end");
        assert!(!goes([460.0, 480.0], [540.0, 480.0]), "along it");
        assert!(!goes([500.0, 450.0], [500.0, 490.0]), "up to it");
    }

    #[test]
    fn the_master_selects_the_official_before_it_applies() {
        let [rules, ..] = fortresses();
        let (fortress_id, official, side) = (rules.fortress, rules.official, 0);
        let ([mut bot, _], board) = bots(rules);
        stand_there(&board, &[official], [0.0; 3]);
        for (answer, goes) in [
            (
                SiegeResponse::Done(SiegeDone::Applied { fortress_id, side }),
                Goes::Done,
            ),
            (
                SiegeResponse::Refused {
                    ask: 7,
                    error_code: 0x283A,
                },
                refused(0x283A),
            ),
        ] {
            let mut now = Instant::now();
            bot.begin(SiegeStep::Applies);
            let ask = SiegeAsk::Apply { fortress_id, side };
            asks(&mut bot, &mut now, official, ask);
            assert_eq!(hears(&mut bot, now, answer), goes);
        }
    }

    #[test]
    fn an_attacker_strikes_at_nobody_behind_a_gate_that_is_shut_and_at_nobody_for_long() {
        let [rules, ..] = fortresses();
        let gate = rules.targets[0].place;
        let [before, behind] = rules.sides(gate).unwrap();
        let ([_, mut attacker], board) = bots(rules);
        let mut now = Instant::now();
        attacker.begin(SiegeStep::War);
        hears(&mut attacker, now, SiegeUpdate::WarBegins);
        board.siege.known().players.insert(1, behind);
        let mut strikes = |is_shut| {
            board.siege.known().stands.insert(gate, is_shut);
            looks(&mut attacker, &mut now, before);
            let foes = attacker.foes().unwrap();
            foes.iter().any(|(uid, _)| *uid == 1)
        };
        assert!(!strikes(true));
        let times = (0..20).filter(|_| strikes(false)).count();
        assert_eq!(LOOKS * times as u32, FIGHTS);
    }

    #[test]
    fn the_barricades_are_built_one_after_the_other_when_all_places_were_crossed() {
        let [.., rules] = fortresses();
        let (fortress_id, works) = (rules.fortress, rules.works.clone().unwrap());
        let ([mut master, mut other], board) = bots(rules);
        let rules = board.siege.rules.as_ref().unwrap();
        stand_there(&board, &[works.manager, works.aide], [0.0; 3]);
        let mut now = Instant::now();
        master.begin(SiegeStep::Builds);
        let hired = AIDE;
        let ask = SiegeAsk::HireHelpers { fortress_id, hired };
        asks(&mut master, &mut now, works.manager, ask);
        let done = SiegeResponse::Done(SiegeDone::HelpersHired { hired });
        assert_eq!(hears(&mut master, now, done), WAITS);

        for &place in &works.places {
            assert_eq!(looks(&mut master, &mut now, [0.0; 3]), WAITS);
            let [before, behind] = rules.sides(place).unwrap();
            other.begin(SiegeStep::Crosses(place));
            for here in [before, behind] {
                let goes = looks(&mut other, &mut now, here);
                assert!(matches!(goes, Goes::On(Some(_))));
            }
            assert_eq!(looks(&mut other, &mut now, before), Goes::Done);
        }
        for &place in &works.places {
            let ask = SiegeAsk::Build { fortress_id, place };
            asks(&mut master, &mut now, works.aide, ask);
            let done = SiegeResponse::Done(SiegeDone::Built { fortress_id, place });
            assert_eq!(hears(&mut master, now, done), WAITS);
        }
        assert_eq!(looks(&mut master, &mut now, [0.0; 3]), Goes::Done);
    }

    #[test]
    fn a_barricade_that_stands_holds_who_walks_against_it_and_an_attacker_strikes_it() {
        let [.., rules] = fortresses();
        let place = rules.works.as_ref().unwrap().places[0];
        let [before, behind] = rules.sides(place).unwrap();
        let ([mut holder, mut attacker], board) = bots(rules);
        let mut now = Instant::now();
        for (end, goes) in [
            (before, Goes::Done),
            (behind, Goes::Not(format!("{place} let it through"))),
        ] {
            board.siege.known().stands.insert(place, false);
            holder.begin(SiegeStep::StopsAt(place));
            assert_eq!(looks(&mut holder, &mut now, before), WAITS);
            board.siege.known().stands.insert(place, true);
            let against = looks(&mut holder, &mut now, before);
            assert!(matches!(against, Goes::On(Some(_))));
            now += AGAINST;
            assert_eq!(looks(&mut holder, &mut now, end), goes);
        }

        board.siege.known().uids.insert(place, 900);
        board.siege.known().players.clear();
        attacker.begin(SiegeStep::War);
        hears(&mut attacker, now, SiegeUpdate::WarBegins);
        attacker.sent = Some((before, behind, String::new()));
        assert_eq!(looks(&mut attacker, &mut now, before), WAITS);
        let struck = attacker.foes().unwrap();
        assert!(matches!(struck[..], [(900, _)]), "{struck:?}");
    }

    /// From its first point to its last one there is a short way, which comes back beside itself,
    /// and a long one.
    fn round() -> Map {
        let points = [[0, 0], [400, 0], [0, 500], [200, 10]];
        let points = points.map(|[x, z]| (25000, x, 0, z));
        let links = [[0, 1], [1, 3], [0, 2], [2, 3]];
        serde_json::from_value(json!({ "points": points, "links": links })).unwrap()
    }

    #[test]
    fn a_bot_goes_the_short_way_and_stays_at_its_end() {
        let (map, mut route) = (round(), Route::default());
        let beside = at((25000, 210.0, 0.0, 8.0));
        let mut next = |here: At| route.next(&map, here, &[map.at(3)]);
        assert_eq!(next(map.at(0)), Some(map.at(1)));
        assert_eq!(next(beside), Some(map.at(1)), "the end is nearer here");
        assert_eq!(next(map.at(1)), Some(map.at(3)));
        assert_eq!([0; 3].map(|_| next(map.at(3))), [None; 3]);
    }

    #[test]
    fn who_is_held_on_its_way_tries_the_other_points_in_turn() {
        let (map, mut route) = (round(), Route::default());
        let goes = [0; 5].map(|here| route.next(&map, map.at(here), &[map.at(3)]));
        assert_eq!(goes, [1, 1, 3, 1, 2].map(|point| Some(map.at(point))));
    }

    #[test]
    fn a_structure_and_a_gate_show_by_where_they_are_in_a_spawn_packet() {
        let [rules, ..] = fortresses();
        let (gate, door) = (rules.targets[0].clone(), rules.doors[0].clone());
        let spot = |(region, x, y, z): (u16, f64, f64, f64)| {
            let floats = [x, y, z].map(|one| (one as f32).to_le_bytes());
            [&region.to_le_bytes()[..], &floats.concat()].concat()
        };
        let ([mut bot, _], board) = bots(rules);
        let (state, id) = (0u16.to_le_bytes(), 900u32.to_le_bytes());
        let head = [1u8; 9];
        let its = [
            &head[..],
            &gate.place.to_le_bytes(),
            &state,
            &id,
            &spot(gate.at),
        ]
        .concat();
        let builds = [&head[..], &door.model.to_le_bytes(), &id, &spot(door.at)].concat();
        bot.hear(Instant::now(), 0x3015, &its);
        bot.hear(Instant::now(), 0x3015, &builds);
        let known = board.siege.known();
        assert_eq!(known.uids, HashMap::from([(gate.place, 900)]));
        assert_eq!(
            known.doors,
            HashMap::from([(door.model, (900, at(door.at)))])
        );
    }
}
