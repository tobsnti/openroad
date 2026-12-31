//! The states a hit brings ([`Ailment`]) onto whoever takes it: a monster, a companion, a
//! character on foot, and in the saddle the mount. Each landed hit draws for each state in
//! the imbue's row, then for each in the attack's own; [`KINDS`] says what a state does. A
//! character keeps off its share of the strength by what it wears, and all others by their
//! rows. A state runs until its strength is used up, and only a stronger one of its kind
//! takes its place [F OpenVSRO, e404152d5].
//!
//! What a state takes off the values of a character is a part of its [`Boosts`], so
//! whoever reckons with them has it already.

use std::collections::BTreeMap;

use packets::agent::entity_spawn::SpawnedEntity;
use packets::agent::ingame::{
    Ailment, AilmentDamage, EntityHwanSpeedUpdate, EntitySpeedUpdate, StateBoard, StateSlot,
    BARS_SOURCE_AILMENT,
};
use packets::Packet;
use sro_textdata::nest::RefObjChar;
use sro_textdata::skilldata::SkillDataRow;

use super::attack::{break_off, lost, tell_hp};
use super::damage::comes_up;
use super::{blow, target};
use crate::boosts::{Boosts, Value};
use crate::features::buff::api as buff;
use crate::features::movement::api::{halt, update_speeds};
use crate::monster::Pace;
use crate::refdata::{AttackSkill, Cure, RefData};
use crate::registrar::Registrar;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
use crate::values;
use crate::walk::in_world;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Ailments>();
    r.timer(Stage::Combat, step);
    r.boosts(weakened);
    r.dimension("restraint", |world, uid| motion(world, uid).unwrap_or(0));
    r.look(shows);
    r.companion_look(shows);
    r.on_leave(|world, uid| {
        forget(world, uid);
        let ailments = world.state_mut::<Ailments>();
        ailments.of.remove(&uid);
        ailments.still.remove(&uid);
    });
}

/// Who comes to see `uid`, which is no monster, is shown how it stands and at what pace it acts.
fn shows(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let Some(state) = &mut shown.state else {
        return;
    };
    if let Some(motion) = motion(world, uid) {
        state.motion_state = motion;
    }
    let pace = pace(world, uid);
    if pace != Pace::FULL {
        state.hwan_speed = 100.0 * pace.lasts;
    }
}

/// The motions of who is frozen or thaws and of who is stunned, by their numbers in 0x3015
/// and in the dimension `restraint` of `server/data/msgfilter.tsv`.
const MOTION_FROZEN: u8 = 10;
const MOTION_STUNNED: u8 = 9;

/// A state and the parameter of a skill row that brings it.
struct Kind {
    key: &'static str,
    ailment: Ailment,
    /// What a row keeps off, in percent: of its strength, or of the chance of one with a
    /// level.
    resist: fn(&RefObjChar) -> u32,
    runs: Runs,
    effect: Effect,
}

/// What the arguments of its parameter say of a state.
enum Runs {
    /// Its strength, its chance in percent, and a third for what the state does. It lasts
    /// `ms` for each point of its strength, and `pill` is which of the `points` of a pill
    /// are against it ([`cure`]).
    Strength { ms: u32, pill: usize },
    /// How long it lasts in ms, its chance in percent, and its level: a tenth of that of
    /// who brings it, if it is 0 ([`fades`]) [F OpenVSRO, e404152d5]. Then two for what the
    /// state does.
    Level,
}

/// What a state does to who has it.
enum Effect {
    /// It takes HP off it every [`TICK`]: by its value, and the MAR and the HP of who has it.
    Takes(fn(u32, f32, u32) -> u32),
    /// It stands still, also while it thaws ([`THAW`]).
    Freezes,
    /// It goes and acts at this pace, but of two such states only the slower one counts.
    Slows(Pace),
    /// It has less of its parry, by its value in percent.
    Shocks,
    /// It takes its value every [`TICK`], the last HP too, and who has it has less of both
    /// its defenses, by its second value in percent.
    Bleeds,
    /// It stands still, until a hit wakes it ([`rouse`]).
    Stuns,
    /// It has less of this defense, by its value, but at most by [`spare`].
    Lowers(Value),
    /// Its hits deal less, by its value in percent.
    Dulls,
    /// Hits on it deal more, by its value in percent.
    Bares,
    /// It is a [`zombie`].
    Spoils,
}

