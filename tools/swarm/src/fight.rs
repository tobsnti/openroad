//! The fight of a scene: the bots of two sides strike each other until they fall.
//!
//! Idea: all bots are in one program, so they know each other from one table
//! ([`Field`]): the side a bot is on, its unique id, where it is, whether it lives and
//! whom it strikes. No bot has to read whom it sees. Before the fight it learns the skills
//! of its weapon and puts on the cape of its side; from the signal on it strikes the
//! nearest foe that lives, and the server walks it there. Who falls stays where it fell.
//! A side can **hunt** instead: its foes are the monsters, which the table gets from the
//! server's admin socket ([`Field::watch`]), and its bots go in parties, each around the
//! one that leads it. Or its bots play matches of two **teams**, any number at a time: what
//! each does there is in [`crate::matches`], and who falls asks to come back. Whom a bot with
//! a job strikes that says ([`Fighter::meets`], `jobs.rs`).
//! Nothing else here has a connection: a bot gives in what it hears
//! ([`Fighter::hear`]) and sends what comes out ([`Fighter::act`]).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::cape::{Cape, CapeRequest, CapeResponse};
use packets::agent::flagwar::{FlagWarNotice, FlagWarUpdate};
use packets::agent::ingame::{
    ActionCommand, ActionTarget, GetUpRequest, InviteResponse, MovementResponse,
    ObjectActionRequest, ObjectActionUpdate, PartyInviteRequest, SelectEntityRequest,
    SkillLearnRequest, PARTY_SETUP_EXP_SHARED, PARTY_SETUP_ITEM_SHARED,
};
use packets::agent::party::PartyCreationRequest;
use packets::region::{sector, REGION_SIZE};
use packets::Packet;
use serde::Deserialize;
use serde_json::Value;

use crate::accounts::Account;
use crate::matches::{Does, Matches, Walk};
use crate::scene::Rng;

/// What a bot in a fight reads: its unique id (0x3020), where it goes (0xB021), its cape
/// (0xB516), its death (0x3011), who strikes whom (0xB070), who dies (0x30BF), who asks it
/// into a party (0x3080), the party it is in (0x3065) and the gate of its team (0x34B1).
const HEARD: [u16; 9] = [
    0x3020, 0xB021, 0xB516, 0x3011, 0xB070, 0x30BF, 0x3080, 0x3065, 0x34B1,
];

/// A place on the ground in the game's units, across regions.
pub type Spot = [f64; 2];

/// How much farther a foe counts for every bot that strikes it already: a side spreads
/// over the other instead of falling on one.
const CROWD: f64 = 40.0;
/// How much nearer the foe counts that the bot has.
const STAYS: f64 = 30.0;

/// A cape goes on while its wearer stands, and the step of `face_step` comes first.
const SETTLES: Duration = Duration::from_secs(2);
/// A cape sits after ten seconds. Who has none by then asks again.
const DRESSES: Duration = Duration::from_secs(12);
/// How long a skill the server refused is left alone, and a foe a bot with a job may not strike.
const REFUSED: Duration = Duration::from_secs(6);
/// The refusal of a strike whose target is dead or gone.
const NO_TARGET: u16 = 0x3006;
/// How long who leads a party waits for one to come in before it asks the next.
const COMES_IN: Duration = Duration::from_secs(1);
/// The parties share what they gain, so they hold eight.
const SHARED: u8 = PARTY_SETUP_EXP_SHARED | PARTY_SETUP_ITEM_SHARED;

/// `[fight]` of a scene.
#[derive(Debug, Deserialize)]
pub struct Rules {
    /// Seconds after the start of the scene's clock at which the bots set out.
    #[serde(default)]
    pub at: f64,
    /// Each sets out up to so many seconds later.
    #[serde(default)]
    pub spread: f64,
    /// The shortest and the longest time between two strikes of a bot, in milliseconds.
    pub beat_ms: [u64; 2],
    pub side: Vec<Side>,
    #[serde(default)]
    pub skills: Vec<Skills>,
}

/// The bots whose account names start with `prefix`.
#[derive(Debug, Deserialize)]
pub struct Side {
    pub prefix: String,
    /// As on the wire: 1 red, 2 gray, 3 blue, 4 white, 5 yellow.
    pub cape: Option<u8>,
    /// They strike the monsters and not the other sides.
    #[serde(default)]
    pub hunts: bool,
    /// They play the matches that they come into, of the Battle Arena or of Capture the Flag,
    /// and strike nobody outside of one.
    #[serde(default)]
    pub teams: bool,
    /// How many of them at a time are a party. The first of these leads it.
    pub party: Option<usize>,
}

