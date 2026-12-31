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

use bytes::Bytes;
use packets::agent::entity_spawn::SpawnedEntity;
use packets::agent::ingame::{
    Ailment, AilmentDamage, EntityHwanSpeedUpdate, EntitySpeedUpdate, SelectEntityRequest,
    SelectEntityResponse, SkillEvent, StateBoard, StateSlot, BARS_SOURCE_AILMENT,
    BARS_SOURCE_DAMAGE,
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
use crate::store::Character;
use crate::tick::{steps, Stage, STEPS_PER_SECOND};
use crate::values;
use crate::walk::in_world;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Ailments>();
    r.timer(Stage::Combat, step);
    r.boosts(weakened);
    r.roots(rooted);
    r.bars_request::<SelectEntityRequest>(|world, uid, request| {
        let refused = SelectEntityResponse {
            result: 2,
            unique_id: 0,
            tail: Bytes::from_static(&[FEARED]),
        };
        let fears = fears(world, uid, request.unique_id);
        fears.then(|| vec![Packet::SelectEntityResponse(refused)])
    });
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

/// Why a character cannot pick whom it fears (0xB045) [F OpenVSRO, e404152d5].
const FEARED: u8 = 3;

/// The motions of who is frozen or thaws, of who is stunned and of who sleeps, by their numbers
/// in 0x3015 and in the dimension `restraint` of `server/data/msgfilter.tsv`.
const MOTION_FROZEN: u8 = 10;
const MOTION_STUNNED: u8 = 9;
const MOTION_ASLEEP: u8 = 19;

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
    /// How long it lasts in ms, its chance in percent, and its level ([`fades`]). One of level
    /// 0 never comes, but for the slowness and the stun, which take a tenth of the level of who
    /// brings them [F OpenVSRO, e404152d5]. Then three for what the state does.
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
    /// It has less of this value, by its own in percent.
    Loses(Value),
    /// It hits worse, by its value in percent.
    Blinds,
    /// It takes its value every [`TICK`], the last HP too, and who has it has less of both
    /// its defenses, by its second value in percent.
    Bleeds,
    /// It stands still, until a hit wakes it ([`rouse`]).
    Stuns,
    /// It stands still, until the first hit ([`rouse`]).
    Sleeps,
    /// It goes nowhere, until the first magical hit ([`rouse`]), but strikes and casts.
    Roots,
    /// It neither picks nor attacks who brought it ([`fears`]).
    Scares,
    /// Any state comes onto it more often, by its value in percent, and as if it had one more
    /// level ([`bring`]).
    Sickens,
    /// A monster goes for other monsters ([`confused`]).
    Confuses,
    /// The first value is the most HP or MP it can have, of which it has less, by its value in
    /// percent, and the second one what it regains of them, less by its second one. Every
    /// [`TICK`] it loses a part of the most it can have now, by its third one ([`drain`]).
    Drains([Value; 2]),
    /// It takes its value, the last HP too, when it runs out, but not if it is cured. Until then
    /// nothing wakes who has it ([`rouse`]). How long that is chance says: one of the bytes of
    /// its first argument that are not 0, in s, whoever has it.
    Explodes,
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
static KINDS: [Kind; 23] = [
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
        effect: Effect::Loses(Value::Parry),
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
        key: "se",
        ailment: Ailment::Sleep,
        resist: |monster| monster.sleep,
        runs: Runs::Level,
        effect: Effect::Sleeps,
    },
    Kind {
        key: "rt",
        ailment: Ailment::Bind,
        resist: |monster| monster.root,
        runs: Runs::Level,
        effect: Effect::Roots,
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
        key: "fe",
        ailment: Ailment::Fear,
        resist: |monster| monster.fear,
        runs: Runs::Level,
        effect: Effect::Scares,
    },
    Kind {
        key: "my",
        ailment: Ailment::ShortSight,
        resist: |monster| monster.myopia,
        runs: Runs::Level,
        effect: Effect::Loses(Value::Range),
    },
    Kind {
        key: "bl",
        ailment: Ailment::Bleed,
        resist: |monster| monster.bleeding,
        runs: Runs::Level,
        effect: Effect::Bleeds,
    },
    Kind {
        key: "dn",
        ailment: Ailment::Darkness,
        resist: |monster| monster.darkness,
        runs: Runs::Level,
        effect: Effect::Blinds,
    },
    Kind {
        key: "st",
        ailment: Ailment::Stun,
        resist: |monster| monster.stun,
        runs: Runs::Level,
        effect: Effect::Stuns,
    },
    Kind {
        key: "ds",
        ailment: Ailment::Disease,
        resist: |monster| monster.disease,
        runs: Runs::Level,
        effect: Effect::Sickens,
    },
    Kind {
        key: "ca",
        ailment: Ailment::Confusion,
        resist: |monster| monster.confusion,
        runs: Runs::Level,
        effect: Effect::Confuses,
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
    Kind {
        key: "cshp",
        ailment: Ailment::Panic,
        resist: |monster| monster.panic,
        runs: Runs::Level,
        effect: Effect::Drains([Value::MaxHp, Value::HpRegained]),
    },
    Kind {
        key: "csmp",
        ailment: Ailment::Combustion,
        resist: |monster| monster.combustion,
        runs: Runs::Level,
        effect: Effect::Drains([Value::MaxMp, Value::MpRegained]),
    },
    Kind {
        key: "tb",
        ailment: Ailment::TimeBomb,
        resist: |monster| monster.bomb,
        runs: Runs::Level,
        effect: Effect::Explodes,
    },
];

/// How often a state takes HP: every 2.07 to 2.13 s [V capture, peer vSRO], as
/// the original lets more than 2 s pass [F OpenVSRO, e404152d5].
const TICK: u64 = 21 * STEPS_PER_SECOND / 10;

/// How long who was frozen still stands when it is frozen no more: 1.5 s
/// [F OpenVSRO, e404152d5].
const THAW: u64 = 3 * STEPS_PER_SECOND / 2;

/// The refusal of a skill whose target is not to be confused ([`refused`]).
const TOO_STRONG: u16 = 0x3033;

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
    /// What comes back upon who hit somebody, as the arguments of [`bring`] ([`answer`]).
    answers: Vec<(u32, u32, u32, u32)>,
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
    values: [u32; 3],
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

/// The hits of `by` on `uid` did what `toll` says. What is on that one may stun `by` for it
/// ([`target::stuns`]), but only in the next [`step`], for `by` is still at what it does
/// [F OpenVSRO, e404152d5].
pub(super) fn answer(world: &mut World, uid: u32, by: u32, toll: &blow::Toll) {
    let stuns = target::stuns(world, by, uid).filter(|_| toll.dealt > 0);
    if let Some(skill) = stuns {
        let answers = &mut world.state_mut::<Ailments>().answers;
        answers.push((uid, by, skill, toll.counted.struck));
    }
}

/// `struck` hits of `by` landed on `uid`, or on the mount under it, with the states of
/// `skill`. The mask of those that came up for it, also where it has a worse one already
/// [F OpenVSRO, e404152d5].
pub(super) fn bring(world: &mut World, by: u32, uid: u32, skill: u32, struck: u32) -> u32 {
    let uid = world.mover(uid);
    let names = |row: &SkillDataRow| KINDS.iter().any(|kind| row.param(kind.key).is_some());
    if !lives(world, uid) || !world.refdata().skill(skill).is_some_and(names) {
        return 0;
    }
    let resists = target::creature(world, uid).map_or_else(RefObjChar::default, |c| c.resists);
    let bomb = world.refdata().skill(skill).and_then(|row| row.param("tb"));
    let times = bomb.map_or(0, |bomb| bomb[0] as u32).to_le_bytes();
    let times: Vec<_> = times.into_iter().filter(|time| *time > 0).collect();
    let fuse = world.chance().choice(times);
    let now = world.steps();
    let boosts = world.boosts(uid);
    let level = |uid| u32::from(target::level(world, uid));
    let row = world.refdata().skill(skill);
    // What the passive skills of who brings it add to a poison.
    let learned = world.player(by).map(|player| &player.character.skills);
    let adds = |name| {
        let named = row.is_some_and(|row| row.carries(name));
        let learned = learned.filter(|_| named);
        learned.map_or(0, |skills| {
            world.refdata().passive(skills, Some(name)) as u32
        })
    };
    let sick = running(world, uid).find(|r| matches!(r.kind.effect, Effect::Sickens));
    let more = sick.map_or(0, |r| r.values[0]);
    let arguments = |kind: &'static Kind| {
        let arguments = row?.param(kind.key)?;
        let at = |n: usize| arguments.get(n).map_or(0, |argument| *argument as u32);
        let left = 100 - (kind.resist)(&resists).min(100);
        let (strength, lasts_ms, chance, values) = match kind.runs {
            Runs::Strength { ms, .. } => {
                let own = match kind.ailment {
                    Ailment::Poison if left > 0 => [adds("RPTU"), adds("RPDU")],
                    _ => [0; 2],
                };
                let strength = boosts.weakened(at(0) * left / 100 + own[0], kind.ailment);
                (
                    strength,
                    strength * ms,
                    at(1) + more,
                    [at(2) + own[1], 0, 0],
                )
            }
            Runs::Level => {
                let own = match kind.key {
                    "sl" | "st" if at(2) == 0 => level(by) / 10,
                    _ => at(2),
                };
                let above = level(uid).saturating_sub(10 * (own + u32::from(more > 0)));
                let (lasts_ms, chance) = match kind.effect {
                    Effect::Explodes => (1000 * u32::from(fuse?), fades(0, at(1), above).1),
                    _ => fades(at(0), at(1), above),
                };
                let chance = boosts.rarer(chance + more, kind.ailment, at(2)) * left / 100;
                (own, lasts_ms, chance, [at(3), at(4), at(5)])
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
    let (mut drawn, mut brought) = (0, false);
    for (mut state, chance) in states {
        let kind = state.kind;
        if !draws(world, (by, kind.key), chance, struck) || state.strength == 0 {
            continue;
        }
        drawn |= kind.ailment.bit();
        let ailments = world.state_mut::<Ailments>();
        let running = &mut ailments.of.entry(uid).or_default().running;
        let same = |r: &Running| r.kind.key == kind.key;
        let holds = |r: &Running| same(r) && r.strength >= state.strength && r.ends > now;
        if running.iter().any(holds) {
            continue;
        }
        running.retain(|r| !same(r));
        match kind.effect {
            Effect::Lowers(defense) => {
                state.values[0] = state.values[0].min(spare(world, uid, defense));
            }
            Effect::Explodes => {
                let adds = |c: &Character| world.refdata().passive(&c.skills, Some("TRAA"));
                state.values[0] += world.player(by).map_or(0.0, |p| adds(&p.character)) as u32;
                state.takes_at = state.ends;
            }
            _ => {}
        }
        let ailments = world.state_mut::<Ailments>();
        let running = &mut ailments.of.entry(uid).or_default().running;
        running.push(state);
        // The order of all that tells of them.
        running.sort_by_key(|r| r.kind.ailment.bit());
        brought = true;
        match kind.effect {
            Effect::Freezes => {
                let until = state.ends + THAW;
                hold(world, uid, until);
                if world.monster(uid).is_none() {
                    world.state_mut::<Ailments>().still.insert(uid, until);
                }
            }
            Effect::Stuns | Effect::Sleeps => hold(world, uid, state.ends),
            Effect::Roots => stop(world, uid),
            _ => changed(world, uid, &kind.effect),
        }
    }
    if brought {
        tell_board(world, uid);
    }
    drawn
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

/// Hits came upon `uid`, or on the mount under it. Even if all are blocked they wake who sleeps,
/// and one time in four who is stunned, but neither while it has a bomb. What is `magical` in
/// them ends a root [F OpenVSRO, e404152d5].
pub(super) fn rouse(world: &mut World, uid: u32, magical: bool) {
    let uid = world.mover(uid);
    let bomb = running(world, uid).any(|r| matches!(r.kind.effect, Effect::Explodes));
    let wakes = !bomb && stunned(world, uid) && draws(world, (uid, "wakes"), WAKES, 1);
    let now = world.steps();
    let Some(sufferer) = world.state_mut::<Ailments>().of.get_mut(&uid) else {
        return;
    };
    let mut woken = false;
    let mut until = now;
    // [`step`] tells of those that end.
    for r in &mut sufferer.running {
        match r.kind.effect {
            Effect::Stuns if wakes => (r.ends, woken) = (now, true),
            Effect::Sleeps if !bomb => (r.ends, woken) = (now, true),
            Effect::Roots if magical => r.ends = now,
            Effect::Stuns | Effect::Sleeps => until = until.max(r.ends),
            Effect::Freezes => until = until.max(r.ends + THAW),
            _ => {}
        }
    }
    if let Some(monster) = world.monster_mut(uid).filter(|_| woken) {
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
    } else if world.player(uid).is_some() {
        break_off(world, uid);
        buff::let_go(world, uid);
    }
    stop(world, uid);
}

/// `uid` stands where it is, and a mount with who rides it.
fn stop(world: &mut World, uid: u32) {
    if world.monster(uid).is_some() {
        world.halt_monster(uid);
    } else if world.companion(uid).is_some() {
        world.halt_companion(uid);
    } else {
        halt(world, world.rider(uid));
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

/// `effect` came onto `uid` or went: it goes at another pace, or a character is told its values
/// if they are others now.
fn changed(world: &mut World, uid: u32, effect: &Effect) {
    match effect {
        Effect::Slows(_) => set_pace(world, uid),
        Effect::Loses(_)
        | Effect::Blinds
        | Effect::Bleeds
        | Effect::Lowers(_)
        | Effect::Drains(_)
            if world.player(uid).is_some() =>
        {
            values::tell(world, uid)
        }
        _ => {}
    }
}

fn running(world: &World, uid: u32) -> impl Iterator<Item = &Running> {
    let suffers = world.state::<Ailments>().of.get(&uid);
    suffers.into_iter().flat_map(|s| &s.running)
}

/// Whether `uid` is frozen or stunned or sleeps: it does nothing then. While it thaws it only
/// stands [F OpenVSRO, e404152d5].
pub(super) fn helpless(world: &World, uid: u32) -> bool {
    let holds = |effect| matches!(effect, &Effect::Freezes | &Effect::Stuns | &Effect::Sleeps);
    running(world, uid).any(|r| holds(&r.kind.effect))
}

/// Whether a root holds `uid`.
fn rooted(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Roots))
}

/// Whether `uid` is afraid of `other`: it neither picks nor attacks it [F OpenVSRO, e404152d5].
pub(super) fn fears(world: &World, uid: u32, other: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Scares) && r.by == other)
}

/// Since which step `uid` is confused, and by whom, if it is: a monster lets go of a character
/// then and goes for the next monster, and what it deals that counts for who confused it
/// [F OpenVSRO, e404152d5].
pub(crate) fn confused(world: &World, uid: u32) -> Option<(u64, u32)> {
    let mut all = running(world, uid);
    let state = all.find(|r| matches!(r.kind.effect, Effect::Confuses))?;
    Some((state.ends - steps(state.lasts_ms), state.by))
}

/// Why `skill` may not be for `target`, if it may not: a champion, a giant or a unique is not
/// to be confused [F OpenVSRO, e404152d5].
pub(super) fn refused(world: &World, skill: u32, target: u32) -> Option<u16> {
    let confuses = world.refdata().skill(skill)?.param("ca").is_some();
    let is_strong = world.monster(target)?.data.rarity & 0xf != 0;
    (confuses && is_strong).then_some(TOO_STRONG)
}

/// Whether `uid` is a zombie: a potion takes the HP off it that it would give, and it regains
/// neither HP nor MP by itself [F OpenVSRO, e404152d5].
pub(super) fn zombie(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Spoils))
}

