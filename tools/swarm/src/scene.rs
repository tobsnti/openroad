//! The scene: what the bots do in the world, as data.
//!
//! Idea: the behaviour is a small file (`szenen/*.toml`), not code spread over the
//! bots. Two things can stand in it, alone or together. A **beat**: a place
//! (region, centre, radius) and a weight for each thing a bot may do at each
//! beat (`laufen = 6`, `stehen = 4` is walking six beats in ten). **Cues**: a
//! script by the clock, "at second 4.2 everybody plays emote 2, at 7.4 every
//! second one laughs", for scenes in which everybody stands where the world file
//! put it (`face_step` turns it to the centre by one step). A **fight** (`fight.rs`)
//! and an **ablauf** (`ablauf.rs`) can stand beside them, and so can **jobs**
//! (`jobs.rs`), **skills** (`skills.rs`), **shops** (`shops.rs`), a **siege**
//! (`sieges.rs`) and a **world** with copies (`worlds.rs`).
//! `bot.rs` only carries an action out.

use std::time::Duration;

use serde::Deserialize;

use crate::ablauf::{self, Role};
use crate::fight::Rules;
use crate::jobs;
use crate::shops;
use crate::sieges;
use crate::skills;
use crate::worlds;

#[derive(Debug, Deserialize)]
pub struct Scene {
    pub name: String,
    pub region: u16,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// How far from the centre a bot walks at a beat, in the game's units.
    #[serde(default)]
    pub radius: i32,
    /// The same along z; `radius` unless set, so a street can be long and narrow.
    pub radius_z: Option<i32>,
    /// Each bot walks about its own place, where the world file's `steht` put it,
    /// instead of about the centre: for a world spread over many squares.
    #[serde(default)]
    pub own_place: bool,
    /// Milliseconds between two decisions of one bot (each varies by a third); 0 = no beat.
    #[serde(default)]
    pub beat_ms: u64,
    #[serde(default)]
    pub weights: Weights,
    #[serde(default)]
    pub say: Vec<String>,
    #[serde(default)]
    pub emotes: Vec<u8>,
    /// Once in the world a bot takes one step of this many units towards the centre; 0 = none.
    #[serde(default)]
    pub face_step: f64,
    /// What starts the clock of the cues.
    #[serde(default)]
    pub start: Start,
    #[serde(default)]
    pub cue: Vec<Cue>,
    pub fight: Option<Rules>,
    /// What bots do one after another, in roles (`ablauf.rs`).
    #[serde(default)]
    pub ablauf: Vec<Role>,
    /// Bots with a job (`jobs.rs`).
    pub jobs: Option<jobs::Rules>,
    /// Bots that take a fortress (`sieges.rs`): what the steps `siege` of the ablauf go by.
    pub siege: Option<sieges::Rules>,
    /// A world that has copies (`worlds.rs`): what the steps `world` of the ablauf go by.
    pub world: Option<worlds::Rules>,
    /// Bots that cast every skill (`skills.rs`).
    pub skills: Option<skills::Rules>,
    /// Bots that go shopping (`shops.rs`).
    pub shops: Option<shops::Rules>,
}

/// What starts the clock of the cues.
#[derive(Debug, Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    /// The moment all bots are in the world (the line `bereit`).
    #[default]
    Ready,
    /// The first `0x3091` a bot receives, for each bot.
    FirstEmote,
}

#[derive(Debug, Deserialize, Default)]
pub struct Weights {
    #[serde(default)]
    pub stand: u32,
    #[serde(default)]
    pub walk: u32,
    #[serde(default)]
    pub sit: u32,
    #[serde(default)]
    pub say: u32,
    #[serde(default)]
    pub emote: u32,
}

impl Weights {
    pub fn total(&self) -> u32 {
        self.stand + self.walk + self.sit + self.say + self.emote
    }
}

/// One entry of the script. It applies to bot `n` (the number in the order of the
/// accounts, from 0) if `who` is absent or names it, and `every`/`from` select it;
/// bot `n` is `each * n` seconds later than `at`.
#[derive(Debug, Deserialize)]
pub struct Cue {
    pub at: f64,
    #[serde(default)]
    pub each: f64,
    pub who: Option<Vec<usize>>,
    pub every: Option<usize>,
    #[serde(default)]
    pub from: usize,
    pub emote: Option<u8>,
    pub say: Option<Vec<String>>,
    #[serde(default)]
    pub sit: bool,
    #[serde(default)]
    pub stand: bool,
}