/// The captured fires, of strength 30 and 54 on a monster whose row keeps 40
/// percent off, burned 14.3 and 25.5 s, but burn 13.5 and 24.0 s here: only 36
/// percent were kept off there, and why is not known [U]. A poison takes its
/// value, but never the last HP. Only fires were captured.
static KINDS: [Kind; 13] = [
    Kind {
        key: "fz",
        ailment: Ailment::Freezing,
        resist: |monster| monster.freezing,
        runs: Runs::Strength { ms: 97, pill: 0 },
        effect: Effect::Freezes,
    },
    Kind {
        key: "fb",
        ailment: Ailment::Frostbite,
        resist: |monster| monster.frostbite,
        runs: Runs::Strength { ms: 250, pill: 1 },
        effect: Effect::Slows(Pace {
            goes: 0.5,
            lasts: 2.0,
        }),
    },
    Kind {
        key: "es",
        ailment: Ailment::ElectricShock,
        resist: |monster| monster.shock,
        runs: Runs::Strength { ms: 500, pill: 3 },
        effect: Effect::Shocks,
    },
    Kind {
        key: "bu",
        ailment: Ailment::Burn,
        resist: |monster| monster.burn,
        runs: Runs::Strength { ms: 750, pill: 2 },
        effect: Effect::Takes(|level, absorption, _| burn(level, absorption)),
    },
    Kind {
        key: "ps",
        ailment: Ailment::Poison,
        resist: |monster| monster.poison,
        runs: Runs::Strength { ms: 1000, pill: 4 },
        effect: Effect::Takes(|damage, _, hp| damage.min(hp - 1)),
    },
    Kind {
        key: "zb",
        ailment: Ailment::Zombie,
        resist: |monster| monster.zombie,
        runs: Runs::Strength { ms: 750, pill: 5 },
        effect: Effect::Spoils,
    },
    Kind {
        key: "sl",
        ailment: Ailment::Dull,
        resist: |monster| monster.slow,
        runs: Runs::Level,
        effect: Effect::Slows(Pace {
            goes: 0.75,
            lasts: 1.25,
        }),
    },
    Kind {
        key: "bl",
        ailment: Ailment::Bleed,
        resist: |monster| monster.bleeding,
        runs: Runs::Level,
        effect: Effect::Bleeds,
    },
    Kind {
        key: "st",
        ailment: Ailment::Stun,
        resist: |monster| monster.stun,
        runs: Runs::Level,
        effect: Effect::Stuns,
    },
    Kind {
        key: "cspd",
        ailment: Ailment::Decay,
        resist: |monster| monster.decay,
        runs: Runs::Level,
        effect: Effect::Lowers(Value::PhyDefense),
    },
    Kind {
        key: "csmd",
        ailment: Ailment::Weaken,
        resist: |monster| monster.weaken,
        runs: Runs::Level,
        effect: Effect::Lowers(Value::MagDefense),
    },
    Kind {
        key: "cssr",
        ailment: Ailment::Impotent,
        resist: |monster| monster.impotent,
        runs: Runs::Level,
        effect: Effect::Dulls,
    },
    Kind {
        key: "csit",
        ailment: Ailment::Division,
        resist: |monster| monster.division,
        runs: Runs::Level,
        effect: Effect::Bares,
    },
];

/// How often a state takes HP: every 2.07 to 2.13 s [V capture, peer vSRO], as
/// the original lets more than 2 s pass [F OpenVSRO, e404152d5].
const TICK: u64 = 21 * STEPS_PER_SECOND / 10;

/// How long who was frozen still stands when it is frozen no more: 1.5 s
/// [F OpenVSRO, e404152d5].
const THAW: u64 = 3 * STEPS_PER_SECOND / 2;

/// How often a hit wakes who is stunned, in percent [F OpenVSRO, e404152d5].
const WAKES: i32 = 25;

/// How long a state of `ms` lasts, and its chance of `percent`, on a target that is `above`
/// levels over ten times that of the state: 2.5 percent less for each, but at least a
/// half, and 5 percent less often, but at least a tenth [F OpenVSRO, e404152d5].
fn fades(ms: u32, percent: u32, above: u32) -> (u32, u32) {
    let left = |each, least| 1000u32.saturating_sub(above * each).max(least);
    (ms * left(25, 500) / 1000, percent * left(50, 100) / 1000)
}