fn stunned(world: &World, uid: u32) -> bool {
    running(world, uid).any(|r| matches!(r.kind.effect, Effect::Stuns))
}

/// The motion of `uid`, which is no monster, while it stands still: stunned, frozen or thawing,
/// or asleep.
fn motion(world: &World, uid: u32) -> Option<u8> {
    let thaws = world.state::<Ailments>().still.contains_key(&uid);
    let stunned = stunned(world, uid).then_some(MOTION_STUNNED);
    let mut states = running(world, uid);
    let sleeps = states.any(|r| matches!(r.kind.effect, Effect::Sleeps));
    let frozen = thaws.then_some(MOTION_FROZEN);
    stunned.or(frozen).or(sleeps.then_some(MOTION_ASLEEP))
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
        Effect::Loses(value) => Boosts::losing(value, r.values[0]),
        Effect::Blinds => Boosts::percent(Value::Hit, -(r.values[0] as f32)),
        Effect::Drains([most, regained]) => {
            let less = Boosts::losing(most, r.values[0].min(99));
            let regains = Boosts::losing(regained, r.values[1]);
            [less, regains].into_iter().sum()
        }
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
        _ => Boosts::default(),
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
    for (by, uid, skill, struck) in std::mem::take(&mut ailments.answers) {
        if bring(world, by, uid, skill, struck) != 0 {
            tell_hp(world, uid, 0);
        }
    }
    let ailments = world.state::<Ailments>();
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
            changed(world, uid, &r.kind.effect);
            if matches!(r.kind.effect, Effect::Explodes) && r.takes_at <= now {
                taking.push(*r);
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
/// brought it as a hit does, and is told to it and to a character that loses it (0x3058), but
/// what a bomb takes to all who see that one (0xB0BC). A bomb wakes it as a hit does. While who
/// brought it is dead or gone, only the kill counts for it [F OpenVSRO, e404152d5].
fn take(world: &mut World, uid: u32, state: &Running) {
    let takes: fn(u32, f32, u32) -> u32 = match state.kind.effect {
        Effect::Takes(takes) => takes,
        Effect::Bleeds | Effect::Explodes => |damage, _, _| damage,
        Effect::Drains([most, _]) => return drain(world, uid, most, state.values[2]),
        _ => return,
    };
    // A mount that died of another one is gone.
    if !lives(world, uid) {
        return;
    }
    let bomb = matches!(state.kind.effect, Effect::Explodes);
    if bomb {
        rouse(world, uid, true);
    }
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
    let source = if bomb {
        let burst = SkillEvent::Explosion {
            killing_blow: !lives,
            target: uid,
            damage: damage as u16,
        };
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::SkillEvent(burst));
        BARS_SOURCE_DAMAGE
    } else {
        let number = AilmentDamage {
            unique_id: uid,
            damage,
        };
        let on_character = world.player(uid).is_some();
        let told = [counts.then_some(state.by), on_character.then_some(uid)];
        let told = told.into_iter().flatten();
        let told: Vec<_> = told.filter_map(|uid| world.session_of(uid)).collect();
        world.broadcast(&told, Packet::AilmentDamage(number));
        BARS_SOURCE_AILMENT
    };
    if world.monster(uid).is_none() {
        blow::bled(world, uid, state.by, source);
    } else if counts {
        let toll = blow::Toll::plain(damage);
        lost(world, state.by, uid, &toll, source);
    } else {
        tell_hp(world, uid, source);
    }
}

/// `uid`, if it still lives, loses `percent` of the most HP or MP, by `most`, that it can have
/// now, and what it has above that, but never its last HP. No hit does so, so it counts for
/// nobody and wakes nobody [F OpenVSRO, e404152d5].
fn drain(world: &mut World, uid: u32, most: Value, percent: u32) {
    if !lives(world, uid) {
        return;
    }
    let left = |has: u32, most: u32| {
        let taken = (u64::from(most) * u64::from(percent) / 100) as u32;
        has.saturating_sub(taken).min(most)
    };
    if let Some(player) = world.player(uid) {
        let c = &player.character;
        let (max_hp, max_mp) = values::maxima(c, &world.boosts(uid));
        let taken = match most {
            Value::MaxHp => (c.hp - left(c.hp, max_hp), 0),
            _ => (0, c.mp - left(c.mp, max_mp)),
        };
        values::consume(world, uid, taken, BARS_SOURCE_AILMENT);
    } else if most == Value::MaxHp {
        let most = target::most_own_hp(world, uid);
        let hp = target::own_hp(world, uid);
        let had = std::mem::replace(hp, left(*hp, most).max(1));
        if had != *hp {
            tell_hp(world, uid, BARS_SOURCE_AILMENT);
        }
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
