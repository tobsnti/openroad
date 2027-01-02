//! Bots in a world that has copies: the party goes into a tomb of a pharaoh or into the Forgotten
//! World, strikes what is there, finds a door shut and then open, and comes out again.
//!
//! Idea: a bot asks with the packets of a player, and knows gates and doors from its spawn packets
//! as the client does. Only where everybody is, and in which copy, the admin socket says
//! ([`Worlds`]). What is not as it has to be is one line `amiss` at the end, and the swarm ends
//! with 1 then.

use std::collections::{BTreeMap, BTreeSet, HashMap};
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
use crate::matches::{apart, foot, nearest, At, Map, LEVEL, NEAR, REACHED};
use crate::sieges::{at, building, number, passes, rows, spot, Route, Row, Target};

/// How often a bot looks where it is and what it does next. Where everybody is, is a second old.
const LOOKS: Duration = Duration::from_secs(2);
/// How long it waits for an answer before it asks again.
const ASKS: Duration = Duration::from_secs(4);
/// How long it waits for somebody on the way, 5 seconds of it until the teleport.
const COMES: Duration = Duration::from_secs(10);
/// How long the dead lie.
const LIES: Duration = Duration::from_secs(4);
/// How long it walks against a door.
const AGAINST: Duration = Duration::from_secs(6);
/// For so long it strikes at what loses no HP by it, for as long it walks on then, and so on.
const FIGHTS: Duration = Duration::from_secs(30);
/// How near it goes to an NPC or a gate.
const ASKS_IN: f64 = 150.0;
/// From this far off the admin socket sets it down at the gate, as the way from a town is long.
const FAR: f64 = 2000.0;
/// How far from the ways it still looks for monsters.
const BESIDE: f64 = 260.0;
/// So near to what another bot goes to it looks for nothing, while there is something else.
const APART: f64 = 400.0;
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
    /// The NPC in the world at which the leader calls the others.
    pub caller: Option<Way>,
    /// The models of the monsters whose end is that of a fight.
    #[serde(default)]
    pub bosses: Vec<u32>,
    #[serde(default)]
    pub doors: Vec<Target>,
    /// The ways in the world.
    pub ways: Map,
}

/// A gate or an NPC that a bot asks for something.
#[derive(Clone, Debug, Deserialize)]
pub struct Way {
    /// Its row in `characterdata` or `teleportbuilding.txt`.
    pub model: u32,
    pub asks: Ask,
    pub at: (u16, f64, f64, f64),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Through the gate to this place, a number in `teleportdata.txt`.
    To(u32),
    /// Through the gate that a hole opened.
    Through,
    /// Who of the party can come.
    Who,
    /// Out of the world.
    Out,
}

impl Ask {
    fn packet(self, npc_unique_id: u32) -> Packet {
        let gate = |kind, destination_id, extra| TeleportRequest {
            npc_unique_id,
            kind,
            destination_id,
            extra,
        };
        match self {
            Ask::To(place) => gate(2, Some(place), None).into(),
            Ask::Through => gate(3, None, Some(0)).into(),
            Ask::Who => PartyCallListRequest { npc_unique_id }.into(),
            Ask::Out => WorldExitRequest { npc_unique_id }.into(),
        }
    }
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
    /// For so many seconds nobody is in the copy that it left. Then that is closed.
    Empty(u32),
}