/// What a fire of `level` takes: the original's table of 140 levels, which this
/// formula gives exactly, less the MAR of who burns [F OpenVSRO, e404152d5].
fn burn(level: u32, absorption: f32) -> u32 {
    let level = f64::from(level);
    let growth = 1.02f64.powf(level - 1.0);
    let heat = ((level + 7.0) * (level + 100.0) / 100.0 * growth).round();
    (heat / (1.0 + f64::from(absorption) / 100.0)) as u32
}

#[derive(Default)]
struct Ailments {
    /// Who suffers, by its uid.
    of: BTreeMap<u32, Sufferer>,
    /// The step until which each stands that was frozen, but for the monsters.
    still: BTreeMap<u32, u64>,
    /// The counters of the draws ([`comes_up`]) by who brings the states, and the state:
    /// one for all its skills [F OpenVSRO, e404152d5]. Who is stunned has one for its
    /// waking ([`rouse`]).
    counters: BTreeMap<u32, BTreeMap<&'static str, i32>>,
}

#[derive(Default)]
struct Sufferer {
    running: Vec<Running>,
    /// The mask that who sees it was told last.
    told: u32,
}

#[derive(Clone, Copy)]
struct Running {
    kind: &'static Kind,
    /// Its strength or its level.
    strength: u32,
    lasts_ms: u32,
    /// What the last arguments of its parameter say of its effect.
    values: [u32; 2],
    /// Whose hit brought it.
    by: u32,
    ends: u64,
    /// The step it takes HP next.
    takes_at: u64,
}

/// Whether the row of `skill`, which deals no damage, brings a state or a threat and has
/// nothing that is not read, so that nobody pays for a skill that does less than its row says.
pub(super) fn only_brings(refdata: &RefData, skill: u32) -> bool {
    let state = |key| KINDS.iter().any(|kind| kind.key == key);
    let brings = |key| state(key) || matches!(key, "tant" | "tnt2");
    let read = |key| brings(key) || matches!(key, "pwtt" | "efr" | "getv" | "reqi");
    let row = refdata.skill(skill);
    row.is_some_and(|row| {
        row.params().any(|(key, _)| brings(key)) && row.params().all(|(key, _)| read(key))
    })
}

/// What `uid` takes of a hit with `skill`, in percent: more while it has a state of the mask
/// in that skill's `'atca'` [F OpenVSRO, e404152d5].
pub(super) fn taken(world: &World, uid: u32, skill: u32) -> u32 {
    let row = world.refdata().skill(skill);
    let Some(&[mask, more]) = row.and_then(|row| row.param("atca")) else {
        return 100;
    };
    let sufferer = world.state::<Ailments>().of.get(&uid);
    let named = |r: &Running| i64::from(r.kind.ailment.bit()) & mask != 0;
    if sufferer.is_some_and(|sufferer| sufferer.running.iter().any(named)) {
        100 + more as u32
    } else {
        100
    }
}