/// Whether a cue or a role takes bot `n`: `who` names it, if given, and it is
/// every `every`-th from the `from`-th on, if that is given.
pub fn picks(who: Option<&[usize]>, every: Option<usize>, from: usize, n: usize) -> bool {
    who.is_none_or(|who| who.contains(&n))
        && every.is_none_or(|every| n >= from && (n - from) % every == 0)
}

#[derive(Clone, Debug, PartialEq)]
pub enum CueAction {
    Emote(u8),
    Say(String),
    Sit,
    Stand,
}

/// The action a random draw falls on.
/// The order is that of `Weights`; `main.rs` counts by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Stand,
    Walk,
    Sit,
    Say,
    Emote,
}

impl Scene {
    pub fn parse(text: &str) -> Result<Scene, String> {
        let scene: Scene = toml::from_str(text).map_err(|e| e.to_string())?;
        let w = &scene.weights;
        if w.total() == 0
            && scene.cue.is_empty()
            && scene.fight.is_none()
            && scene.ablauf.is_empty()
            && scene.jobs.is_none()
            && scene.skills.is_none()
            && scene.shops.is_none()
        {
            let what = "weights, cues, fight, ablauf, jobs, skills or shops";
            return Err(format!("the scene has no {what}"));
        }
        if w.total() > 0
            && (scene.beat_ms == 0 || scene.radius < 0 || scene.radius_z.is_some_and(|r| r < 0))
        {
            return Err("with weights beat_ms must be above 0 and radius not below 0".to_owned());
        }
        if w.say > 0 && scene.say.is_empty() {
            return Err("say has a weight but no sentences".to_owned());
        }
        if w.emote > 0 && scene.emotes.is_empty() {
            return Err("emote has a weight but no codes".to_owned());
        }
        for (i, cue) in scene.cue.iter().enumerate() {
            let what = usize::from(cue.emote.is_some())
                + usize::from(cue.say.is_some())
                + usize::from(cue.sit)
                + usize::from(cue.stand);
            if what != 1 {
                return Err(format!("cue {i}: exactly one of emote, say, sit, stand"));
            }
            if cue.every == Some(0) || cue.at < 0.0 || cue.each < 0.0 {
                return Err(format!("cue {i}: every above 0, at and each not below 0"));
            }
            if cue.say.as_ref().is_some_and(Vec::is_empty) {
                return Err(format!("cue {i}: say has no sentences"));
            }
        }
        scene.fight.as_ref().map_or(Ok(()), Rules::check)?;
        scene.jobs.as_ref().map_or(Ok(()), jobs::Rules::check)?;
        let siege = scene.siege.as_ref();
        siege.map_or(Ok(()), sieges::Rules::check)?;
        let world = scene.world.as_ref();
        world.map_or(Ok(()), worlds::Rules::check)?;
        let skills = scene.skills.as_ref();
        skills.map_or(Ok(()), skills::Rules::check)?;
        ablauf::check(&scene.ablauf)?;
        Ok(scene)
    }

    /// The action a draw falls on.
    pub fn action(&self, draw: u32) -> Action {
        let w = &self.weights;
        let mut left = draw % w.total();
        for (weight, action) in [
            (w.stand, Action::Stand),
            (w.walk, Action::Walk),
            (w.sit, Action::Sit),
            (w.say, Action::Say),
            (w.emote, Action::Emote),
        ] {
            if left < weight {
                return action;
            }
            left -= weight;
        }
        Action::Stand
    }

    /// The script of bot `n`, by the time after the start.
    pub fn script(&self, n: usize) -> Vec<(Duration, CueAction)> {
        let mut out = Vec::new();
        for cue in &self.cue {
            if !picks(cue.who.as_deref(), cue.every, cue.from, n) {
                continue;
            }
            let action = if let Some(emote) = cue.emote {
                CueAction::Emote(emote)
            } else if let Some(lines) = &cue.say {
                let at = cue
                    .who
                    .as_ref()
                    .and_then(|who| who.iter().position(|w| *w == n))
                    .unwrap_or(n);
                CueAction::Say(lines[at % lines.len()].clone())
            } else if cue.sit {
                CueAction::Sit
            } else {
                CueAction::Stand
            };
            out.push((
                Duration::from_secs_f64(cue.at + cue.each * n as f64),
                action,
            ));
        }
        out.sort_by_key(|(at, _)| *at);
        out
    }
}