impl WorldStep {
    pub fn within(self) -> Duration {
        match self {
            WorldStep::Fights(seconds) => Duration::from_secs(u64::from(seconds) + 60),
            WorldStep::Clears(_) => Duration::from_secs(3600),
            WorldStep::Enters | WorldStep::Returns | WorldStep::Calls => Duration::from_secs(180),
            WorldStep::Together => Duration::from_secs(240),
            WorldStep::Leaves | WorldStep::Empty(_) => Duration::from_secs(900),
            WorldStep::Holds(_) | WorldStep::Passes(_) => Duration::from_secs(300),
            WorldStep::Opens => WITHIN,
        }
    }
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let sides = self.doors.iter().all(|door| door.sides.len() == 2);
        let links = self.ways.links.iter().flatten();
        let far = links
            .copied()
            .max()
            .is_some_and(|point| point >= self.ways.points.len());
        if self.party == 0 || !sides || far || self.ways.points.is_empty() {
            return Err(
                "world: a party of one or more, two sides for each door, and links \
                        between points that there are"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn door(&self, place: u32) -> Result<(&Target, [At; 2]), String> {
        let its = self.doors.iter().find(|door| door.place == place);
        let its = its.ok_or_else(|| format!("no door {place} in the scene"))?;
        Ok((its, [at(its.sides[0]), at(its.sides[1])]))
    }

    /// Whether somebody comes to `place` from the ways: it is not far from them, and none of the
    /// doors that are not `open` is between.
    fn reach(&self, place: At, open: &BTreeSet<u32>) -> bool {
        let links = self.ways.links.iter();
        let feet = links.map(|[a, b]| foot(self.ways.at(*a), self.ways.at(*b), place));
        let Some(from) = nearest(feet, |foot| apart(*foot, place)) else {
            return false;
        };
        let mut shut = self.doors.iter().filter(|door| !open.contains(&door.place));
        apart(from, place) < BESIDE && !shut.any(|door| passes(from, place, door))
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
    /// By the layer when somebody was there last.
    last: HashMap<u32, Instant>,
    monsters: HashMap<u32, Row>,
    /// How many bosses fell, by the layer.
    fell: BTreeMap<u32, usize>,
    /// By the layer the doors that somebody sees open.
    open: BTreeMap<u32, BTreeSet<u32>>,
    /// What each bot goes to strike.
    goals: HashMap<usize, At>,
    /// The account of whom a leader called last.
    called: u32,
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
            std::thread::sleep(Duration::from_secs(1));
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
        let layers: BTreeSet<u32> = known.players.values().map(|(_, layer)| *layer).collect();
        known.open.retain(|layer, _| layers.contains(layer));
        let now = Instant::now();
        known
            .last
            .extend(layers.into_iter().map(|layer| (layer, now)));
    }

    /// What became of it. Whether all was as it has to be, and every bot `is_through` its steps.
    pub fn print(&self, is_through: bool) -> bool {
        if self.rules.is_none() {
            return true;
        }
        let known = self.known();
        let (fell, died) = (known.fell.values().sum::<usize>(), known.deaths);
        println!("world: {fell} bosses fell, {died} times a bot died");
        for (what, times) in &known.amiss {
            println!("world amiss: {what}: {times} times");
        }
        if !is_through {
            println!("world amiss: not every bot did each of its steps");
        }
        is_through && known.amiss.is_empty()
    }
}

/// The unique id of a door in a spawn packet and whether it is open: its model, its id, where it
/// is, its state, what opened it, and its place.
fn seen(data: &[u8], door: &Target) -> Option<(u32, bool)> {
    (0..data.len()).find_map(|from| {
        let is_it = number(data, from + 36)? == door.place;
        let there = is_it.then(|| spot(data, from + 8)).flatten()?;
        let is_there = apart(at(there), at(door.at)) < 2.0;
        is_there.then_some((number(data, from + 4)?, *data.get(from + 25)? == 1))
    })
}

/// One bot in such a world.
pub struct Visitor {
    me: usize,
    board: Arc<Board>,
    doing: Option<WorldStep>,
    /// When it began its step, and when it looks again.
    since: Option<Instant>,
    again: Option<Instant>,
    /// Since when it is dead.
    died: Option<Instant>,
    /// Where it was when it looked last, and the copy it was in last.
    was: Option<At>,
    copy: Option<u32>,
    route: Route,
    /// What it goes to: a monster, with where that was.
    goal: Option<(u32, At)>,
    /// Whom it strikes, each with how far it is.
    foes: Vec<(u32, f64)>,
    /// The monsters near it: since when it strikes each in vain, and the HP that one had then.
    met: HashMap<u32, (Instant, u32)>,
    /// The gates and the NPCs of the scene that it has seen, by their models.
    around: HashMap<u32, (u32, At)>,
    /// The doors that it has seen, by their places: the unique id, and whether it is open.
    doors: HashMap<u32, (u32, bool)>,
    /// What it has selected, and whether it waits for an answer.
    selected: Option<u32>,
    asked: bool,
    /// Since when it walks against a door.
    against: Option<Instant>,
    /// How many bosses had fallen in its copy when its step began.
    fallen: usize,
}

impl Visitor {
    pub fn new(me: usize, board: &Arc<Board>) -> Visitor {
        Visitor {
            me,
            board: Arc::clone(board),
            doing: None,
            since: None,
            again: None,
            died: None,
            was: None,
            copy: None,
            route: Route::default(),
            goal: None,
            foes: Vec::new(),
            met: HashMap::new(),
            around: HashMap::new(),
            doors: HashMap::new(),
            selected: None,
            asked: false,
            against: None,
            fallen: 0,
        }
    }

    /// Whom the bot strikes, `None` while its step is none in which it does.
    pub fn foes(&self) -> Option<Vec<(u32, f64)>> {
        self.strikes().then(|| self.foes.clone())
    }

    fn strikes(&self) -> bool {
        let fights = |step: WorldStep| {
            use WorldStep::{Clears, Fights, Holds, Passes};
            matches!(step, Fights(_) | Clears(_) | Holds(_) | Passes(_))
        };
        self.doing.is_some_and(fights)
    }

    /// The bot takes `step` on.
    pub fn begin(&mut self, now: Instant, step: WorldStep) -> Goes {
        if self.board.worlds.rules.is_none() {
            return Goes::Not("the scene has no [world]".to_owned());
        }
        self.doing = Some(step);
        self.since = Some(now);
        self.again = None;
        self.against = None;
        self.goal = None;
        self.fallen = self.copy.map_or(0, |copy| self.fell(copy));
        WAITS
    }

    fn fell(&self, copy: u32) -> usize {
        let known = self.board.worlds.known();
        known.fell.get(&copy).copied().unwrap_or_default()
    }

    /// A step that is over is not taken any more.
    fn ends(&mut self, goes: Goes) -> Goes {
        if !matches!(goes, Goes::On(_)) {
            self.doing = None;
            self.asked = false;
            self.foes.clear();
        }
        goes
    }

    /// A packet came in.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &[u8]) -> Goes {
        let board = Arc::clone(&self.board);
        let Some(rules) = &board.worlds.rules else {
            return WAITS;
        };
        match opcode {
            0x3011 if self.died.is_none() => {
                board.worlds.known().deaths += 1;
                self.died = Some(now);
            }
            // It is in another world now, and nothing that it saw is there.
            0x3020 => {
                self.died = None;
                self.was = None;
                self.selected = None;
                self.around.clear();
                self.doors.clear();
            }
            0x3015 | 0x3019 => self.sees(rules, data),
            0x351E => {
                let mut doors = self.doors.values_mut();
                let its = doors.find(|(uid, _)| number(data, 0) == Some(*uid));
                if let (Some((_, is_open)), [.., now_open]) = (its, data) {
                    *is_open = *now_open == 1;
                }
            }
            0x751A => {
                let Some(call_id) = number(data, 0) else {
                    return WAITS;
                };
                // By this account the leader has just called it.
                let member_id = board.worlds.known().called;
                return sends(PartyCallAnswer {
                    call_id,
                    member_id,
                    accept: 1,
                });
            }
            0xB519 if self.asked => {
                let read = Packet::deserialize(opcode, Bytes::copy_from_slice(data));
                if let Ok(Packet::PartyCallListResponse(list)) = read {
                    let goes = self.calls(now, list);
                    return self.ends(goes);
                }
            }
            0xB045 | 0xB04C | 0xB05A | 0xB51A | 0xB51D if self.asked => match data {
                // 1 is no refusal at a gate: who gets through is told so too.
                [2, 1, 0, ..] if opcode == 0xB05A => {}
                [2, lo, hi, ..] => {
                    return self.ends(refused(u16::from_le_bytes([*lo, *hi])));
                }
                _ if opcode == 0xB045 => {
                    self.selected = number(data, 1);
                    self.again = None;
                }
                _ if self.doing == Some(WorldStep::Opens) => return self.ends(Goes::Done),
                _ => {}
            },
            _ => {}
        }
        WAITS
    }

    /// What a spawn packet shows it of the gates, the NPCs and the doors of the scene.
    fn sees(&mut self, rules: &Rules, data: &[u8]) {
        let ways = [Some(&rules.gate), Some(&rules.out), rules.caller.as_ref()];
        for way in ways.into_iter().flatten() {
            if let Some(its) = building(data, way.model, way.at.0) {
                self.around.insert(way.model, its);
            }
        }
        for door in &rules.doors {
            if let Some(its) = seen(data, door) {
                self.doors.insert(door.place, its);
            }
        }
    }

    /// The leader has asked who can come: it calls the next one, until all are there.
    fn calls(&mut self, now: Instant, list: PartyCallListResponse) -> Goes {
        let members = match list {
            PartyCallListResponse::Members { members } => members,
            PartyCallListResponse::Refused { code } => return refused(code),
        };
        if members.iter().all(|one| one.state == Callable::IsHere) {
            return Goes::Done;
        }
        let Some(next) = members.iter().find(|one| one.state == Callable::Yes) else {
            return Goes::Not("a member cannot come".to_owned());
        };
        self.again = Some(now + COMES);
        let member_id = next.member_id;
        self.board.worlds.known().called = member_id;
        sends(PartyCallRequest { member_id })
    }

    fn uid(&self) -> Option<u32> {
        self.board.who(self.me)?.0
    }

    /// Where a bot is, and the copy that it is in.
    fn place_of(&self, bot: usize) -> Option<(At, Option<u32>)> {
        let uid = self.board.who(bot)?.0?;
        let (here, layer) = *self.board.worlds.known().players.get(&uid)?;
        Some((here, (layer != SHARED).then_some(layer)))
    }

    /// What it does now.
    pub fn again(&mut self, now: Instant) -> Goes {
        if self.doing.is_none() && self.died.is_none() {
            return WAITS;
        }
        if self.again.is_some_and(|at| now < at) {
            return WAITS;
        }
        self.again = Some(now + LOOKS);
        if let Some(since) = self.died {
            self.foes.clear();
            // It asks again after a while, should it still lie there.
            if now >= since + LIES {
                self.died = Some(now);
                return sends(GetUpRequest::return_to_town());
            }
            return WAITS;
        }
        let board = Arc::clone(&self.board);
        let (Some(rules), Some(step)) = (&board.worlds.rules, self.doing) else {
            return WAITS;
        };
        let Some((here, copy)) = self.place_of(self.me) else {
            return WAITS;
        };
        let goes = match copy {
            Some(copy) => {
                self.looks_at_doors(rules, here, copy);
                let last = self.copy.replace(copy);
                self.does_inside(now, rules, step, here, copy, last)
            }
            None => self.does_outside(now, rules, step, here),
        };
        self.was = Some(here);
        self.ends(goes)
    }

    fn does_outside(&mut self, now: Instant, rules: &Rules, step: WorldStep, here: At) -> Goes {
        match step {
            WorldStep::Opens => self.opens(now, rules),
            WorldStep::Fights(seconds) if self.is_up(now, seconds) => Goes::Done,
            // Who died in the fight goes in again.
            WorldStep::Enters | WorldStep::Returns | WorldStep::Fights(_) => {
                self.goes_in(now, rules, here)
            }
            WorldStep::Together => WAITS,
            WorldStep::Leaves => Goes::Done,
            WorldStep::Empty(seconds) => {
                let known = self.board.worlds.known();
                let last = self.copy.and_then(|copy| known.last.get(&copy).copied());
                let end = last.map(|last| last + Duration::from_secs(seconds.into()));
                if end.is_some_and(|end| now < end) {
                    return WAITS;
                }
                Goes::Done
            }
            _ => Goes::Not("it is not in the world".to_owned()),
        }
    }

    /// In the copy `copy` of the world, and the one before was `last`.
    fn does_inside(
        &mut self,
        now: Instant,
        rules: &Rules,
        step: WorldStep,
        here: At,
        copy: u32,
        last: Option<u32>,
    ) -> Goes {
        match step {
            WorldStep::Opens => self.opens(now, rules),
            WorldStep::Enters => Goes::Done,
            WorldStep::Returns if last == Some(copy) => Goes::Done,
            WorldStep::Returns => Goes::Not("another copy than before".to_owned()),
            WorldStep::Calls => match &rules.caller {
                Some(caller) => self.asks(now, rules, here, caller),
                None => Goes::Not("the scene has no caller".to_owned()),
            },
            WorldStep::Together => self.together(rules, copy),
            WorldStep::Fights(seconds) => {
                if self.is_up(now, seconds) || self.fell(copy) > self.fallen {
                    return Goes::Done;
                }
                self.hunts(now, rules, here, copy).unwrap_or(WAITS)
            }
            WorldStep::Clears(door) => self.clears(now, rules, here, copy, door),
            WorldStep::Holds(door) => self.holds(now, rules, here, copy, door),
            WorldStep::Passes(door) => self.passes(now, rules, here, copy, door),
            WorldStep::Leaves => self.asks(now, rules, here, &rules.out),
            WorldStep::Empty(_) => Goes::Not("it is in the world".to_owned()),
        }
    }

    /// Whether its step has taken so many seconds.
    fn is_up(&self, now: Instant, seconds: u32) -> bool {
        let took = self.since.map(|since| now.saturating_duration_since(since));
        took.is_some_and(|took| took.as_secs() >= seconds.into())
    }

    fn opens(&mut self, now: Instant, rules: &Rules) -> Goes {
        let Some(hole) = &rules.hole else {
            return Goes::Not("the scene has no hole".to_owned());
        };
        self.again = Some(now + WITHIN);
        self.asked = true;
        Goes::On(Some((0x704C, Bytes::from(hole.clone()))))
    }

    /// Through the gate. Who is far from it is set down there.
    fn goes_in(&mut self, now: Instant, rules: &Rules, here: At) -> Goes {
        let gate = &rules.gate;
        if apart(here, at(gate.at)) < FAR {
            return self.asks(now, rules, here, gate);
        }
        let Some(own) = self.uid() else {
            return WAITS;
        };
        let (region, x, y, z) = gate.at;
        // Not all in one place.
        let x = x + (self.me % 8) as f64 * 6.0;
        self.again = Some(now + COMES);
        let answer = self
            .board
            .admin
            .ask(&format!("teleport {own} {region} {x} {y} {z}"));
        match answer {
            Ok(answer) if answer["error"].is_null() => WAITS,
            Ok(answer) => Goes::Not(answer["error"].to_string()),
            Err(why) => Goes::Not(why),
        }
    }

    /// It goes to the gate or the NPC `way`, selects it as who clicks on it does, and asks it.
    fn asks(&mut self, now: Instant, rules: &Rules, here: At, way: &Way) -> Goes {
        let its = self.around.get(&way.model).copied();
        let there = its.map_or(at(way.at), |(_, there)| there);
        if apart(here, there) > ASKS_IN {
            return self.goes(rules, here, there);
        }
        let Some((target, _)) = its else {
            return WAITS;
        };
        self.again = Some(now + ASKS);
        self.asked = true;
        if self.selected != Some(target) {
            return sends(SelectEntityRequest { unique_id: target });
        }
        sends(way.asks.packet(target))
    }

    /// It goes on to `to` along the ways, if it is near them, and straight on the last part.
    fn goes(&mut self, rules: &Rules, here: At, to: At) -> Goes {
        let is_on_them = rules.ways.off(here) < 2.0 * BESIDE;
        let next = is_on_them.then(|| self.route.next(&rules.ways, here, &[to]));
        sends(rules.ways.request(next.flatten().unwrap_or(to)))
    }

    fn together(&self, rules: &Rules, copy: u32) -> Goes {
        let first = self.me - self.me % rules.party;
        let mut party = first..first + rules.party;
        if party.all(|bot| self.place_of(bot).is_some_and(|(_, its)| its == Some(copy))) {
            return Goes::Done;
        }
        WAITS
    }

    /// It sees which doors are open, and has not gone through one that is shut.
    fn looks_at_doors(&mut self, rules: &Rules, here: At, copy: u32) {
        let mut known = self.board.worlds.known();
        for door in &rules.doors {
            match self.doors.get(&door.place) {
                Some((_, true)) => {
                    known.open.entry(copy).or_default().insert(door.place);
                }
                Some((_, false)) if self.was.is_some_and(|was| passes(was, here, door)) => {
                    let amiss = format!("a bot went through {} while it was shut", door.name);
                    *known.amiss.entry(amiss).or_default() += 1;
                }
                _ => {}
            }
        }
    }

    /// It strikes the monsters near it, or goes to another one. `None` if there is none.
    fn hunts(&mut self, now: Instant, rules: &Rules, here: At, copy: u32) -> Option<Goes> {
        let there = self.monsters(rules, copy);
        if self.strikes_near(now, here, &there) {
            self.goal = None;
            return Some(WAITS);
        }
        let goes_on = |(uid, to): &(u32, At)| {
            apart(here, *to) > REACHED && there.iter().any(|(its, ..)| its == uid)
        };
        if !self.goal.as_ref().is_some_and(goes_on) {
            let off = |(_, at, _): &&(u32, At, u32)| apart(here, *at) + (here[1] - at[1]).abs();
            let mut known = self.board.worlds.known();
            known.goals.remove(&self.me);
            let is_free = |at: At| known.goals.values().all(|goal| apart(*goal, at) > APART);
            let free = there.iter().filter(|(_, at, _)| is_free(*at));
            let next = nearest(free, off).or_else(|| nearest(there.iter(), off));
            self.goal = next.map(|(uid, at, _)| (*uid, *at));
            known.goals.extend(self.goal.map(|(_, at)| (self.me, at)));
        }
        let (_, to) = self.goal?;
        Some(self.goes(rules, here, to))
    }

    /// The monsters in its copy to which there is a way: the unique id, where it is, and its HP.
    fn monsters(&self, rules: &Rules, copy: u32) -> Vec<(u32, At, u32)> {
        let known = self.board.worlds.known();
        let none = BTreeSet::new();
        let open = known.open.get(&copy).unwrap_or(&none);
        let there = known.monsters.values().filter(|one| one.layer == copy);
        let there = there.map(|one| (one.uid, one.at(), one.hp));
        there.filter(|(_, at, _)| rules.reach(*at, open)).collect()
    }

    fn is_open(&self, copy: u32, door: u32) -> bool {
        let known = self.board.worlds.known();
        known
            .open
            .get(&copy)
            .is_some_and(|open| open.contains(&door))
    }

    /// Whether monsters are near that it strikes: each until it has lost no HP for a while.
    fn strikes_near(&mut self, now: Instant, here: At, there: &[(u32, At, u32)]) -> bool {
        let is_near = |at: At| apart(at, here) <= NEAR && (at[1] - here[1]).abs() < LEVEL;
        let near = there.iter().filter(|(_, at, _)| is_near(*at));
        let mut met = HashMap::new();
        self.foes.clear();
        for (uid, at, hp) in near {
            let (since, had) = self.met.get(uid).copied().unwrap_or((now, *hp));
            let (since, had) = if *hp < had { (now, *hp) } else { (since, had) };
            met.insert(*uid, (since, had));
            let turns = now.saturating_duration_since(since).as_secs() / FIGHTS.as_secs();
            if turns % 2 == 0 {
                self.foes.push((*uid, apart(*at, here)));
            }
        }
        self.met = met;
        !self.foes.is_empty()
    }

    /// Until somebody sees the door open. If no monster is left, it goes to the door to see it.
    fn clears(&mut self, now: Instant, rules: &Rules, here: At, copy: u32, door: u32) -> Goes {
        if self.is_open(copy, door) {
            return Goes::Done;
        }
        if let Some(goes) = self.hunts(now, rules, here, copy) {
            return goes;
        }
        match rules.door(door) {
            Ok((_, [before, _])) if apart(here, before) > REACHED => self.goes(rules, here, before),
            Ok(_) => WAITS,
            Err(why) => Goes::Not(why),
        }
    }

    /// It walks against the door for a while, and has to be before it still.
    fn holds(&mut self, now: Instant, rules: &Rules, here: At, copy: u32, door: u32) -> Goes {
        let (its, [before, behind]) = match rules.door(door) {
            Ok(door) => door,
            Err(why) => return Goes::Not(why),
        };
        if self.is_open(copy, door) {
            return Goes::Not(format!("{} is open", its.name));
        }
        let Some(since) = self.against else {
            if self.strikes_near(now, here, &self.monsters(rules, copy)) {
                return WAITS;
            }
            if apart(here, before) > REACHED {
                return self.goes(rules, here, before);
            }
            if !self.doors.contains_key(&door) {
                return Goes::Not(format!("{} is not to be seen", its.name));
            }
            self.against = Some(now);
            return sends(rules.ways.request(behind));
        };
        if now < since + AGAINST {
            return WAITS;
        }
        if apart(here, behind) < apart(here, before) {
            return Goes::Not(format!("{} let it through while it was shut", its.name));
        }
        Goes::Done
    }

    fn passes(&mut self, now: Instant, rules: &Rules, here: At, copy: u32, door: u32) -> Goes {
        let [before, behind] = match rules.door(door) {
            Ok((_, sides)) => sides,
            Err(why) => return Goes::Not(why),
        };
        if apart(here, behind) <= REACHED {
            return Goes::Done;
        }
        if self.strikes_near(now, here, &self.monsters(rules, copy)) {
            return WAITS;
        }
        if self.against.is_none() && apart(here, before) > REACHED {
            return self.goes(rules, here, before);
        }
        self.against.get_or_insert(now);
        sends(rules.ways.request(behind))
    }

    /// The time of its step is up: what it waited for.
    pub fn gives_up(&mut self) -> Option<String> {
        let step = self.doing.take()?;
        self.asked = false;
        self.foes.clear();
        let why = match step {
            WorldStep::Together => "not all of its party are there",
            WorldStep::Clears(_) => "the door is still shut",
            WorldStep::Holds(_) | WorldStep::Passes(_) => "it did not get there",
            _ => "no answer",
        };
        Some(why.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::ingame::SelectEntityResponse;
    use serde_json::json;

    use super::*;
    use crate::ablauf::frame;
    use crate::scene::Scene;

    const COPY: u32 = 0x0001_0040;
    const BIG_GATE: u32 = 236;

    fn tomb() -> Rules {
        let scene = Scene::parse(include_str!("../szenen/grab.toml"));
        scene.unwrap().world.unwrap()
    }

    fn village() -> Rules {
        let scene = Scene::parse(include_str!("../szenen/togui.toml"));
        scene.unwrap().world.unwrap()
    }

    /// A bot with the unique id 1.
    fn bot(rules: Rules) -> Visitor {
        let mut board = Board::new(1);
        board.worlds.rules = Some(rules);
        board.enters(0, "a");
        board.is(0, 1);
        Visitor::new(0, &Arc::new(board))
    }

    fn hears(bot: &mut Visitor, now: Instant, packet: impl Into<Packet>) -> Goes {
        let (opcode, body) = frame(packet);
        bot.hear(now, opcode, &body)
    }

    /// What the bot does next when it finds itself `here` in this layer.
    fn looks(bot: &mut Visitor, now: &mut Instant, here: At, layer: u32) -> Goes {
        *now += COMES;
        let players = HashMap::from([(1, (here, layer))]);
        bot.board.worlds.known().players = players;
        bot.again(*now)
    }

    fn walks(rules: &Rules, to: At) -> Goes {
        sends(rules.ways.request(to))
    }

    /// The admin socket says that the bot is in `layer`, and a monster of `model` in the copy.
    fn sees(bot: &Visitor, layer: u32, monster: Option<(u32, At)>) {
        let row = |uid: u32, model: u32, [x, y, z]: At, layer: u32| {
            let (region, hp) = (0, 100);
            let row = json!({"uid": uid, "ref": model, "region": region, "x": x, "y": y, "z": z,
                "layer": layer, "hp": hp});
            serde_json::from_value::<Row>(row).unwrap()
        };
        let monsters = monster.map(|(model, here)| row(2, model, here, COPY));
        let players = vec![row(1, 0, [0.0; 3], layer)];
        bot.board
            .worlds
            .sees(players, monsters.into_iter().collect());
    }

    #[test]
    fn a_bot_selects_the_gate_before_it_asks_it_and_takes_its_no() {
        let (rules, mut now) = (tomb(), Instant::now());
        let (mut bot, there) = (bot(tomb()), at(rules.gate.at));
        bot.begin(now, WorldStep::Enters);
        // It sees none so far.
        assert_eq!(looks(&mut bot, &mut now, there, SHARED), WAITS);

        bot.around.insert(rules.gate.model, (7, there));
        let selects = SelectEntityRequest { unique_id: 7 };
        assert_eq!(looks(&mut bot, &mut now, there, SHARED), sends(selects));
        let selected = SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: Bytes::new(),
        };
        assert_eq!(hears(&mut bot, now, selected), WAITS);
        let asks = rules.gate.asks.packet(7);
        assert_eq!(looks(&mut bot, &mut now, there, SHARED), sends(asks));
        assert_eq!(bot.hear(now, 0xB05A, &[2, 1, 0]), WAITS);
        assert_eq!(bot.hear(now, 0xB05A, &[2, 0x2A, 0x1C]), refused(0x1C2A));
    }

    #[test]
    fn who_goes_in_again_has_to_come_into_the_copy_that_it_left() {
        let another = Goes::Not("another copy than before".to_owned());
        for (copy, goes) in [(COPY, Goes::Done), (COPY + 1, another)] {
            let (rules, mut now) = (tomb(), Instant::now());
            let (mut bot, out) = (bot(tomb()), at(rules.out.at));
            bot.begin(now, WorldStep::Leaves);
            assert_eq!(looks(&mut bot, &mut now, out, COPY), WAITS);
            let before = at(rules.gate.at);
            assert_eq!(looks(&mut bot, &mut now, before, SHARED), Goes::Done);
            bot.begin(now, WorldStep::Returns);
            assert_eq!(looks(&mut bot, &mut now, out, copy), goes);
        }
    }

    #[test]
    fn a_door_has_to_hold_while_it_is_shut_and_to_let_through_when_it_is_open() {
        let (rules, mut now) = (village(), Instant::now());
        let (its, [before, behind]) = rules.door(BIG_GATE).unwrap();
        let [x, y, z] = at(its.at);
        let mut bot = bot(village());
        bot.doors.insert(BIG_GATE, (9, false));
        for (ends, goes) in [
            (before, Goes::Done),
            (
                [x + 40.0, y, z],
                Goes::Not("the big gate let it through while it was shut".to_owned()),
            ),
        ] {
            bot.begin(now, WorldStep::Holds(BIG_GATE));
            assert_eq!(
                looks(&mut bot, &mut now, before, COPY),
                walks(&rules, behind)
            );
            assert_eq!(looks(&mut bot, &mut now, ends, COPY), goes);
        }
        assert!(!bot.board.worlds.print(true));

        assert_eq!(bot.hear(now, 0x351E, &[9, 0, 0, 0, 16, 1]), WAITS);
        bot.begin(now, WorldStep::Passes(BIG_GATE));
        assert_eq!(
            looks(&mut bot, &mut now, before, COPY),
            walks(&rules, behind)
        );
        assert_eq!(looks(&mut bot, &mut now, behind, COPY), Goes::Done);
    }

    #[test]
    fn a_bot_strikes_what_is_near_for_a_while_and_nothing_behind_a_shut_door() {
        let (rules, mut now) = (village(), Instant::now());
        let (its, [before, _]) = rules.door(BIG_GATE).unwrap();
        let [x, y, z] = at(its.at);
        let beyond = [x + 30.0, y, z];
        assert!(!rules.reach(beyond, &BTreeSet::new()));
        assert!(rules.reach(beyond, &BTreeSet::from([BIG_GATE])));

        let mut bot = bot(village());
        let [x, y, z] = before;
        let near = [x - 50.0, y, z];
        sees(&bot, COPY, Some((1, near)));
        bot.begin(now, WorldStep::Clears(BIG_GATE));
        assert_eq!(looks(&mut bot, &mut now, before, COPY), WAITS);
        assert_eq!(bot.foes(), Some(vec![(2, 50.0)]));
        now += FIGHTS;
        assert_eq!(looks(&mut bot, &mut now, before, COPY), walks(&rules, near));
        assert_eq!(bot.foes(), Some(Vec::new()));
    }

    #[test]
    fn a_fight_is_over_when_a_boss_falls_and_not_when_its_copy_closes() {
        let (rules, mut now) = (tomb(), Instant::now());
        for (left_in, falls) in [(COPY, 1), (SHARED, 0)] {
            let (mut bot, here) = (bot(tomb()), rules.ways.at(0));
            looks(&mut bot, &mut now, here, COPY);
            bot.begin(now, WorldStep::Fights(600));
            sees(&bot, COPY, Some((rules.bosses[0], here)));
            sees(&bot, left_in, None);
            assert_eq!(bot.fell(COPY), falls);
        }
    }
}