/// `struck` hits of `by` landed on `uid`, or on the mount under it, with the states of
/// `skill`.
pub(super) fn bring(world: &mut World, by: u32, uid: u32, skill: u32, struck: u32) {
    let uid = world.mover(uid);
    let names = |row: &SkillDataRow| KINDS.iter().any(|kind| row.param(kind.key).is_some());
    if !lives(world, uid) || !world.refdata().skill(skill).is_some_and(names) {
        return;
    }
    let resists = target::creature(world, uid).map_or_else(RefObjChar::default, |c| c.resists);
    let now = world.steps();
    let boosts = world.boosts(uid);
    let level = |uid| u32::from(target::level(world, uid));
    let row = world.refdata().skill(skill);
    let arguments = |kind: &'static Kind| {
        let arguments = row?.param(kind.key)?;
        let at = |n: usize| arguments.get(n).map_or(0, |argument| *argument as u32);
        let left = 100 - (kind.resist)(&resists).min(100);
        let (strength, lasts_ms, chance, values) = match kind.runs {
            Runs::Strength { ms, .. } => {
                let strength = boosts.weakened(at(0) * left / 100, kind.ailment);
                (strength, strength * ms, at(1), [at(2), 0])
            }
            Runs::Level => {
                let own = if at(2) == 0 { level(by) / 10 } else { at(2) };
                let above = level(uid).saturating_sub(10 * own);
                let (lasts_ms, chance) = fades(at(0), at(1), above);
                let chance = boosts.rarer(chance, kind.ailment, at(2)) * left / 100;
                (own, lasts_ms, chance, [at(3), at(4)])
            }
        };
        let state = Running {
            kind,
            strength,
            lasts_ms,
            values,
            by,
            ends: now + steps(lasts_ms),
            takes_at: now + 1,
        };
        Some((state, chance as i32))
    };
    let states: Vec<_> = KINDS.iter().filter_map(arguments).collect();
    let mut brought = false;
    for (mut state, chance) in states {
        let kind = state.kind;
        if !draws(world, (by, kind.key), chance, struck) || state.strength == 0 {
            continue;
        }
        let ailments = world.state_mut::<Ailments>();
        let running = &mut ailments.of.entry(uid).or_default().running;
        let same = |r: &Running| r.kind.key == kind.key;
        let holds = |r: &Running| same(r) && r.strength >= state.strength && r.ends > now;
        if running.iter().any(holds) {
            continue;
        }
        running.retain(|r| !same(r));
        if let Effect::Lowers(defense) = kind.effect {
            state.values[0] = state.values[0].min(spare(world, uid, defense));
        }
        let ailments = world.state_mut::<Ailments>();
        let running = &mut ailments.of.entry(uid).or_default().running;
        running.push(state);
        // The order of all that tells of them.
        running.sort_by_key(|r| r.kind.ailment.bit());
        brought = true;
        match kind.effect {
            Effect::Takes(_) | Effect::Dulls | Effect::Bares | Effect::Spoils => {}
            Effect::Freezes => {
                let until = state.ends + THAW;
                hold(world, uid, until);
                if world.monster(uid).is_none() {
                    world.state_mut::<Ailments>().still.insert(uid, until);
                }
            }
            Effect::Stuns => hold(world, uid, state.ends),
            Effect::Slows(_) => set_pace(world, uid),
            Effect::Shocks | Effect::Bleeds | Effect::Lowers(_) => tell_values(world, uid),
        }
    }
    if brought {
        tell_board(world, uid);
    }
}

/// How much a state may take off this `defense` of `uid`: 70 percent of what it has now, with
/// all that is added to it [F OpenVSRO, e404152d5].
fn spare(world: &World, uid: u32, defense: Value) -> u32 {
    let hit = AttackSkill {
        magical: defense == Value::MagDefense,
        ..AttackSkill::default()
    };
    let has = f64::from(target::guard(world, uid, &hit).defense.trunc());
    (has - 0.3 * has) as u32
}