/// A small generator, one per bot: the swarm needs spread, not secrecy.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    /// A number in `low..=high`.
    pub fn between(&mut self, low: i32, high: i32) -> i32 {
        low + (self.next() % (high - low + 1) as u32) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEAT: &str = r#"
name = "platz"
region = 25000
x = 969
y = 0
z = 1419
radius = 150
beat_ms = 1500
say = ["hello"]
emotes = [1, 2]

[weights]
stand = 4
walk = 6
say = 1
"#;

    const FEST: &str = r#"
name = "fest"
region = 25256
x = 964
y = 20
z = 430
face_step = 4
start = "first_emote"

[[cue]]
at = 0.5
each = 0.1
emote = 3

[[cue]]
at = 0.8
who = [4, 12]
say = ["Welcome!", "Cheers!"]

[[cue]]
at = 7.4
every = 2
from = 1
emote = 5
"#;

    #[test]
    fn a_beat_scene_reads_and_its_weights_split_the_draws() {
        let scene = Scene::parse(BEAT).unwrap();
        assert_eq!((scene.region, scene.radius), (25000, 150));
        let all: Vec<Action> = (0..11).map(|d| scene.action(d)).collect();
        assert_eq!(all.iter().filter(|a| **a == Action::Stand).count(), 4);
        assert_eq!(all.iter().filter(|a| **a == Action::Walk).count(), 6);
        assert_eq!(all.iter().filter(|a| **a == Action::Say).count(), 1);
    }

    #[test]
    fn a_scene_that_cannot_run_is_refused() {
        let no_weights = BEAT.replace("stand = 4\nwalk = 6\nsay = 1", "stand = 0");
        assert!(Scene::parse(&no_weights).is_err());
        let no_sentences = BEAT.replace("say = [\"hello\"]", "");
        assert!(Scene::parse(&no_sentences).is_err());
        let two_things = FEST.replace("emote = 3", "emote = 3\nsit = true");
        assert!(Scene::parse(&two_things).is_err());
    }

    #[test]
    fn the_scene_of_the_battle_reads() {
        let scene = include_str!("../szenen/schlacht.toml");
        assert!(Scene::parse(scene).unwrap().fight.is_some());
        assert!(Scene::parse(&scene.replace("cape = 3", "cape = 6")).is_err());
    }

    #[test]
    fn the_cues_pick_their_bots_and_each_bot_is_later_by_each() {
        let scene = Scene::parse(FEST).unwrap();
        assert_eq!(scene.start, Start::FirstEmote);
        let four: Vec<(u128, CueAction)> = scene
            .script(4)
            .into_iter()
            .map(|(at, a)| (at.as_millis(), a))
            .collect();
        assert_eq!(
            four,
            [
                (800, CueAction::Say("Welcome!".to_owned())),
                (900, CueAction::Emote(3))
            ]
        );
        // bot 12 is the second of `who`: its own sentence; 5 is odd and from 1: it nods
        assert!(scene
            .script(12)
            .iter()
            .any(|(_, a)| *a == CueAction::Say("Cheers!".to_owned())));
        assert!(scene
            .script(5)
            .iter()
            .any(|(_, a)| *a == CueAction::Emote(5)));
        assert!(!scene
            .script(4)
            .iter()
            .any(|(_, a)| *a == CueAction::Emote(5)));
    }

    #[test]
    fn the_generator_stays_in_its_range_and_differs_by_seed() {
        let (mut a, mut b) = (Rng::new(1), Rng::new(2));
        let first: Vec<i32> = (0..20).map(|_| a.between(-5, 5)).collect();
        assert!(first.iter().all(|n| (-5..=5).contains(n)));
        let other: Vec<i32> = (0..20).map(|_| b.between(-5, 5)).collect();
        assert_ne!(first, other);
    }

    #[test]
    fn the_scenes_that_come_with_the_program_read() {
        for (name, text) in crate::SCENES {
            assert!(Scene::parse(text).is_ok(), "{name}");
        }
    }
}
