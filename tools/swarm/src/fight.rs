//! The fight of a scene: the bots of two sides strike each other until they fall.
//!
//! Idea: all bots are in one program, so they know each other from one table
//! ([`Field`]): the side a bot is on, its unique id, where it is, whether it lives and
//! whom it strikes. No bot has to read whom it sees. Before the fight it learns the skills
//! of its weapon and puts on the cape of its side; from the signal on it strikes the
//! nearest foe that lives, and the server walks it there. Who falls stays where it fell.
//! Nothing here has a connection: a bot gives in what it hears ([`Fighter::hear`]) and
//! sends what comes out ([`Fighter::act`]).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::cape::{Cape, CapeRequest, CapeResponse};
use packets::agent::ingame::{
    ActionCommand, ActionTarget, MovementResponse, ObjectActionRequest, ObjectActionUpdate,
    SkillLearnRequest,
};
use packets::region::{sector, REGION_SIZE};
use packets::Packet;
use serde::Deserialize;

use crate::accounts::Account;
use crate::scene::Rng;

/// What a bot in a fight reads: its unique id (0x3020), where it goes (0xB021), its cape
/// (0xB516), its death (0x3011), who strikes whom (0xB070) and who dies (0x30BF).
const HEARD: [u16; 6] = [0x3020, 0xB021, 0xB516, 0x3011, 0xB070, 0x30BF];

/// How much farther a foe counts for every bot that strikes it already, in the game's
/// units: a side spreads over the other instead of falling on one.
const CROWD: f64 = 40.0;
/// How much nearer the foe counts that the bot has.
const STAYS: f64 = 30.0;

/// A cape goes on while its wearer stands, and the step of `face_step` comes first.
const SETTLES: Duration = Duration::from_secs(2);
/// A cape sits after ten seconds. Who has none by then asks again.
const DRESSES: Duration = Duration::from_secs(12);
/// How long a skill the server refused is left alone.
const REFUSED: Duration = Duration::from_secs(6);
/// The refusal of a strike whose target is dead or gone.
const NO_TARGET: u16 = 0x3006;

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
    pub cape: u8,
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
        if let Some(side) = self.side.iter().find(|s| Cape::from_wire(s.cape).is_none()) {
            return Err(format!("fight: {} has no cape {}", side.prefix, side.cape));
        }
        if self.skills.iter().any(|skills| skills.every == Some(0)) {
            return Err("fight: every is above 0".to_owned());
        }
        Ok(())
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

/// What the bots of a fight know of each other.
pub struct Field {
    sides: usize,
    bodies: Mutex<Vec<Body>>,
}

struct Body {
    side: Option<usize>,
    /// Its unique id, once it is in the world.
    uid: Option<u32>,
    at: [f64; 2],
    lives: bool,
    foe: Option<usize>,
}

/// A place on the ground, across regions.
fn place(region: u16, x: f64, z: f64) -> [f64; 2] {
    let (east, north) = sector(region);
    let size = f64::from(REGION_SIZE);
    [f64::from(east) * size + x, f64::from(north) * size + z]
}

impl Field {
    pub fn new(rules: &Rules, accounts: &[Account]) -> Field {
        let of = |account: &Account, side: &Side| account.user.starts_with(&side.prefix);
        let body = |account: &Account| Body {
            side: rules.side.iter().position(|side| of(account, side)),
            uid: None,
            at: account
                .place
                .map_or([0.0; 2], |at| place(at.region, at.x, at.z)),
            lives: true,
            foe: None,
        };
        Field {
            sides: rules.side.len(),
            bodies: Mutex::new(accounts.iter().map(body).collect()),
        }
    }