/// Whether the counter `of` comes up in one of so many draws as `struck` ([`comes_up`]).
fn draws(world: &mut World, (by, of): (u32, &'static str), chance: i32, struck: u32) -> bool {
    let own = world.state::<Ailments>().counters.get(&by);
    let mut counter = own.and_then(|own| own.get(of).copied()).unwrap_or(chance);
    let mut up = false;
    for _ in 0..struck {
        up |= comes_up(&mut counter, chance, world.chance());
    }
    let counters = &mut world.state_mut::<Ailments>().counters;
    counters.entry(by).or_default().insert(of, counter);
    up
}

/// `uid` is gone or dead, and draws for no more states.
pub(super) fn forget(world: &mut World, uid: u32) {
    world.state_mut::<Ailments>().counters.remove(&uid);
}

/// `struck` hits took HP off `uid`, or off the mount under it: if that is stunned, each may
/// wake it.
pub(super) fn rouse(world: &mut World, uid: u32, struck: u32) {
    let uid = world.mover(uid);
    if !stunned(world, uid) || !draws(world, (uid, "wakes"), WAKES, struck) {
        return;
    }
    let now = world.steps();
    let sufferer = world.state_mut::<Ailments>().of.get_mut(&uid);
    let mut until = now;
    // [`step`] tells that it ends.
    for r in &mut sufferer.expect("it suffers").running {
        match r.kind.effect {
            Effect::Stuns => r.ends = now,
            Effect::Freezes => until = r.ends + THAW,
            _ => {}
        }
    }
    if let Some(monster) = world.monster_mut(uid) {
        monster.still_until = until;
    }
}

/// The states of `uid` that `cure` is for: one with a strength ends as much sooner as so
/// many points of it last as there are against it, and one with a level ends now, if chance
/// will have it. Chance says also which, if it has more than the cure is for
/// [F OpenVSRO, e404152d5].
pub(super) fn cure(world: &mut World, uid: u32, cure: &Cure) {
    let now = world.steps();
    // How much sooner a state ends, and the chance of that in percent.
    let curable = |(n, r): (usize, &Running)| match r.kind.runs {
        Runs::Strength { ms, pill } if cure.points[pill] > 0 => {
            Some((n, steps(cure.points[pill] * ms), 100))
        }
        Runs::Level if cure.ends & r.kind.ailment.bit() != 0 => {
            let above = r.strength.saturating_sub(cure.level).max(1);
            Some((n, u64::MAX, (cure.percent / above) as i32))
        }
        _ => None,
    };
    let mut cured: Vec<_> = running(world, uid)
        .enumerate()
        .filter_map(curable)
        .collect();
    if cured.len() > cure.most {
        world.chance().shuffle(&mut cured);
        cured.truncate(cure.most);
    }
    cured.retain(|(_, _, chance)| *chance >= 100 || draws(world, (uid, "cured"), *chance, 1));
    let Ailments { of, still, .. } = world.state_mut();
    let Some(sufferer) = of.get_mut(&uid) else {
        return;
    };
    for (n, sooner, _) in cured {
        let r = &mut sufferer.running[n];
        r.ends = r.ends.saturating_sub(sooner).max(now);
        if matches!(r.kind.effect, Effect::Freezes) {
            still.insert(uid, r.ends + THAW);
        }
    }
    // Of those that end now, [`step`] tells.
    if sufferer.running.iter().all(|r| r.ends > now) {
        tell_board(world, uid);
    }
}

/// Whether `uid` is in the world and lives.
pub(super) fn lives(world: &World, uid: u32) -> bool {
    if let Some(player) = world.player(uid) {
        return !player.dead;
    }
    let monster = world.monster(uid).map(|monster| monster.hp);
    let companion = || world.companion(uid).map(|companion| companion.hp);
    let mount = || world.ridden(uid).map(|(_, mount)| mount.hp);
    monster
        .or_else(companion)
        .or_else(mount)
        .is_some_and(|hp| hp > 0)
}

/// `uid` stops. A monster does nothing until the step `until`, and a character breaks off
/// what it does and lets its wall go.
pub(crate) fn hold(world: &mut World, uid: u32, until: u64) {
    if let Some(monster) = world.monster_mut(uid) {
        monster.still_until = monster.still_until.max(until);
        world.halt_monster(uid);
    } else if world.companion(uid).is_some() {
        world.halt_companion(uid);
    } else if let Some((rider, _)) = world.ridden(uid) {
        halt(world, rider);
    } else {
        break_off(world, uid);
        buff::let_go(world, uid);
        halt(world, uid);
    }
}

/// At what pace `uid` goes and acts.
pub(crate) fn pace(world: &World, uid: u32) -> Pace {
    let slows = |r: &Running| match r.kind.effect {
        Effect::Slows(pace) => Some(pace),
        _ => None,
    };
    let slower = |a: Pace, b: Pace| if b.goes < a.goes { b } else { a };
    running(world, uid)
        .filter_map(slows)
        .fold(Pace::FULL, slower)
}

/// `uid` goes and acts at its [`pace`] from here, also on the way it is on, and who sees it
/// is told (0x30D0, 0x3200) [F OpenVSRO, e404152d5].
fn set_pace(world: &mut World, uid: u32) {
    let pace = pace(world, uid);
    let observers = world.observers(uid);
    if let Some(monster) = world.monster_mut(uid) {
        if let Some(walk) = &mut monster.walk {
            walk.from = in_world(monster.position);
            walk.speed *= pace.goes / monster.pace.goes;
            walk.steps = 0;
        }
        monster.pace = pace;
        let (walk_speed, run_speed) = monster.speeds();
        let speeds = EntitySpeedUpdate {
            unique_id: uid,
            walk_speed,
            run_speed,
        };
        world.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
    } else if world.companion(uid).is_some() {
        world.update_companion_speed(uid);
    } else {
        update_speeds(world, world.rider(uid));
    }
    let acts = EntityHwanSpeedUpdate {
        unique_id: uid,
        hwan_speed: 100.0 * pace.lasts,
    };
    world.broadcast(&observers, Packet::EntityHwanSpeedUpdate(acts));
}

/// What weakens `uid` came or went: a character is told its values.
fn tell_values(world: &mut World, uid: u32) {
    if world.player(uid).is_some() {
        values::tell(world, uid);
    }
}

fn running(world: &World, uid: u32) -> impl Iterator<Item = &Running> {
    let suffers = world.state::<Ailments>().of.get(&uid);
    suffers.into_iter().flat_map(|s| &s.running)
}

/// Whether `uid` is frozen or stunned: it does nothing then. While it thaws it only stands
/// [F OpenVSRO, e404152d5].
pub(super) fn helpless(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Freezes | Effect::Stuns))
}

