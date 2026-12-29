//! What all players do together while a hunt goes on: the missions of the server (0x34F2)
//! [F OpenVSRO, e404152d5].
//!
//! Each counts something, whoever does it, until it has its goal, which grows with the number of
//! players. Then everybody gets its reward and it begins anew. That one is done can count for
//! another: so the snowmen bring the White Knight, and he the Princess.
//!
//! The original has its numbers in its database, which we do not have. The goals, how much the
//! rewards are and where the monsters come up are our own choice [S], and so is that the server
//! starts to count anew when it is started.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use packets::agent::server_mission::{
    MissionOfGoal, MissionReward, MissionStand, MissionStands, MissionWhom, Running, RunningReward,
    ServerMission,
};
use packets::Packet;

use super::HUNTS;
use crate::boosts::{Boosts, Value};
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::sight;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::{SessionId, World};

pub(super) struct Mission {
    /// `SN_SERVER_EVENT_MISSION_<id>` is its name.
    id: u32,
    counts: Deed,
    /// How many it takes, and how many more for each player.
    goal: (u32, u32),
    reward: Reward,
    /// Whether the client has a window for it.
    shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Deed {
    /// So-Ok gave a gift.
    Gift,
    /// A prey of the hunt fell.
    Kill,
    /// The mission of this number was done.
    Mission(u32),
}

enum Reward {
    /// More EXP and SP-EXP for a time.
    Exp,
    /// A monster comes to who did the last of it: the first of eight, one for each of [`LEVELS`].
    Monster(u32),
}

pub(super) const WINTER: [Mission; 4] = [
    Mission {
        id: 30001,
        counts: Deed::Gift,
        goal: (1, 1),
        reward: Reward::Exp,
        shown: false,
    },
    Mission {
        id: SNOWMEN_FELL,
        counts: Deed::Kill,
        goal: (10, 10),
        reward: Reward::Exp,
        shown: true,
    },
    Mission {
        id: KNIGHT_CAME,
        counts: Deed::Mission(SNOWMEN_FELL),
        goal: (2, 0),
        reward: Reward::Monster(WHITE_KNIGHT),
        shown: false,
    },
    Mission {
        id: 30004,
        counts: Deed::Mission(KNIGHT_CAME),
        goal: (3, 0),
        reward: Reward::Monster(PRINCESS),
        shown: false,
    },
];

const SNOWMEN_FELL: u32 = 30002;
const KNIGHT_CAME: u32 = 30003;

/// `MOB_EV_WINTER_WHITEKNIGHT_20`
pub(super) const WHITE_KNIGHT: u32 = 28812;
/// `MOB_EV_WINTER_PRINCESS_20`
pub(super) const PRINCESS: u32 = 28820;

/// The levels that both of them are there for, by their names [V PK2].
const LEVELS: [u8; 8] = [20, 24, 30, 40, 60, 80, 90, 100];

/// How far from the character they come up.
const AWAY: f32 = 40.0;

/// How long a reward runs, in seconds.
const SECONDS: u32 = 30 * 60;

/// How much more EXP and SP-EXP it gives. Two that run together give as much again, the most that
/// the original allows.
const MORE: f32 = 0.5;

/// Of each mission of the hunts that go on, by its number.
#[derive(Default)]
pub(super) struct Missions(pub BTreeMap<u32, Progress>);

#[derive(Default)]
pub(super) struct Progress {
    count: u32,
    goal: u32,
    /// The second, in Unix time, at which its reward ends. `None` if none runs.
    pub ends: Option<u64>,
    /// The monster that it brought last.
    brought: Option<u32>,
}

pub(super) fn register(r: &mut Registrar) {
    r.state::<Missions>();
    r.boosts(adds);
    r.on_enter(resume);
    r.timer(Stage::Timers, tend);
}

/// The hunt of `missions` begins or ends.
pub(super) fn turn(world: &mut World, missions: &[Mission], begins: bool) {
    for mission in missions {
        let id = mission.id;
        if begins {
            let goal = goal(world, mission);
            let progress = Progress {
                goal,
                ..Progress::default()
            };
            world.state_mut::<Missions>().0.insert(id, progress);
            let begins = ServerMission::Begins {
                mission: id,
                shown: mission.shown.into(),
                goal: mission.shown.then_some(goal),
            };
            tell(world, begins);
        } else if let Some(progress) = world.state_mut::<Missions>().0.remove(&id) {
            if progress.ends.is_some() {
                tell_over(world, id);
            }
            send_away(world, progress.brought);
            tell(world, ServerMission::Ends { mission: id });
        }
    }
}

fn goal(world: &World, mission: &Mission) -> u32 {
    let (least, each) = mission.goal;
    least + each * world.players().count() as u32
}

/// `deed` was done so many times `more`, last by the character `uid`.
pub(super) fn count(world: &mut World, missions: &[Mission], deed: Deed, more: u32, uid: u32) {
    for mission in missions.iter().filter(|mission| mission.counts == deed) {
        let all = &mut world.state_mut::<Missions>().0;
        let Some(progress) = all.get_mut(&mission.id) else {
            continue;
        };
        progress.count += more;
        if progress.count >= progress.goal {
            done(world, missions, mission, uid);
        } else if mission.shown {
            let stand = MissionOfGoal {
                mission: mission.id,
                count: progress.count,
                goal: progress.goal,
            };
            tell(world, stands(vec![stand]));
        }
    }
}

/// `mission` has its goal, by what the character `uid` did.
fn done(world: &mut World, missions: &[Mission], mission: &Mission, uid: u32) {
    let id = mission.id;
    let goal = goal(world, mission);
    let mut anew = Progress {
        goal,
        ..Progress::default()
    };
    let what = match mission.reward {
        Reward::Exp => {
            anew.ends = Some(unix_now() + u64::from(SECONDS));
            MissionReward::Exp {
                seconds: SECONDS,
                exp: MORE,
                skill_exp: MORE,
            }
        }
        Reward::Monster(first) => {
            let ref_id = first + rank(world, uid);
            anew.brought = come_up(world, ref_id, uid);
            MissionReward::Monster { ref_id }
        }
    };
    let before = world.state_mut::<Missions>().0.insert(id, anew);
    if before.as_ref().is_some_and(|before| before.ends.is_some()) {
        // the original client leaves a reward alone that it has already
        tell_over(world, id);
    }
    send_away(world, before.and_then(|before| before.brought));
    let stand = match mission.shown {
        true => MissionStand::Goal { count: 0, goal },
        false => MissionStand::Same,
    };
    let done = ServerMission::Done {
        mission: id,
        whom: MissionWhom::All,
        stand,
        reward: id,
        what,
    };
    tell(world, done);
    count(world, missions, Deed::Mission(id), 1, uid);
}

/// Which of [`LEVELS`] is that of the character `uid`: the last one that it has.
fn rank(world: &World, uid: u32) -> u32 {
    let level = world.player(uid).map_or(0, |player| player.character.level);
    let reached = LEVELS.iter().filter(|least| **least <= level).count();
    reached.saturating_sub(1) as u32
}

/// The monster `ref_id` comes up near the character `uid`. The original does not tell that it
/// appeared, as it does of other unique monsters: that the mission is done says so.
fn come_up(world: &mut World, ref_id: u32, uid: u32) -> Option<u32> {
    let at = world.player(uid)?.character.position;
    let angle = world.chance().f32() * TAU;
    let (Ok(place) | Err(place)) = world.refdata().ground.beside(at, angle, AWAY);
    let monster = world.place_monster(ref_id, place)?;
    sight::monster_returned(world, monster);
    Some(monster)
}

/// The monster that a mission brought goes if it still lives, for the next one or with the hunt.
fn send_away(world: &mut World, monster: Option<u32>) {
    let lives = |uid: &u32| world.monster(*uid).is_some_and(|monster| monster.hp > 0);
    if let Some(uid) = monster.filter(lives) {
        world.dismiss(uid);
    }
}

/// What the rewards that run add to what a kill gives ([`Value::Exp`]).
fn adds(world: &World, _: u32) -> Boosts {
    let all = world.state::<Missions>().0.values();
    let rewards = all.filter(|progress| progress.ends.is_some()).count();
    let percent = 100.0 * MORE * rewards as f32;
    let both = [Value::Exp, Value::SkillExp].into_iter();
    both.map(|value| Boosts::percent(value, percent)).sum()
}

/// Each second the rewards whose time is over end.
fn tend(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let now = unix_now();
    let mut over = vec![];
    for (id, progress) in &mut world.state_mut::<Missions>().0 {
        if progress.ends.take_if(|ends| *ends <= now).is_some() {
            over.push(*id);
        }
    }
    for mission in over {
        tell_over(world, mission);
    }
}

/// The character `uid` came into the game, at the login or after a teleport. Its client is told
/// how far the missions are that it has a window for, and which rewards run.
fn resume(world: &mut World, uid: u32) {
    let session = world.player(uid).expect("it came in").session;
    let now = unix_now();
    let all = &world.state::<Missions>().0;
    let shown = HUNTS.iter().flat_map(|hunt| hunt.missions);
    let shown = shown.filter(|mission| mission.shown);
    let shown = shown.filter_map(|mission| {
        let progress = all.get(&mission.id)?;
        Some(MissionOfGoal {
            mission: mission.id,
            count: progress.count,
            goal: progress.goal,
        })
    });
    let shown: Vec<_> = shown.collect();
    let rewards = all.iter().filter_map(|(id, progress)| {
        let left = progress.ends?.saturating_sub(now);
        Some(RunningReward {
            mission: *id,
            reward: *id,
            what: Running::Exp {
                seconds: SECONDS,
                exp: MORE,
                skill_exp: MORE,
                left: left as u32,
            },
        })
    });
    let rewards: Vec<_> = rewards.collect();
    if !shown.is_empty() {
        world.send(session, Packet::ServerMission(stands(shown)));
    }
    if !rewards.is_empty() {
        let rewards = ServerMission::Rewards { rewards };
        world.send(session, Packet::ServerMission(rewards));
    }
}

fn stands(missions: Vec<MissionOfGoal>) -> ServerMission {
    let stands = MissionStands::Goals { missions };
    ServerMission::Stands { stands }
}

fn tell_over(world: &mut World, mission: u32) {
    let reward = mission;
    tell(world, ServerMission::RewardEnds { mission, reward });
}

fn tell(world: &mut World, told: ServerMission) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::ServerMission(told));
}

/// The mission `id` has its goal now, as if the character `uid` had done the rest. False if there
/// is no such character, or if the hunt of the mission does not go on.
pub fn fulfil(world: &mut World, id: u32, uid: u32) -> bool {
    let goes_on = world.state::<Missions>().0.contains_key(&id);
    if !goes_on || world.player(uid).is_none() {
        return false;
    }
    for hunt in HUNTS {
        for mission in hunt.missions.iter().filter(|mission| mission.id == id) {
            done(world, hunt.missions, mission, uid);
        }
    }
    true
}