    fn bodies(&self) -> MutexGuard<'_, Vec<Body>> {
        self.bodies.lock().expect("the field")
    }

    /// How many of each side live.
    pub fn standing(&self) -> Vec<usize> {
        let bodies = self.bodies();
        let of = |side| move |body: &&Body| body.lives && body.side == Some(side);
        (0..self.sides)
            .map(|side| bodies.iter().filter(of(side)).count())
            .collect()
    }

    /// The unique id of the foe that bot `me` strikes from now on: the nearest that lives
    /// ([`CROWD`], [`STAYS`]).
    fn foe(&self, me: usize) -> Option<u32> {
        let mut bodies = self.bodies();
        let mut strikers = vec![0.0; bodies.len()];
        for (_, body) in bodies.iter().enumerate().filter(|(at, _)| *at != me) {
            if let Some(foe) = body.foe.filter(|_| body.lives) {
                strikers[foe] += 1.0;
            }
        }
        let own = &bodies[me];
        let far = |at: usize, body: &Body| {
            let [x, z] = [body.at[0] - own.at[0], body.at[1] - own.at[1]];
            let stays = if own.foe == Some(at) { STAYS } else { 0.0 };
            x.hypot(z) + CROWD * strikers[at] - stays
        };
        let foe = bodies
            .iter()
            .enumerate()
            .filter(|(_, body)| body.lives && body.side.is_some() && body.side != own.side)
            .filter_map(|(at, body)| Some((at, body.uid?, far(at, body))))
            .min_by(|(.., a), (.., b)| a.total_cmp(b));
        bodies[me].foe = foe.map(|(at, ..)| at);
        foe.map(|(_, uid, _)| uid)
    }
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
    cape: u8,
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
                self.field.bodies()[self.me].uid = self.uid;
                self.dresses = Some(now + SETTLES);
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
            Packet::CharacterDied(_) => self.field.bodies()[self.me].lives = false,
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, target, .. })
                if self.uid == Some(target) && source != target =>
            {
                let bot = |body: &Body| body.uid == Some(source);
                if !self.field.bodies().iter().any(bot) {
                    self.stranger = Some(source);
                }
            }
            Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => {
                if error == NO_TARGET {
                    self.stranger = None;
                } else if let Some(asked) = self.asked.take() {
                    // It strikes with something else at once.
                    self.strikes[asked].ready = Some(now + REFUSED);
                    self.next = Some(now);
                }
            }
            Packet::EntityStateUpdate(state)
                if self.stranger == Some(state.unique_id) && state.is_death() =>
            {
                self.stranger = None;
            }
            _ => {}
        }
    }

    /// What it sends now. The scene's clock runs from `signal` on.
    pub fn act(&mut self, now: Instant, signal: Option<Instant>) -> Vec<Packet> {
        if self.uid.is_none() {
            return Vec::new();
        }
        let learn = std::mem::take(&mut self.learn).into_iter();
        let learn = learn.map(|ref_skill_id| SkillLearnRequest { ref_skill_id }.into());
        let mut out: Vec<Packet> = learn.collect();
        // A strike would take the cape off that it is putting on.
        if let Some(at) = self.dresses {
            if at <= now {
                self.dresses = Some(now + DRESSES);
                out.push(CapeRequest { cape: self.cape }.into());
            }
            return out;
        }
        let Some(first) = signal.map(|signal| signal + self.sets_out) else {
            return out;
        };
        if now < self.next.unwrap_or(first) || !self.field.bodies()[self.me].lives {
            return out;
        }
        let Some(foe) = self.stranger.or_else(|| self.field.foe(self.me)) else {
            return out;
        };
        let [short, long] = self.beat_ms;
        let beat = short + u64::from(self.rng.next()) % (long - short + 1);
        self.next = Some(now + Duration::from_millis(beat));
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

fn cast(ref_skill_id: u32, target: ActionTarget) -> Packet {
    let cast = ActionCommand::CastSkill {
        ref_skill_id,
        target,
    };
    ObjectActionRequest::Execute(cast).into()
}

#[cfg(test)]
mod tests {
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

    /// Two of each side, the blue ones 100 and 130 units from the red ones. All are in the
    /// world and wear their capes, but `rot001`, the first given back, which is only about
    /// to enter.
    fn field(now: Instant) -> [Fighter; 4] {
        let rules: Rules = toml::from_str(RULES).unwrap();
        let account = |(user, x, z): (&str, f64, f64)| Account {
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
        };
        let accounts = [
            ("rot001", 1900.0, 0.0),
            ("rot002", 1900.0, 10.0),
            ("blau001", 2000.0, 0.0),
            ("blau002", 2030.0, 10.0),
        ]
        .map(account);
        let field = Arc::new(Field::new(&rules, &accounts));
        let mut bots = [0, 1, 2, 3]
            .map(|me| Fighter::new(&rules, &field, me, &accounts[me]).expect("on a side"));
        for bot in &mut bots[1..] {
            enters(bot, now);
            bot.act(now, None);
            wears(bot, now);
        }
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
}