/// Whether `uid` is a zombie: a potion takes the HP off it that it would give, and it regains
/// neither HP nor MP by itself [F OpenVSRO, e404152d5].
pub(super) fn zombie(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Spoils))
}

fn stunned(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Stuns))
}

/// The motion of `uid`, which is no monster, while it stands still: stunned, frozen or thawing.
fn motion(world: &World, uid: u32) -> Option<u8> {
    let thaws = world.state::<Ailments>().still.contains_key(&uid);
    let stunned = stunned(world, uid).then_some(MOTION_STUNNED);
    stunned.or(thaws.then_some(MOTION_FROZEN))
}

/// Whether `uid`, which is no monster, stands still.
pub(super) fn still(world: &World, uid: u32) -> bool {
    motion(world, uid).is_some()
}

/// How many steps `uid` needs for what takes `ms`.
pub(super) fn steps_of(world: &World, uid: u32, ms: u32) -> u64 {
    steps((ms as f32 * pace(world, uid).lasts) as u32)
}

/// What the states of `uid` take off its values [F OpenVSRO, e404152d5].
fn weakened(world: &World, uid: u32) -> Boosts {
    let slowest = pace(world, uid);
    let loses = |r: &Running| match r.kind.effect {
        Effect::Slows(pace) if pace == slowest => {
            Boosts::losing(Value::Speed, ((1.0 - pace.goes) * 100.0) as u32)
        }
        Effect::Shocks => Boosts::losing(Value::Parry, r.values[0]),
        Effect::Bleeds => {
            let defenses = [Value::PhyDefense, Value::MagDefense];
            let less = -(r.values[1] as f32);
            let less = defenses.map(|v| Boosts::percent(v, less));
            less.into_iter().sum()
        }
        Effect::Lowers(defense) => {
            let mut boosts = Boosts::default();
            boosts.more(defense, -(r.values[0] as f32));
            boosts
        }
        Effect::Dulls => Boosts::percent(Value::Dealt, -(r.values[0] as f32)),
        Effect::Bares => Boosts::percent(Value::Suffered, r.values[0] as f32),
        Effect::Takes(_) | Effect::Freezes | Effect::Slows(_) | Effect::Stuns | Effect::Spoils => {
            Boosts::default()
        }
    };
    running(world, uid).map(loses).sum()
}

/// The mask of the states of `uid` and the level of each that has one, for who is told
/// them now, and whether the mask is another than the last time.
pub(super) fn news(world: &mut World, uid: u32) -> (u32, Vec<u8>, bool) {
    let Some(sufferer) = world.state_mut::<Ailments>().of.get_mut(&uid) else {
        return (0, Vec::new(), false);
    };
    let running = sufferer.running.iter();
    let mask = running
        .clone()
        .fold(0, |mask, r| mask | r.kind.ailment.bit());
    let leveled = running.filter(|r| matches!(r.kind.runs, Runs::Level));
    let levels = leveled.map(|r| r.strength as u8).collect();
    let before = std::mem::replace(&mut sufferer.told, mask);
    (mask, levels, before != mask)
}

/// The character `uid` is told its states, how long they last and how strong they are
/// (0x30D2) [F OpenVSRO, e404152d5].
fn tell_board(world: &mut World, uid: u32) {
    let Some(session) = world.session_of(uid) else {
        return;
    };
    let now = world.steps();
    let tenths = |steps: u64| steps * 10 / STEPS_PER_SECOND;
    let slots = running(world, uid).map(|r| StateSlot {
        index: r.kind.ailment.bit().trailing_zeros() as u8,
        lasts: r.lasts_ms / 100,
        elapsed: tenths(steps(r.lasts_ms) - (r.ends - now)) as u16,
        strength: r.strength as u16,
    });
    let board = StateBoard {
        slots: slots.collect(),
    };
    world.send(session, Packet::StateBoard(board));
}

