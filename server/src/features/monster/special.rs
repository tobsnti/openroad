//! What a monster casts besides the attacks it draws [F OpenVSRO, e404152d5]: the skills
//! whose time comes ([`OwnCast`]), and those that call helpers (`'ssou'`), which some uniques
//! cast when they lost enough of their HP ([`Calls`]).
//!
//! The helpers stay with who called them: where it stands is their home, and whom it fights
//! they fight. No nest has them, so nothing would take them away when it is gone: they leave
//! as soon as they fight nobody. What the original does with them then is not known.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use fastrand::Rng;
use packets::agent::ingame::{ActionKind, ObjectActionUpdate, SkillEnd};
use packets::Packet;

use super::{fight, life};
use crate::features::combat::api as combat;
use crate::nest::{Calls, OwnCast, Tactics, When};
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::sight;
use crate::tick::{fires, steps, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Special>();
    r.on_hurt(hurt);
    r.on_kill(|world, _, uid| forget(world, uid));
    r.timer(Stage::Combat, step);
}

#[derive(Default)]
struct Special {
    /// What each monster remembers, by its unique id.
    of: BTreeMap<u32, Memory>,
    /// The calls, by the step at which the helpers come.
    calls: BTreeMap<u64, Vec<Call>>,
    /// Who called each helper, by the helper's unique id.
    callers: BTreeMap<u32, u32>,
}

#[derive(Default)]
struct Memory {
    /// The HP it lost since it last called helpers.
    lost: u32,
    /// The step at which it cast each of its own skills, or first looked whether it is time.
    cast_at: BTreeMap<u32, u64>,
}