/// Skills for the bots that hold one of the weapons (`SWORD` of `ITEM_CH_SWORD_07_A`), all
/// if none is named, and of them for every `every`-th from the `from`-th on.
#[derive(Debug, Deserialize)]
pub struct Skills {
    #[serde(default)]
    pub weapon: Vec<String>,
    pub every: Option<usize>,
    #[serde(default)]
    pub from: usize,
    /// Learned in this order: a skill needs the ones before it.
    pub learn: Vec<u32>,
    /// What the bot strikes with, and the seconds until it can again.
    #[serde(default)]
    pub strike: Vec<(u32, f64)>,
    /// What it lays on its weapon, and the seconds that lasts.
    pub imbue: Option<(u32, f64)>,
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let [short, long] = self.beat_ms;
        if short == 0 || short > long || self.at < 0.0 || self.spread < 0.0 {
            return Err(
                "fight: beat_ms goes from above 0 up, at and spread are not below 0".to_owned(),
            );
        }
        let unknown = |cape: u8| Cape::from_wire(cape).is_none();
        if self.side.iter().any(|side| side.cape.is_some_and(unknown)) {
            return Err("fight: cape is a color from 1 to 5".to_owned());
        }
        let every = self.skills.iter().filter_map(|skills| skills.every);
        let party = self.side.iter().filter_map(|side| side.party);
        if every.chain(party).any(|number| number == 0) {
            return Err("fight: every and party are above 0".to_owned());
        }
        Ok(())
    }

    pub fn hunts(&self) -> bool {
        self.side.iter().any(|side| side.hunts)
    }

    pub fn has_teams(&self) -> bool {
        self.side.iter().any(|side| side.teams)
    }
}

impl Skills {
    fn fits(&self, number: usize, weapon: &str) -> bool {
        let held = |name: &String| weapon.split('_').any(|part| part == name);
        let turn = self
            .every
            .is_none_or(|every| number >= self.from && (number - self.from) % every == 0);
        turn && (self.weapon.is_empty() || self.weapon.iter().any(held))
    }
}

/// What the bots of a fight know of each other, of the monsters they hunt and of the matches
/// they play.
pub struct Field {
    matches: Matches,
    sides: usize,
    bodies: Mutex<Vec<Body>>,
    /// Those that live, by their unique ids.
    monsters: Mutex<Vec<(u32, Spot)>>,
}

struct Body {
    side: Option<usize>,
    hunts: bool,
    teams: bool,
    /// The number of the bot that leads its party, its own if it is to be in none.
    leader: usize,
    /// Whether it is in a party.
    joined: bool,
    /// Its unique id, once it is in the world.
    uid: Option<u32>,
    at: Spot,
    lives: bool,
    /// The unique id of whom it strikes.
    foe: Option<u32>,
}

pub fn place(region: u16, x: f64, z: f64) -> Spot {
    let (east, north) = sector(region);
    let size = f64::from(REGION_SIZE);
    [f64::from(east) * size + x, f64::from(north) * size + z]
}

impl Field {
    pub fn new(rules: &Rules, accounts: &[Account]) -> Field {
        let of = |account: &Account, side: &Side| account.user.starts_with(&side.prefix);
        let mut before = vec![0; rules.side.len()];
        let body = |(me, account): (usize, &Account)| {
            let side = rules.side.iter().position(|side| of(account, side));
            let party = side.and_then(|side| rules.side[side].party);
            let nth = side.map_or(0, |side| {
                before[side] += 1;
                before[side] - 1
            });
            Body {
                side,
                hunts: side.is_some_and(|side| rules.side[side].hunts),
                teams: side.is_some_and(|side| rules.side[side].teams),
                leader: me - party.map_or(0, |party| nth % party),
                joined: false,
                uid: None,
                at: account
                    .place
                    .map_or([0.0; 2], |at| place(at.region, at.x, at.z)),
                lives: true,
                foe: None,
            }
        };
        let bodies = accounts.iter().enumerate().map(body).collect();
        Field {
            matches: Matches::new(),
            sides: rules.side.len(),
            bodies: Mutex::new(bodies),
            monsters: Mutex::default(),
        }
    }