/// The states of all end or take HP. Those of a character end when it dies, and its client
/// has an empty board from the death then; of anybody else that is dead or gone no more is
/// told.
fn step(world: &mut World) {
    let now = world.steps();
    let ailments = world.state_mut::<Ailments>();
    ailments.still.retain(|_, until| *until > now);
    for uid in ailments.of.keys().copied().collect::<Vec<_>>() {
        let lives = lives(world, uid);
        if !lives && world.player(uid).is_none() {
            world.state_mut::<Ailments>().of.remove(&uid);
            forget(world, uid);
            continue;
        }
        let of = &mut world.state_mut::<Ailments>().of;
        let running = &mut of.get_mut(&uid).expect("it suffers").running;
        let ends = |r: &mut Running| r.ends <= now || !lives;
        let ended: Vec<_> = running.extract_if(.., ends).collect();
        let over = running.is_empty();
        let mut taking = Vec::new();
        for r in running.iter_mut().filter(|r| r.takes_at <= now) {
            r.takes_at = now + TICK;
            taking.push(*r);
        }
        for r in &ended {
            match r.kind.effect {
                Effect::Slows(_) => set_pace(world, uid),
                Effect::Shocks | Effect::Bleeds | Effect::Lowers(_) => tell_values(world, uid),
                Effect::Takes(_)
                | Effect::Freezes
                | Effect::Stuns
                | Effect::Dulls
                | Effect::Bares
                | Effect::Spoils => {}
            }
        }
        if !ended.is_empty() {
            tell_hp(world, uid, 0);
            if lives {
                tell_board(world, uid);
            }
        }
        if over {
            world.state_mut::<Ailments>().of.remove(&uid);
        }
        for state in taking {
            take(world, uid, &state);
        }
    }
}

/// `uid`, if it still lives, loses what `state` takes, which counts for the character that
/// brought it as a hit does, and is told to it and to a character that loses it (0x3058).
/// While that one is dead or gone, only the kill counts for it [F OpenVSRO, e404152d5].
fn take(world: &mut World, uid: u32, state: &Running) {
    let takes: fn(u32, f32, u32) -> u32 = match state.kind.effect {
        Effect::Takes(takes) => takes,
        Effect::Bleeds => |damage, _, _| damage,
        _ => return,
    };
    // A mount that died of another one is gone.
    if !lives(world, uid) {
        return;
    }
    let on_character = world.player(uid).is_some();
    let absorption = match target::creature(world, uid) {
        Some(creature) => creature.mag_absorption,
        None => values::now(world, uid).mag_absorption,
    };
    let hp = target::own_hp(world, uid);
    let damage = takes(state.values[0], absorption, *hp);
    if damage == 0 {
        return;
    }
    *hp = hp.saturating_sub(damage);
    let lives = *hp > 0;
    let counts = !lives || world.player(state.by).is_some_and(|p| !p.dead);
    let number = AilmentDamage {
        unique_id: uid,
        damage,
    };
    let told = [counts.then_some(state.by), on_character.then_some(uid)];
    let told = told.into_iter().flatten();
    let told: Vec<_> = told.filter_map(|uid| world.session_of(uid)).collect();
    world.broadcast(&told, Packet::AilmentDamage(number));
    if world.monster(uid).is_none() {
        blow::bled(world, uid, state.by, BARS_SOURCE_AILMENT);
    } else if counts {
        lost(
            world,
            state.by,
            uid,
            &blow::Toll::plain(damage),
            BARS_SOURCE_AILMENT,
        );
    } else {
        tell_hp(world, uid, BARS_SOURCE_AILMENT);
    }
}

#[cfg(test)]
mod tests {
    use super::{burn, fades};

    /// The fires of SKILL_CH_FIRE_GIGONGTA_A_01 and _A_07, whose levels are 1 and
    /// 13, on monster 1956 with MAR 20, and the second one on 1943 with MAR 10
    /// [V capture, peer vSRO].
    #[test]
    fn a_fire_takes_what_the_capture_shows() {
        let taken = [burn(1, 20.0), burn(13, 20.0), burn(13, 10.0)];
        assert_eq!(taken, [6, 24, 26]);
    }

    #[test]
    fn a_state_fades_on_who_is_above_it() {
        let faded = [0, 1, 12, 19, 40].map(|above| fades(5000, 20, above));
        assert_eq!(
            faded,
            [(5000, 20), (4875, 19), (3500, 8), (2625, 2), (2500, 2)]
        );
    }
}