impl Memory {
    /// Whether it is time for `own` at step `now`, for a monster with `hp` of `max_hp`.
    fn is_time(&mut self, own: &OwnCast, hp: u32, max_hp: u32, now: u64) -> bool {
        match own.when {
            When::Below(percent) => {
                let is_below = u64::from(hp) * 100 <= u64::from(percent) * u64::from(max_hp);
                is_below && self.cast_at.insert(own.skill, now).is_none()
            }
            When::Every(ms) => {
                let last = self.cast_at.entry(own.skill).or_insert(now);
                let is_time = now >= *last + steps(ms);
                if is_time {
                    *last = now;
                }
                is_time
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Call {
    by: u32,
    skill: u32,
    instance: u32,
}

/// What the original tells of a cast that is over at once has this word; a buff has another.
const CALL_WORD: u16 = 0x3002;

/// The most helpers of one kind that a call brings [F OpenVSRO, e404152d5].
const MOST: u32 = 50;

/// How far from the caller helpers come up at most, past both bodies [F OpenVSRO, e404152d5].
const AROUND: f32 = 30.0;

/// How far from the caller a calm helper strays.
const STRAYS: f32 = 50.0;

/// How much further than the caller reaches its helpers go from it [F OpenVSRO, e404152d5].
const FURTHER: f32 = 200.0;

/// Monster `uid` lost `damage`: one that calls helpers for what it lost adds it up.
fn hurt(world: &mut World, _by: u32, uid: u32, damage: u32) {
    let monster = world.monster(uid);
    if monster.is_some_and(|monster| monster.tactics.calls != Calls::ByLot) {
        let memory = world.state_mut::<Special>().of.entry(uid).or_default();
        memory.lost = memory.lost.saturating_add(damage);
    }
}

/// Monster `uid` is gone.
pub(super) fn forget(world: &mut World, uid: u32) {
    let special = world.state_mut::<Special>();
    special.of.remove(&uid);
    special.callers.remove(&uid);
}

/// What monster `uid` does next in its fight, `gap` from its target's body: it calls helpers
/// if it lost a tenth of its HP, else it casts what it is time for, else what it draws.
pub(super) fn choose(world: &mut World, uid: u32, gap: f32) -> Option<AttackSkill> {
    let monster = world.monster(uid)?;
    let (tactics, hp, max_hp) = (monster.tactics, monster.hp, monster.data.max_hp.max(1));
    let refdata = world.refdata();
    let all = refdata.monster_attacks(monster.ref_id, monster.data.rarity & 0xf);
    let own = refdata.own_casts(tactics.id).to_vec();
    let is_own = |skill: &AttackSkill| own.iter().any(|own| own.skill == skill.cast.skill);
    let (timed, drawn): (Vec<_>, Vec<_>) = all.into_iter().partition(is_own);
    let by_lot = tactics.calls == Calls::ByLot;
    let (calls, drawn): (Vec<_>, Vec<_>) = drawn.into_iter().partition(|s| s.calls && !by_lot);
    let lost = world
        .state::<Special>()
        .of
        .get(&uid)
        .map_or(0, |of| of.lost);
    if u64::from(lost) * 10 >= u64::from(max_hp) {
        let percent = (u64::from(hp) * 100 / u64::from(max_hp)) as u32;
        let call = called_at(&calls, tactics.calls, percent, world.chance());
        if call.is_some() {
            return call;
        }
    }
    let now = world.steps();
    if !timed.is_empty() {
        let memory = world.state_mut::<Special>().of.entry(uid).or_default();
        let due = own.iter().find_map(|own| {
            let skill = timed.iter().find(|skill| skill.cast.skill == own.skill)?;
            memory.is_time(own, hp, max_hp, now).then_some(*skill)
        });
        if due.is_some() {
            return due;
        }
    }
    combat::draw(world, drawn, gap)
}

/// The one of `calls`, which are in the order of its row, that a monster casts with `percent`
/// of its HP. They stand for the fifths of it, the last two for one.
fn called_at(
    calls: &[AttackSkill],
    how: Calls,
    percent: u32,
    chance: &mut Rng,
) -> Option<AttackSkill> {
    let fifth = |percent: u32| (percent / 20).clamp(1, 4);
    let here = fifth(percent);
    match how {
        Calls::ByLot => None,
        Calls::ByStage => calls
            .iter()
            .find(|call| fifth(call.weight) == here)
            .copied(),
        Calls::ByStageOfTwo => {
            let at = match here {
                4 => 3,
                _ => 4 * chance.usize(..2) + 3 - here as usize,
            };
            calls.get(at).copied()
        }
    }
}

/// Monster `uid` calls helpers with `skill`. Who sees it is told (0xB070, with no target);
/// they come when it has cast it.
pub(super) fn call(world: &mut World, uid: u32, skill: &AttackSkill) {
    let call = Call {
        by: uid,
        skill: skill.cast.skill,
        instance: world.next_action(),
    };
    let update = ObjectActionUpdate::Success {
        unknown: CALL_WORD,
        skill_id: call.skill,
        source: uid,
        instance: call.instance,
        target: 0,
        kind: ActionKind::None,
    };
    let seeing = world.observers(uid);
    world.broadcast(&seeing, Packet::ObjectActionUpdate(update));
    let at = world.steps() + steps(skill.cast.casting_ms).max(1);
    let special = world.state_mut::<Special>();
    special.of.entry(uid).or_default().lost = 0;
    special.calls.entry(at).or_default().push(call);
}

fn step(world: &mut World) {
    let now = world.steps();
    let due = world.state_mut::<Special>().calls.remove(&now);
    for call in due.unwrap_or_default() {
        bring(world, call);
    }
    if fires(now, STEPS_PER_SECOND) {
        tend(world);
    }
}

/// The helpers of `call` come up around the caller (0xB071), unless it died or froze since.
fn bring(world: &mut World, call: Call) {
    let now = world.steps();
    let caller = world.monster(call.by);
    let Some(caller) = caller.filter(|caller| caller.hp > 0 && caller.still_until <= now) else {
        return;
    };
    let (at, body) = (caller.position, caller.data.radius);
    let refdata = world.refdata();
    let strikes = refdata.monster_attacks(caller.ref_id, caller.data.rarity & 0xf);
    let reach = strikes.iter().map(|skill| skill.reach).fold(0.0, f32::max);
    let tactics = Tactics {
        home_radius: STRAYS,
        chase: reach + FURTHER,
        aggressive: true,
        ..Tactics::default()
    };
    let row = refdata.skill(call.skill).expect("it was cast");
    let kinds: Vec<_> = row.helpers().collect();
    let end = SkillEnd::Success {
        instance: call.instance,
        target: 0,
        kind: ActionKind::None,
    };
    let seeing = world.observers(call.by);
    world.broadcast(&seeing, Packet::SkillEnd(end));
    for (model, class, least, most) in kinds {
        let Some(mut data) = world.refdata().monster(model) else {
            continue;
        };
        let spread = body + data.radius + AROUND;
        if class != 0 {
            data = data.of_rarity(class);
        }
        let count = world.chance().u32(least.min(most)..=most);
        for _ in 0..count.min(MOST) {
            let away = life::away(spread, world.chance());
            let angle = world.chance().f32() * TAU;
            let (Ok(up) | Err(up)) = world.refdata().ground.beside(at, angle, away);
            let uid = world.place_monster(model, up).expect("it has a row");
            let helper = world.monster_mut(uid).expect("it was just placed");
            (helper.data, helper.hp, helper.tactics) = (data, data.max_hp, tactics);
            helper.home = at;
            sight::monster_returned(world, uid);
            world.appeared(uid);
            let callers = &mut world.state_mut::<Special>().callers;
            callers.insert(uid, call.by);
        }
    }
}

/// Once a second: the helpers follow who called them, into its fight too. Those of one that is
/// gone leave, but for those that still fight.
fn tend(world: &mut World) {
    let now = world.steps();
    let callers = &world.state::<Special>().callers;
    let callers: Vec<(u32, u32)> = callers.iter().map(|(uid, by)| (*uid, *by)).collect();
    for (uid, by) in callers {
        let is_calm = !fight::fights(world, uid);
        let caller = world.monster(by).filter(|caller| caller.hp > 0);
        let Some(at) = caller.map(|caller| caller.position) else {
            if is_calm {
                life::take_away(world, uid);
            }
            continue;
        };
        let helper = world
            .monster_mut(uid)
            .expect("it is forgotten when it is gone");
        helper.home = at;
        let is_ready = is_calm && helper.new_until <= now && helper.still_until <= now;
        if let Some(foe) = fight::foe(world, by).filter(|_| is_ready) {
            fight::open(world, uid, foe);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::features::testing::fight::{against, lair, monster_row, MANGNYANG, MONSTERS};
    use crate::features::testing::{character, row, steps};

    fn of_weight(weight: u32) -> AttackSkill {
        AttackSkill {
            weight,
            ..AttackSkill::default()
        }
    }

    /// Tiger Girl has a call for each fifth of her HP, but one for the last two. Isyutaru has
    /// two rows of them, one of which he draws, but only one call for the first fifth.
    #[test]
    fn a_unique_calls_by_the_hp_it_has() {
        let mut chance = Rng::with_seed(1);
        let own = [80, 60, 40, 0].map(of_weight);
        let stages = [
            (100, 80),
            (80, 80),
            (79, 60),
            (60, 60),
            (59, 40),
            (39, 0),
            (3, 0),
        ];
        for (percent, weight) in stages {
            let call = called_at(&own, Calls::ByStage, percent, &mut chance);
            assert_eq!(call.map(|call| call.weight), Some(weight), "{percent}");
        }
        let own = [61, 41, 1, 80, 62, 42, 2].map(of_weight);
        for (percent, two) in [(80, [80, 80]), (60, [61, 62]), (40, [41, 42]), (0, [1, 2])] {
            let calls = (0..20).filter_map(|_| {
                let call = called_at(&own, Calls::ByStageOfTwo, percent, &mut chance);
                call.map(|call| call.weight)
            });
            assert_eq!(calls.collect::<BTreeSet<_>>(), two.into(), "{percent}");
        }
    }

    /// What it casts at a share of its HP it casts once, and what it casts at times first when
    /// that time is over.
    #[test]
    fn a_monster_casts_its_own_when_it_is_time() {
        let mut memory = Memory::default();
        let skill = 1;
        let when = When::Below(70);
        let once = OwnCast { skill, when };
        let casts = [(71, 0), (70, 1), (10, 2)].map(|(hp, at)| memory.is_time(&once, hp, 100, at));
        assert_eq!(casts, [false, true, false]);
        let skill = 2;
        let when = When::Every(1000);
        let often = OwnCast { skill, when };
        let after = STEPS_PER_SECOND;
        let casts = [0, after - 1, after, after + 1, 2 * after];
        let casts = casts.map(|at| memory.is_time(&often, 100, 100, at));
        assert_eq!(casts, [false, false, true, false, true]);
    }

    /// A Mangnyang that lost a tenth of its HP calls two others, which fight whom it fights.
    /// When it is gone and they fight nobody, they leave.
    #[test]
    fn helpers_fight_for_who_called_them() {
        let mut refdata = lair(MANGNYANG, "0");
        let own = [(77, "27"), (78, "2"), (83, "160"), (84, "161"), (85, "162")];
        refdata
            .add_characters(&monster_row(MONSTERS[0], &own))
            .unwrap();
        let kind = [(1, "162"), (8, "2"), (12, "500"), (13, "500")];
        let kind = [&kind[..], &[(66, "80"), (67, "80")]].concat();
        // `'ssou'`: two of the model 1933.
        let calls = ["1936945013", "1933", "0", "2", "2"];
        let calls: Vec<_> = (69..).zip(calls).collect();
        refdata
            .add_skills(&row(119, &[kind, calls].concat()))
            .unwrap();
        let (mut world, _, hero, mob) = against(refdata, character("Hero", 985.0, 1419.0));
        world.monster_mut(mob).unwrap().tactics.calls = Calls::ByStage;
        hurt(&mut world, hero, mob, 6);
        fight::open(&mut world, mob, hero);
        steps(&mut world, 5 * STEPS_PER_SECOND);
        let all: Vec<u32> = world.monsters().map(|(uid, _)| uid).collect();
        let foes = all.iter().map(|uid| fight::foe(&world, *uid));
        assert_eq!(foes.collect::<Vec<_>>(), [Some(hero); 3]);
        life::take_away(&mut world, mob);
        for uid in all.into_iter().filter(|uid| *uid != mob) {
            world.monster_mut(uid).unwrap().tactics.aggressive = false;
            fight::end(&mut world, uid);
        }
        steps(&mut world, STEPS_PER_SECOND);
        assert_eq!(world.monsters().count(), 0);
    }
}