    fn bodies(&self) -> MutexGuard<'_, Vec<Body>> {
        self.bodies.lock().expect("the field")
    }

    fn monsters(&self) -> MutexGuard<'_, Vec<(u32, Spot)>> {
        self.monsters.lock().expect("the monsters")
    }

    /// Asks the server's admin socket every second which monsters live and where, if a side
    /// hunts, and what goes on in the matches, if a side has `teams`.
    pub fn watch(&self, socket: &str) -> Result<(), String> {
        let any = |is: fn(&Body) -> bool| self.bodies().iter().any(is);
        let (hunts, teams) = (any(|body| body.hunts), any(|body| body.teams));
        loop {
            if hunts {
                *self.monsters() = monsters(&ask(socket, "mobs")?);
            }
            if teams {
                self.matches.watch(|command| ask(socket, command))?;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// How many of each side live.
    pub fn standing(&self) -> Vec<usize> {
        let bodies = self.bodies();
        let of = |side| move |body: &&Body| body.lives && body.side == Some(side);
        (0..self.sides)
            .map(|side| bodies.iter().filter(of(side)).count())
            .collect()
    }

    /// The unique id of the foe that bot `me` strikes from now on: the one that lives nearest
    /// to who leads its party, or to itself.
    fn foe(&self, me: usize) -> Option<u32> {
        let bodies = self.bodies();
        let own = &bodies[me];
        let foes: Vec<(u32, Spot)> = if own.hunts {
            self.monsters().clone()
        } else {
            let foes = bodies.iter().filter(|body| body.lives && !body.hunts);
            let foes = foes.filter(|body| !body.teams);
            let foes = foes.filter(|body| body.side.is_some() && body.side != own.side);
            foes.filter_map(|body| Some((body.uid?, body.at))).collect()
        };
        let from = bodies[own.leader].at;
        drop(bodies);
        let far = |at: Spot| (at[0] - from[0]).hypot(at[1] - from[1]);
        self.takes(me, foes.into_iter().map(|(uid, at)| (uid, far(at))))
    }

    /// The one of `foes`, each with how far it is, that bot `me` strikes from now on ([`CROWD`],
    /// [`STAYS`]).
    fn takes(&self, me: usize, foes: impl IntoIterator<Item = (u32, f64)>) -> Option<u32> {
        let mut bodies = self.bodies();
        let own = &bodies[me];
        let mut strikers = HashMap::new();
        let others = bodies.iter().enumerate().filter(|(at, _)| *at != me);
        for foe in others.filter_map(|(_, body)| body.foe.filter(|_| body.lives)) {
            *strikers.entry(foe).or_insert(0.0) += CROWD;
        }
        let counts = |(uid, far): &(u32, f64)| {
            let stays = if own.foe == Some(*uid) { STAYS } else { 0.0 };
            let crowd = strikers.get(uid).copied().unwrap_or_default();
            far + crowd - stays
        };
        let foes = foes.into_iter();
        let nearest = foes.min_by(|a, b| counts(a).total_cmp(&counts(b)));
        let foe = nearest.map(|(uid, _)| uid);
        bodies[me].foe = foe;
        foe
    }

    /// The monster `uid` is dead or gone.
    fn lose(&self, uid: u32) {
        self.monsters().retain(|(monster, _)| *monster != uid);
    }
}

/// What the admin socket answers to `command`.
pub fn ask(socket: &str, command: &str) -> Result<Value, String> {
    let link = UnixStream::connect(socket).map_err(|e| format!("{socket}: {e}"))?;
    let mut answer = String::new();
    writeln!(&link, "{command}")
        .and_then(|()| BufReader::new(&link).read_line(&mut answer))
        .map_err(|e| format!("{socket}: {e}"))?;
    serde_json::from_str(&answer).map_err(|e| e.to_string())
}

/// The monsters that live in the answer of the admin socket to `mobs`.
fn monsters(answer: &Value) -> Vec<(u32, Spot)> {
    let one = |mob: &Value| {
        let region = u16::try_from(mob["region"].as_u64()?).ok()?;
        let at = place(region, mob["x"].as_f64()?, mob["z"].as_f64()?);
        let lives = mob["hp"].as_u64()? > 0;
        lives.then_some((u32::try_from(mob["uid"].as_u64()?).ok()?, at))
    };
    let mobs = answer["mobs"].as_array().into_iter().flatten();
    mobs.filter_map(one).collect()
}

/// A skill, how long it cannot be cast again, and from when on it can.
struct Skill {
    id: u32,
    rests: Duration,
    ready: Option<Instant>,
}

impl Skill {
    fn new((id, seconds): (u32, f64)) -> Skill {
        Skill {
            id,
            rests: Duration::from_secs_f64(seconds),
            ready: None,
        }
    }

    fn is_ready(&self, now: Instant) -> bool {
        self.ready.is_none_or(|ready| ready <= now)
    }
}

/// One bot in the fight.
pub struct Fighter {
    me: usize,
    field: Arc<Field>,
    uid: Option<u32>,
    /// It said yes to who asked it into a party, or will.
    answers: Vec<Packet>,
    /// When it asks the next one into the party it leads.
    asks: Option<Instant>,
    cape: Option<u8>,
    /// When it asks for its cape, until that sits.
    dresses: Option<Instant>,
    learn: Vec<u32>,
    strikes: Vec<Skill>,
    imbues: Vec<Skill>,
    /// The skill it asked for last, by its place in `strikes`.
    asked: Option<usize>,
    sets_out: Duration,
    beat_ms: [u64; 2],
    next: Option<Instant>,
    /// Who struck it and is none of the bots.
    stranger: Option<u32>,
    /// Whom its job is against now, each with how far it is, and whom it leaves alone until
    /// then.
    meets: Option<Vec<(u32, f64)>>,
    shuns: HashMap<u32, Instant>,
    /// Whether it plays matches, how it gets on in one, and whether the gate of its team there
    /// is shut.
    teams: bool,
    walk: Walk,
    shut: bool,
    rng: Rng,
}

impl Fighter {
    /// Bot `me` in the fight, unless it is on no side.
    pub fn new(rules: &Rules, field: &Arc<Field>, me: usize, account: &Account) -> Option<Fighter> {
        let side = &rules.side[field.bodies()[me].side?];
        let skills = || rules.skills.iter().filter(|s| s.fits(me, &account.weapon));
        let mut rng = Rng::new(me as u64 + 1);
        let late = f64::from(rng.next() % 1000) / 1000.0;
        Some(Fighter {
            me,
            field: Arc::clone(field),
            uid: None,
            answers: Vec::new(),
            asks: None,
            cape: side.cape,
            dresses: None,
            learn: skills().flat_map(|s| s.learn.clone()).collect(),
            strikes: skills()
                .flat_map(|s| s.strike.iter().copied().map(Skill::new))
                .collect(),
            imbues: skills().filter_map(|s| s.imbue.map(Skill::new)).collect(),
            asked: None,
            sets_out: Duration::from_secs_f64(rules.at + rules.spread * late),
            beat_ms: rules.beat_ms,
            next: None,
            stranger: None,
            meets: None,
            shuns: HashMap::new(),
            teams: side.teams,
            walk: Walk::default(),
            shut: false,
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
                self.uid = Some(own.unique_id);
                let body = &mut self.field.bodies()[self.me];
                (body.uid, body.lives) = (self.uid, true);
                self.walk = Walk::default();
                self.dresses = self.cape.map(|_| now + SETTLES);
            }
            Packet::MovementResponse(MovementResponse {
                unique_id,
                has_destination: true,
                region,
                x,
                z,
                ..
            }) if self.uid == Some(unique_id) => {
                self.field.bodies()[self.me].at = place(region, x.into(), z.into());
            }
            Packet::CapeResponse(CapeResponse::Worn { unique_id, .. })
                if self.uid == Some(unique_id) =>
            {
                self.dresses = None;
            }
            Packet::CapeResponse(CapeResponse::Refused { .. }) => {
                self.dresses = Some(now + SETTLES);
            }
            Packet::CharacterDied(_) => {
                let own = &mut self.field.bodies()[self.me];
                own.lives = false;
                if own.teams {
                    self.answers.push(GetUpRequest::return_to_town().into());
                }
            }
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, target, .. })
                if self.uid == Some(target) && source != target =>
            {
                let bot = |body: &Body| body.uid == Some(source);
                if !self.field.bodies().iter().any(bot) {
                    self.stranger = Some(source);
                }
            }
            Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => {
                let foe = self.field.bodies()[self.me].foe;
                let shuns = foe.map(|foe| (foe, now + REFUSED));
                if error == NO_TARGET {
                    let gone = self.stranger.take().or(foe);
                    gone.into_iter().for_each(|uid| self.field.lose(uid));
                    self.shuns.extend(shuns);
                } else if let Some(asked) = self.asked.take() {
                    // It strikes with something else at once.
                    self.strikes[asked].ready = Some(now + REFUSED);
                    self.next = Some(now);
                } else {
                    self.shuns.extend(shuns);
                }
            }
            Packet::EntityStateUpdate(state) if state.is_death() => {
                self.stranger = self.stranger.filter(|uid| *uid != state.unique_id);
                self.field.lose(state.unique_id);
            }
            Packet::InvitePetition(petition) if petition.is_party() => {
                self.answers.push(InviteResponse::ACCEPT.into());
            }
            Packet::PartyData(_) => self.field.bodies()[self.me].joined = true,
            Packet::FlagWarUpdate(update) => {
                use FlagWarNotice::{GateShut, KeyFound};
                match update {
                    FlagWarUpdate::Fights { .. } | FlagWarUpdate::Notice { notice: GateShut } => {
                        self.shut = true;
                    }
                    FlagWarUpdate::Notice {
                        notice: KeyFound { .. },
                    } => self.shut = false,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Its job is against these now, each with how far it is, and against nobody else. Whether
    /// there is one among them that it does not leave alone.
    pub fn meets(&mut self, now: Instant, mut foes: Vec<(u32, f64)>) -> bool {
        self.shuns.retain(|_, until| now < *until);
        foes.retain(|(uid, _)| !self.shuns.contains_key(uid));
        let any = !foes.is_empty();
        self.meets = Some(foes);
        any
    }

    /// What it sends now. The scene's clock runs from `signal` on.
    pub fn act(&mut self, now: Instant, signal: Option<Instant>) -> Vec<Packet> {
        if self.uid.is_none() {
            return Vec::new();
        }
        let learn = std::mem::take(&mut self.learn).into_iter();
        let learn = learn.map(|ref_skill_id| SkillLearnRequest { ref_skill_id }.into());
        let mut out: Vec<Packet> = learn.collect();
        out.append(&mut self.answers);
        out.extend(self.asks_in(now));
        // A strike would take the cape off that it is putting on.
        if let (Some(at), Some(cape)) = (self.dresses, self.cape) {
            if at <= now {
                self.dresses = Some(now + DRESSES);
                out.push(CapeRequest { cape }.into());
            }
            return out;
        }
        let Some(first) = signal.map(|signal| signal + self.sets_out) else {
            return out;
        };
        if now < self.next.unwrap_or(first) || !self.field.bodies()[self.me].lives {
            return out;
        }
        let foe = match self.plays() {
            Ok(foe) => foe,
            Err(step) => {
                if step.is_some() {
                    self.rests(now);
                }
                out.extend(step);
                return out;
            }
        };
        self.rests(now);
        for imbue in self.imbues.iter_mut().filter(|imbue| imbue.is_ready(now)) {
            imbue.ready = Some(now + imbue.rests);
            out.push(cast(imbue.id, ActionTarget::None));
        }
        let foe = ActionTarget::Entity { unique_id: foe };
        let strikes = self.strikes.iter().enumerate();
        let ready = strikes.filter(|(_, skill)| skill.is_ready(now));
        let ready: Vec<usize> = ready.map(|(at, _)| at).collect();
        self.asked = (!ready.is_empty()).then(|| ready[self.rng.next() as usize % ready.len()]);
        out.push(match self.asked {
            Some(asked) => {
                let skill = &mut self.strikes[asked];
                skill.ready = Some(now + skill.rests);
                cast(skill.id, foe)
            }
            None => ObjectActionRequest::Execute(ActionCommand::Attack(foe)).into(),
        });
        out
    }
}

impl Fighter {
    /// It does nothing until its next strike.
    fn rests(&mut self, now: Instant) {
        let [short, long] = self.beat_ms;
        let beat = short + u64::from(self.rng.next()) % (long - short + 1);
        self.next = Some(now + Duration::from_millis(beat));
    }

    /// Whom it strikes now, or what it does instead.
    fn plays(&mut self) -> Result<u32, Option<Packet>> {
        if let Some(foes) = self.meets.take() {
            return self.field.takes(self.me, foes).ok_or(None);
        }
        if !self.teams {
            let foe = self.stranger.or_else(|| self.field.foe(self.me));
            return foe.ok_or(None);
        }
        let matches = &self.field.matches;
        let does = |uid| matches.does(uid, self.shut, &mut self.walk);
        match self.uid.and_then(does) {
            Some(Does::Strikes(foes)) => self.field.takes(self.me, foes).ok_or(None),
            Some(Does::Clicks(unique_id)) => Err(Some(SelectEntityRequest { unique_id }.into())),
            Some(Does::Goes(to)) => Err(Some(to.into())),
            None => Err(None),
        }
    }

    /// Who leads a party asks the others in, one after another.
    fn asks_in(&mut self, now: Instant) -> Option<Packet> {
        if self.asks.is_some_and(|at| now < at) {
            return None;
        }
        let bodies = self.field.bodies();
        let others = bodies.iter().enumerate().filter(|(at, _)| *at != self.me);
        let mut waiting = others.filter(|(_, body)| body.leader == self.me && !body.joined);
        let unique_id = waiting.find_map(|(_, body)| body.uid)?;
        self.asks = Some(now + COMES_IN);
        Some(if bodies[self.me].joined {
            PartyInviteRequest { unique_id }.into()
        } else {
            let setup = SHARED;
            PartyCreationRequest { unique_id, setup }.into()
        })
    }
}

fn cast(ref_skill_id: u32, target: ActionTarget) -> Packet {
    let cast = ActionCommand::CastSkill {
        ref_skill_id,
        target,
    };
    ObjectActionRequest::Execute(cast).into()
}

#[cfg(test)]
mod tests {
    use packets::agent::barena::ArenaSide;
    use serde_json::json;

    use super::*;
    use crate::accounts::Place;

    const RULES: &str = r#"
at = 1
beat_ms = [1500, 2500]

[[side]]
prefix = "rot"
cape = 1

[[side]]
prefix = "blau"
cape = 3

[[skills]]
weapon = ["SWORD", "BLADE"]
learn = [37, 38]
strike = [[38, 8.0]]

[[skills]]
every = 2
imbue = [90, 5.5]
learn = [90]
"#;

    /// The bots with these account names, each at its x and z. None is in the world yet.
    fn bots(rules: &str, accounts: [(&str, f64, f64); 4]) -> [Fighter; 4] {
        let rules: Rules = toml::from_str(rules).unwrap();
        rules.check().unwrap();
        let accounts = accounts.map(|(user, x, z)| Account {
            user: user.to_owned(),
            password: String::new(),
            place: Some(Place {
                region: 24744,
                x,
                y: 0.0,
                z,
            }),
            probe: String::new(),
            weapon: "ITEM_CH_BLADE_07_B".to_owned(),
        });
        let field = Arc::new(Field::new(&rules, &accounts));
        let bot = |me| Fighter::new(&rules, &field, me, &accounts[me]);
        [0, 1, 2, 3].map(|me| bot(me).expect("on a side"))
    }

    /// Two of each side, the blue ones 100 and 130 units from the red ones. All are in the
    /// world and wear their capes, but `rot001`, the first given back, which is only about
    /// to enter.
    fn field(now: Instant) -> [Fighter; 4] {
        let accounts = [
            ("rot001", 1900.0, 0.0),
            ("rot002", 1900.0, 10.0),
            ("blau001", 2000.0, 0.0),
            ("blau002", 2030.0, 10.0),
        ];
        let mut bots = bots(RULES, accounts);
        for bot in &mut bots[1..] {
            enters(bot, now);
            bot.act(now, None);
            wears(bot, now);
        }
        bots
    }

    /// A party of three and a fourth that finds nobody, 100 units apart, all in the world.
    fn hunters(now: Instant) -> [Fighter; 4] {
        let rules = r#"
beat_ms = [1000, 1000]

[[side]]
prefix = "jagd"
hunts = true
party = 3
"#;
        let accounts = [
            ("jagd001", 0.0, 0.0),
            ("jagd002", 100.0, 0.0),
            ("jagd003", 200.0, 0.0),
            ("jagd004", 300.0, 0.0),
        ];
        let mut bots = bots(rules, accounts);
        bots.iter_mut().for_each(|bot| enters(bot, now));
        bots
    }

    fn uid(bot: &Fighter) -> u32 {
        100 + bot.me as u32
    }

    fn enters(bot: &mut Fighter, now: Instant) {
        hears(bot, now, 0x3020, &[&uid(bot).to_le_bytes(), &[0; 4]]);
    }

    fn wears(bot: &mut Fighter, now: Instant) {
        hears(bot, now, 0xB516, &[&[1], &uid(bot).to_le_bytes(), &[1]]);
    }

    fn hears(bot: &mut Fighter, now: Instant, opcode: u16, body: &[&[u8]]) {
        bot.hear(now, opcode, &Bytes::from(body.concat()));
    }

    /// The frames `bot` sends at `now`, as the bench writes them.
    fn sends(bot: &mut Fighter, now: Instant, signal: Option<Instant>) -> Vec<String> {
        let frames = bot.act(now, signal).into_iter();
        let frames = frames.map(|packet| packet.into_serialize());
        frames
            .map(|(opcode, body)| format!("{opcode:04X}:{body:X}"))
            .collect()
    }

    #[test]
    fn a_bot_learns_and_puts_on_its_cape_and_strikes_at_the_signal() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let [mut bot, ..] = field(start);
        assert!(sends(&mut bot, start, None).is_empty());
        enters(&mut bot, start);
        let learns = ["70A1:25000000", "70A1:26000000", "70A1:5A000000"];
        assert_eq!(sends(&mut bot, start, None), learns);
        assert_eq!(sends(&mut bot, at(2000), None), ["7516:01"]);
        hears(&mut bot, at(2100), 0xB516, &[&[2, 6, 0x80]]);
        assert_eq!(sends(&mut bot, at(4100), None), ["7516:01"]);
        let signal = Some(at(10_000));
        assert!(sends(&mut bot, at(14_000), signal).is_empty());
        wears(&mut bot, at(14_100));
        let first = ["7074:01045A00000000", "7074:0104260000000166000000"];
        assert_eq!(sends(&mut bot, at(14_100), signal), first);
        assert!(sends(&mut bot, at(15_500), signal).is_empty());
        assert_eq!(sends(&mut bot, at(16_700), signal), ["7074:01010166000000"]);
    }

    #[test]
    fn the_nearest_foe_that_lives_is_struck_but_not_by_all() {
        let now = Instant::now();
        let [mut first, second, mut near, far] = field(now);
        enters(&mut first, now);
        let field = Arc::clone(&first.field);
        assert_eq!(field.foe(first.me), Some(uid(&near)));
        assert_eq!(field.foe(second.me), Some(uid(&far)));
        hears(&mut near, now, 0x3011, &[&[4]]);
        assert_eq!(field.standing(), [2, 1]);
        assert_eq!(field.foe(first.me), Some(uid(&far)));
        let signal = Some(now);
        let later = now + Duration::from_secs(9);
        assert!(sends(&mut near, later, signal).is_empty(), "it is dead");
    }

    #[test]
    fn a_bot_is_where_the_server_sends_it() {
        let now = Instant::now();
        let [mut first, second, mut near, far] = field(now);
        enters(&mut first, now);
        // One region east of the others.
        let west = [&uid(&near).to_le_bytes()[..], &[1, 0xA9, 0x60]].concat();
        hears(&mut near, now, 0xB021, &[&west, &[0, 1, 0, 0, 0, 0, 0]]);
        let field = Arc::clone(&first.field);
        assert_eq!(field.foe(first.me), Some(uid(&far)));
        assert_eq!(field.foe(second.me), Some(uid(&far)));
    }

    /// 0xB070 that says `by` strikes `bot`.
    fn struck(bot: &mut Fighter, now: Instant, by: u32) {
        let own = uid(bot).to_le_bytes();
        let numbers = [&2u32.to_le_bytes()[..], &by.to_le_bytes(), &[0; 4], &own];
        hears(bot, now, 0xB070, &[&[1, 2, 0x30], &numbers.concat(), &[0]]);
    }

    #[test]
    fn who_is_struck_by_none_of_the_bots_strikes_back_until_that_one_falls() {
        let now = Instant::now();
        let at = |seconds| now + Duration::from_secs(seconds);
        let [_, mut bot, near, _] = field(now);
        let foe = |bot: &mut Fighter, seconds| {
            let frames = sends(bot, at(seconds), Some(now));
            frames
                .last()
                .map(|frame| frame[frame.len() - 8..].to_owned())
        };
        struck(&mut bot, now, uid(&near));
        assert_eq!(foe(&mut bot, 3).as_deref(), Some("66000000"));
        struck(&mut bot, now, 7);
        assert_eq!(foe(&mut bot, 6).as_deref(), Some("07000000"));
        hears(&mut bot, now, 0x30BF, &[&7u32.to_le_bytes(), &[0, 2]]);
        assert_eq!(foe(&mut bot, 9).as_deref(), Some("66000000"));
    }

    #[test]
    fn a_refused_skill_makes_way_for_a_swing_at_once() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let [_, mut bot, ..] = field(now);
        let skill = sends(&mut bot, at(2000), Some(now));
        assert!(skill.last().unwrap().starts_with("7074:010426"));
        hears(&mut bot, at(2100), 0xB070, &[&[2, 4, 0x30]]);
        let swing = sends(&mut bot, at(2100), Some(now));
        assert_eq!(swing, ["7074:01010166000000"]);
    }

    #[test]
    fn a_bot_with_a_job_strikes_whom_that_names_and_leaves_alone_whom_it_may_not() {
        let now = Instant::now();
        let at = |seconds| now + Duration::from_secs(seconds);
        let [_, mut bot, ..] = field(now);
        let mut strikes = |seconds, foes: &[(u32, f64)]| {
            let meets = bot.meets(at(seconds), foes.to_vec());
            let frames = sends(&mut bot, at(seconds), Some(now));
            let foe = frames
                .last()
                .map(|frame| frame[frame.len() - 8..].to_owned());
            assert_eq!(meets, foe.is_some());
            if seconds == 3 {
                hears(&mut bot, at(seconds), 0xB070, &[&[2, 0x06, 0x30]]);
            }
            foe
        };
        let foes = [(7, 10.0), (8, 90.0)];
        assert_eq!(strikes(3, &foes).as_deref(), Some("07000000"));
        assert_eq!(strikes(6, &foes).as_deref(), Some("08000000"));
        assert_eq!(strikes(9, &foes).as_deref(), Some("07000000"));
        assert_eq!(strikes(12, &[]), None, "nobody of the other side");
    }

    #[test]
    fn who_leads_a_party_asks_the_others_in_and_they_come() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let [mut leads, mut second, mut third, mut alone] = hunters(now);
        let comes = |bot: &mut Fighter| {
            let roster = [&[1][..], &[0; 4], &[1, 0, 0, 0, 3]].concat();
            hears(bot, now, 0x3065, &[&roster]);
        };
        assert_eq!(sends(&mut leads, now, None), ["7060:6500000003"]);
        assert!(sends(&mut leads, at(500), None).is_empty());
        hears(&mut second, now, 0x3080, &[&[2, 100, 0, 0, 0, 3]]);
        assert_eq!(sends(&mut second, now, None), ["3080:0101"]);
        comes(&mut leads);
        comes(&mut second);
        assert_eq!(sends(&mut leads, at(1000), None), ["7062:66000000"]);
        comes(&mut third);
        for bot in [&mut leads, &mut second, &mut third, &mut alone] {
            assert!(sends(bot, at(3000), None).is_empty());
        }
    }

    #[test]
    fn a_party_strikes_the_monsters_nearest_to_who_leads_it() {
        let now = Instant::now();
        let at = |seconds| now + Duration::from_secs(seconds);
        let [mut leads, _, mut third, mut alone] = hunters(now);
        let mob = |uid, x, hp| json!({"uid": uid, "region": 24744, "x": x, "z": 0.0, "hp": hp});
        let mobs = [mob(1, -40.0, 9), mob(2, 5.0, 0), mob(3, 250.0, 9)];
        *leads.field.monsters() = monsters(&json!({ "ok": true, "mobs": mobs }));
        assert!(sends(&mut third, now, None)
            .iter()
            .all(|f| !f.starts_with("7074")));
        let strike = |bot: &mut Fighter, seconds| sends(bot, at(seconds), Some(now)).pop();
        let swing = |uid| Some(format!("7074:0101010{uid}000000"));
        assert_eq!(strike(&mut third, 1), swing(1));
        assert_eq!(strike(&mut alone, 1), swing(3));
        hears(&mut leads, now, 0x30BF, &[&1u32.to_le_bytes(), &[0, 2]]);
        assert_eq!(strike(&mut third, 2), swing(3));
        hears(&mut third, now, 0xB070, &[&[2, 6, 0x30]]);
        assert_eq!(strike(&mut third, 3), None);
    }

    /// Four that play matches, all in the world and at one place, where only the first two are
    /// in one match, and what tells them with how many hit points the second is there.
    fn players(now: Instant) -> ([Fighter; 4], impl Fn(u32)) {
        let rules = r#"
beat_ms = [1000, 1000]

[[side]]
prefix = "schwarm"
teams = true
"#;
        let accounts = ["schwarm1", "schwarm2", "schwarm3", "schwarm4"];
        let mut bots = bots(rules, accounts.map(|user| (user, 0.0, 0.0)));
        bots.iter_mut().for_each(|bot| enters(bot, now));
        let field = Arc::clone(&bots[0].field);
        let tell = move |hp| {
            let [here, there] = [0x0001_002D, 0x0002_002D];
            let each = [
                (100, 90, Some([here, 0, 0])),
                (101, hp, Some([here, 1, 0])),
                (102, 90, Some([there, 1, 0])),
                (103, 90, None),
            ];
            let each = each.map(|(uid, hp, fights)| {
                json!({
                    "uid": uid, "hp": hp, "match": fights,
                    "region": 31194, "x": 175, "y": 637, "z": 1486,
                })
            });
            let answer = json!({"players": each, "npcs": []});
            field.matches.watch(|_| Ok(answer.clone())).unwrap();
        };
        (bots, tell)
    }

    #[test]
    fn who_plays_matches_strikes_only_there_and_comes_back_when_it_fell() {
        let now = Instant::now();
        let ([mut bot, _, mut third, mut fourth], tell) = players(now);
        let at = |seconds| now + Duration::from_secs(seconds);
        let does = |bot: &mut Fighter, seconds| sends(bot, at(seconds), Some(now)).pop();
        assert_eq!(does(&mut bot, 1), None, "it is in no match");
        tell(90);
        let strikes = Some("7074:01010165000000".to_owned());
        assert_eq!(does(&mut bot, 2), strikes);
        tell(0);
        let goes = |sent: Option<String>| sent.is_some_and(|frame| frame.starts_with("7021:"));
        assert!(goes(does(&mut bot, 4)), "its foe fell");
        assert!(goes(does(&mut third, 4)), "it is in a match of its own");
        assert_eq!(does(&mut fourth, 4), None);
        hears(&mut bot, now, 0x3011, &[&[4]]);
        assert_eq!(does(&mut bot, 6).as_deref(), Some("3053:01"));
        assert_eq!(does(&mut bot, 8), None);
        enters(&mut bot, now);
        assert!(goes(does(&mut bot, 10)));
    }

    #[test]
    fn who_plays_matches_knows_whether_the_gate_is_shut() {
        let ([mut bot, ..], _) = players(Instant::now());
        let mut hears = |update: FlagWarUpdate| {
            let (opcode, body) = Packet::from(update).into_serialize();
            bot.hear(Instant::now(), opcode, &body);
            bot.shut
        };
        let found = FlagWarNotice::KeyFound {
            zone: 233,
            side: ArenaSide::A,
            by: "schwarm1".to_owned(),
        };
        assert!(hears(FlagWarUpdate::Fights { world: 29 }));
        assert!(!hears(FlagWarUpdate::Notice { notice: found }));
        let notice = FlagWarNotice::GateShut;
        assert!(hears(FlagWarUpdate::Notice { notice }));
    }
}
