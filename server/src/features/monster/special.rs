//! What a monster casts besides the attacks it draws [F OpenVSRO, e404152d5]: the skills
//! whose time comes ([`OwnCast`]), and those that call helpers (`'ssou'`), which some uniques
//! cast when they lost enough of their HP ([`Calls`]). Haroeris and Seth change their shapes
//! (`'msch'`): each has skills of its own, and only those of the shape it has are cast. Many
//! uniques, priests and witches have buffs and heals, for themselves or for all monsters that
//! fight whom they fight ([`Buff::squad`](crate::refdata::Buff::squad)).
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
use crate::boosts::Boosts;
use crate::features::combat::api as combat;
use crate::nest::{Calls, OwnCast, Tactics, When};
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{fires, steps, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Special>();
    r.on_hurt(hurt);
    r.on_kill(killed);
    r.timer(Stage::Combat, step);
}

#[derive(Default)]
struct Special {
    /// What each monster remembers, by its unique id.
    of: BTreeMap<u32, Memory>,
    /// What monsters cast that is no strike, by the step at which it comes.
    casts: BTreeMap<u64, Vec<Cast>>,
    /// Who called each helper, by the helper's unique id.
    callers: BTreeMap<u32, Caller>,
    /// The chests by the unique ids of Haroeris and Seth, who call them. Nobody can strike
    /// one: it dies when its caller does, and leaves its loot where it stands.
    chests: BTreeMap<u32, u32>,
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
struct Cast {
    by: u32,
    /// Who killed the caster, if it casts as it dies.
    killer: Option<u32>,
    skill: u32,
    instance: u32,
}

#[derive(Clone, Copy)]
struct Caller {
    uid: u32,
    /// Whom the helper goes for as soon as it can: who killed the caller.
    killer: Option<u32>,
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
    if monster.is_some_and(|monster| monster.tactics.calls.is_by_stage()) {
        let memory = world.state_mut::<Special>().of.entry(uid).or_default();
        memory.lost = memory.lost.saturating_add(damage);
    }
}

/// The character `killer` killed monster `uid`, and so its chest. It casts its last skill on
/// them.
fn killed(world: &mut World, killer: u32, uid: u32) {
    let chest = world.state_mut::<Special>().chests.remove(&uid);
    forget(world, uid);
    if let Some(chest) = chest {
        combat::slay(world, (killer != 0).then_some(killer), chest);
    }
    let Some(monster) = world.monster(uid).filter(|_| killer != 0) else {
        return;
    };
    let skills = world.refdata().last_skills(monster.ref_id);
    let drawn = world.chance().f32() * 100.0;
    let Some(id) = last_of(&skills, drawn) else {
        return;
    };
    let skill = world.refdata().attack_skill(id, None, &Boosts::default());
    match skill.filter(AttackSkill::is_for_itself) {
        Some(skill) => cast(world, uid, &skill, Some(killer)),
        None => combat::cast(world, uid, id, killer),
    }
}

/// Which of `skills`, each with its weight, a monster casts as it dies, if it draws `drawn` of
/// a hundred. What their weights leave is for none, and one without a weight is always cast
/// when its turn comes [F OpenVSRO, e404152d5].
fn last_of(skills: &[(u32, u32)], drawn: f32) -> Option<u32> {
    let mut sum = 0;
    let mut skills = skills.iter();
    let last = skills.find(|(_, weight)| {
        sum += weight;
        *weight == 0 || sum as f32 >= drawn
    });
    last.map(|(id, _)| *id)
}

/// Monster `uid` is gone.
pub(super) fn forget(world: &mut World, uid: u32) {
    let special = world.state_mut::<Special>();
    special.of.remove(&uid);
    special.callers.remove(&uid);
    if let Some(chest) = special.chests.remove(&uid) {
        life::take_away(world, chest);
    }
}

/// What monster `uid` does next in its fight, `gap` from its target's body, of what its shape
/// can: it calls helpers if it lost a tenth of its HP, else it casts what it is time for, else
/// what it draws.
pub(super) fn choose(world: &mut World, uid: u32, gap: f32) -> Option<AttackSkill> {
    let monster = world.monster(uid)?;
    let (tactics, hp, max_hp) = (monster.tactics, monster.hp, monster.data.max_hp.max(1));
    let refdata = world.refdata();
    let mut all = refdata.monster_attacks(monster.ref_id, monster.data.rarity & 0xf);
    all.retain(|skill| skill.shape == monster.shape);
    let own = refdata.own_casts(tactics.id).to_vec();
    let is_own = |skill: &AttackSkill| own.iter().any(|own| own.skill == skill.cast.skill);
    let (timed, drawn): (Vec<_>, Vec<_>) = all.into_iter().partition(is_own);
    let by_stage = tactics.calls.is_by_stage();
    let (calls, drawn): (Vec<_>, Vec<_>) = drawn.into_iter().partition(|s| s.calls && by_stage);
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
    if tactics.calls == Calls::Evenly {
        let near = drawn.iter().filter(|s| s.weight > 0 && s.reach > gap);
        let near: Vec<_> = near.copied().collect();
        if let Some(skill) = world.chance().choice(near) {
            return Some(skill);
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
        Calls::ByLot | Calls::Evenly => None,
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

/// Monster `uid` casts `skill`, which is for itself or helps it. Who sees it is told (0xB070,
/// with no target); a shape changes at once, and the rest comes when it has cast it. With a
/// `killer` it casts as it dies of them.
pub(super) fn cast(world: &mut World, uid: u32, skill: &AttackSkill, killer: Option<u32>) {
    let cast = Cast {
        by: uid,
        killer,
        skill: skill.cast.skill,
        instance: world.next_action(),
    };
    let buff = world.refdata().buff(cast.skill);
    let update = ObjectActionUpdate::Success {
        unknown: buff.map_or(CALL_WORD, |buff| buff.word()),
        skill_id: cast.skill,
        source: uid,
        instance: cast.instance,
        target: 0,
        kind: ActionKind::None,
    };
    let seeing = world.observers(uid);
    world.broadcast(&seeing, Packet::ObjectActionUpdate(update));
    if let Some(shape) = skill.turns {
        let monster = world.monster_mut(uid).expect("it is there to cast");
        monster.shape = shape;
    }
    let at = world.steps() + steps(skill.cast.casting_ms).max(1);
    let special = world.state_mut::<Special>();
    if skill.calls {
        special.of.entry(uid).or_default().lost = 0;
    }
    special.casts.entry(at).or_default().push(cast);
}

fn step(world: &mut World) {
    let now = world.steps();
    let due = world.state_mut::<Special>().casts.remove(&now);
    for cast in due.unwrap_or_default() {
        finish(world, cast);
    }
    if fires(now, STEPS_PER_SECOND) {
        tend(world);
    }
}

/// Who cast `cast` is through with it (0xB071), unless it froze since, or died of something
/// else: it helps the monster and its squad, or brings what the monster called.
fn finish(world: &mut World, cast: Cast) {
    let now = world.steps();
    let able = world.monster(cast.by).is_some_and(|caster| {
        let can = caster.hp > 0 && caster.still_until <= now;
        can || cast.killer.is_some()
    });
    if !able {
        return;
    }
    let end = SkillEnd::Success {
        instance: cast.instance,
        target: 0,
        kind: ActionKind::None,
    };
    let seeing = world.observers(cast.by);
    world.broadcast(&seeing, Packet::SkillEnd(end));
    match world.refdata().buff(cast.skill) {
        Some(buff) if buff.squad => {
            let squad = fight::squad(world, cast.by);
            combat::help(world, cast.by, cast.skill, &squad);
        }
        Some(_) => combat::help(world, cast.by, cast.skill, &[cast.by]),
        None => bring(world, cast),
    }
}

/// The helpers of `call` come up around the caller.
fn bring(world: &mut World, call: Cast) {
    let caller = world.monster(call.by).expect("it called them");
    let (at, body) = (caller.position, caller.data.radius);
    let refdata = world.refdata();
    let strikes = refdata.monster_attacks(caller.ref_id, caller.data.rarity & 0xf);
    let reach = strikes.iter().map(|skill| skill.reach).fold(0.0, f32::max);
    let tactics = Tactics {
        home_radius: STRAYS,
        chase: reach + FURTHER,
        aggressive: true,
        sees_hidden: false,
        ..Tactics::default()
    };
    let row = refdata.skill(call.skill).expect("it was cast");
    let kinds: Vec<_> = row.helpers().collect();
    let own = refdata.code_name(caller.ref_id).unwrap_or_default();
    let (own, skill) = (own.to_owned(), row.code_name().to_owned());
    for (kind, (model, class, least, most)) in kinds.into_iter().enumerate() {
        let refdata = world.refdata();
        let Some(mut data) = refdata.monster(model) else {
            continue;
        };
        let code = refdata.code_name(model).unwrap_or_default();
        let name = place_name(&own, &skill, code, kind);
        let is_chest = name.as_ref().is_some_and(|name| name.ends_with(CHEST));
        let place = name.and_then(|name| refdata.helper_places.get(&name));
        let (from, spread) = match place {
            Some(place) => {
                let there = Position {
                    x: at.x + place.x,
                    y: at.y + place.y,
                    z: at.z + place.z,
                    ..at
                };
                (refdata.ground.nearest(there), place.around)
            }
            None => (at, body + data.radius + AROUND),
        };
        if class != 0 {
            data = data.of_rarity(class);
        }
        let count = world.chance().u32(least.min(most)..=most);
        for _ in 0..count.min(MOST) {
            let away = life::away(spread, world.chance());
            let angle = world.chance().f32() * TAU;
            let (Ok(up) | Err(up)) = world.refdata().ground.beside(from, angle, away);
            let uid = world.place_monster(model, up).expect("it has a row");
            let helper = world.monster_mut(uid).expect("it was just placed");
            (helper.data, helper.hp, helper.tactics) = (data, data.max_hp, tactics);
            helper.home = at;
            if is_chest {
                (helper.untouchable, helper.tactics.aggressive) = (true, false);
            }
            sight::monster_returned(world, uid);
            world.appeared(uid);
            let special = world.state_mut::<Special>();
            if is_chest {
                special.chests.insert(call.by, uid);
            } else {
                let caller = Caller {
                    uid: call.by,
                    killer: call.killer,
                };
                special.callers.insert(uid, caller);
            }
        }
    }
}

/// How the code name of a chest ends, and that of its place.
const CHEST: &str = "_DROP";

/// The name of the place where the `kind`th kind of helpers of `skill` comes up, all by their
/// code names: Haroeris and Seth, who never go anywhere, have places for them around where they
/// stand. Those of anyone else come up around the caller [F OpenVSRO, e404152d5].
fn place_name(caller: &str, skill: &str, helper: &str, kind: usize) -> Option<String> {
    let number = match (caller, skill) {
        ("MOB_SD_HAROERIS" | "MOB_SD_SETH", _) if helper.ends_with(CHEST) => {
            return Some(format!("{caller}{CHEST}"));
        }
        ("MOB_SD_HAROERIS", "MSKILL_SD_HAROERIS_ATTACK08") => 2,
        ("MOB_SD_SETH", "MSKILL_SD_SETH_ATTACK16") => (kind + 1).min(3),
        ("MOB_SD_HAROERIS" | "MOB_SD_SETH", _) => 1,
        _ => return None,
    };
    Some(format!("{caller}_SUMMON{number}"))
}

/// Once a second: the helpers follow who called them, into its fight too. Those of one that
/// called as it died go for who killed it. The helpers of one that is gone leave, but for those
/// that still fight.
fn tend(world: &mut World) {
    let now = world.steps();
    let callers = &world.state::<Special>().callers;
    let callers: Vec<_> = callers.iter().map(|(uid, by)| (*uid, *by)).collect();
    for (uid, by) in callers {
        let is_calm = !fight::fights(world, uid);
        let caller = world.monster(by.uid).filter(|caller| caller.hp > 0);
        let at = caller.map(|caller| caller.position);
        if at.is_none() && by.killer.is_none() {
            if is_calm {
                life::take_away(world, uid);
            }
            continue;
        }
        let helper = world
            .monster_mut(uid)
            .expect("it is forgotten when it is gone");
        helper.home = at.unwrap_or(helper.home);
        let is_ready = is_calm && helper.new_until <= now && helper.still_until <= now;
        let foe = by.killer.or_else(|| fight::foe(world, by.uid));
        if let Some(foe) = foe.filter(|_| is_ready) {
            let callers = &mut world.state_mut::<Special>().callers;
            callers.insert(uid, Caller { killer: None, ..by });
            fight::open(world, uid, foe);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::boosts::Value;
    use crate::features::testing::fight::{against, lair, monster_row, MANGNYANG, MONSTERS};
    use crate::features::testing::{character, row, steps};
    use crate::monster::entity;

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

    /// The row of a skill `id` that costs no time, of the type `kind`, with `params`. One with
    /// `'dura'` runs.
    fn skill(id: &str, kind: &str, params: &[&str]) -> String {
        let runs = ["0", "3"][usize::from(params.contains(&"1685418593"))];
        let columns = [(1, id), (2, id), (8, "2"), (21, "10"), (66, "100")];
        let columns = [&columns[..], &[(67, kind), (68, runs)]].concat();
        let params = (69..).zip(params.iter().copied());
        row(119, &columns.into_iter().chain(params).collect::<Vec<_>>())
    }

    /// One that turned casts only what its new shape can, and is shown in it.
    #[test]
    fn a_monster_casts_what_its_shape_can() {
        let mut refdata = lair(MANGNYANG, "0");
        let own = [(77, "27"), (78, "2"), (83, "161"), (84, "162"), (85, "163")];
        refdata
            .add_characters(&monster_row(MONSTERS[0], &own))
            .unwrap();
        // `'msch'` 5, and `'ssou'` of the type `X`.
        for own in [
            skill("162", "80", &["1836278632", "5", "1"]),
            skill("163", "88", &["1936945013", "1933", "0", "1", "1"]),
        ] {
            refdata.add_skills(&own).unwrap();
        }
        let (mut world, _, _, mob) = against(refdata, character("Hero", 985.0, 1419.0));
        world.monster_mut(mob).unwrap().tactics.calls = Calls::Evenly;
        let chosen = |world: &mut World| {
            let skills = (0..20).filter_map(|_| choose(world, mob, 0.0));
            skills
                .map(|skill| (skill.cast.skill, skill.turns))
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(chosen(&mut world), [(161, None), (162, Some(1))].into());
        let all = world.refdata().monster_attacks(1933, 0);
        let turning = all.iter().find(|skill| skill.turns.is_some()).unwrap();
        cast(&mut world, mob, turning, None);
        assert_eq!(chosen(&mut world), [(163, None)].into());
        let shown = entity(mob, world.monster(mob).unwrap(), &world);
        let shown = shown.interaction.unwrap();
        assert_eq!((shown.flags, shown.typed_value), (6, Some((2, 5))));
    }

    /// The chests have places of their own, and so have the helpers of two skills.
    #[test]
    fn the_helpers_of_haroeris_and_seth_have_places() {
        let places = [
            ("SETH", "09", "MOB_SD_ERIS", 1, "SUMMON1"),
            ("SETH", "16", "MOB_SD_ERIS", 1, "SUMMON2"),
            ("SETH", "17", "MOB_SD_SETH_DROP", 0, "DROP"),
            ("HAROERIS", "05", "MOB_SD_ERIS", 0, "SUMMON1"),
            ("HAROERIS", "08", "MOB_SD_ERIS", 0, "SUMMON2"),
        ];
        for (who, attack, helper, kind, place) in places {
            let caller = format!("MOB_SD_{who}");
            let skill = format!("MSKILL_SD_{who}_ATTACK{attack}");
            let name = place_name(&caller, &skill, helper, kind);
            assert_eq!(name, Some(format!("{caller}_{place}")), "{skill}");
        }
        assert_eq!(place_name("MOB_CH_TIGERWOMAN", "", "MOB_CH_TIGER", 0), None);
    }

    /// The chest of Seth comes up at its place. Nobody can strike it, but it dies when he does.
    #[test]
    fn a_chest_dies_with_who_called_it() {
        let mut refdata = lair(MANGNYANG, "0");
        let seth = [(2, "MOB_SD_SETH"), (77, "27"), (83, "162")];
        let chest = [(2, "MOB_SD_SETH_DROP")];
        for of in [
            monster_row(MONSTERS[0], &seth),
            monster_row(MONSTERS[1], &chest),
        ] {
            refdata.add_characters(&of).unwrap();
        }
        let calls = skill("162", "80", &["1936945013", "1954", "0", "1", "1"]);
        refdata.add_skills(&calls).unwrap();
        let place = ["0", "INS_DEFAULT", "MOB_SD_SETH_DROP", "0", "20", "0", "30"];
        let place = [&place[..], &["0"; 10]].concat().join("\t");
        let tables = |file: &str| match file {
            "refgameworldnpc.tsv" => &*place,
            _ => "",
        };
        refdata.add_shapes(tables).unwrap();
        let (mut world, _, hero, mob) = against(refdata, character("Hero", 985.0, 1419.0));
        let all = world.refdata().monster_attacks(1933, 0);
        cast(&mut world, mob, &all[0], None);
        steps(&mut world, 1);
        let chest = world.monsters().find(|(uid, _)| *uid != mob);
        let (chest, at) = chest.map(|(uid, chest)| (uid, chest.position)).unwrap();
        let from = world.monster(mob).unwrap().position;
        assert_eq!((at.x - from.x, at.z - from.z), (20.0, 30.0));
        assert_eq!(combat::stands(&world, chest), None);
        combat::slay(&mut world, Some(hero), mob);
        assert_eq!(world.monster(chest).map(|chest| chest.hp), Some(0));
    }

    /// A Mangnyang that lost a tenth of its HP calls two others, which fight whom it fights.
    /// When it is gone and they fight nobody, they leave.
    #[test]
    fn helpers_fight_for_who_called_them() {
        let mut refdata = lair(MANGNYANG, "0");
        let own = [(77, "27"), (78, "2"), (83, "160"), (84, "161"), (85, "162")];
        // Who is called bites like it, but has no call to draw.
        let mut other = MONSTERS[0];
        other[0] = "1954";
        for of in [
            monster_row(MONSTERS[0], &own),
            monster_row(other, &own[..4]),
        ] {
            refdata.add_characters(&of).unwrap();
        }
        let kind = [(1, "162"), (8, "2"), (12, "500"), (13, "500")];
        let kind = [&kind[..], &[(66, "80"), (67, "80")]].concat();
        // `'ssou'`: two of the model 1954.
        let calls = ["1936945013", "1954", "0", "2", "2"];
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

    /// What a monster does for its side is on all that fight whom it fights, until they die. Who
    /// sees them later is shown it, and no heal gives more than they lost.
    #[test]
    fn a_monster_helps_who_fights_its_foe() {
        let others = MANGNYANG.replace("1933", "1954").repeat(2);
        let mut refdata = lair(&[MANGNYANG, &others].concat(), "0");
        let own = [(77, "27"), (78, "2"), (83, "162")];
        let own = monster_row(MONSTERS[0], &own);
        refdata.add_characters(&own).unwrap();
        // `'efr'` of the shape 7 with `'dura'` and `'dru'`, and with `'heal'`.
        let squad = ["6645362", "1", "7", "100", "5", "0", "1"];
        let runs = ["1685418593", "300000", "6582901", "30", "30"];
        let heals = ["1751474540", "10", "50", "0", "0"];
        for (id, kind, params) in [("162", "66", runs), ("163", "72", heals)] {
            let own = skill(id, kind, &[squad.as_slice(), &params].concat());
            refdata.add_skills(&own).unwrap();
        }
        let (mut world, _, hero, _) = against(refdata, character("Hero", 985.0, 1419.0));
        let all = world.monsters().map(|(uid, monster)| (monster.ref_id, uid));
        let all: Vec<_> = all.collect::<BTreeSet<_>>().into_iter().collect();
        let [(_, mob), (_, other), (_, idle)] = all[..] else {
            panic!("three are there");
        };
        world.monster_mut(idle).unwrap().tactics.aggressive = false;
        for uid in [mob, other] {
            fight::open(&mut world, uid, hero);
        }
        steps(&mut world, STEPS_PER_SECOND);
        let on = |world: &World| {
            [mob, other, idle].map(|uid| world.boosts(uid).on(Value::PhyDamage, 0.0))
        };
        assert_eq!(on(&world), [30.0, 30.0, 0.0]);
        let shown = entity(other, world.monster(other).unwrap(), &world);
        let shown = shown.state.unwrap().buffs;
        let shown = shown.iter().map(|buff| buff.ref_skill_id);
        assert_eq!(shown.collect::<Vec<_>>(), [162]);

        let whole = world.monster(other).unwrap().data.max_hp;
        for (uid, hp) in [(mob, 1), (other, whole - 20)] {
            world.monster_mut(uid).unwrap().hp = hp;
        }
        combat::help(&mut world, mob, 163, &[mob, other]);
        let hp = [mob, other].map(|uid| world.monster(uid).unwrap().hp);
        assert_eq!(hp, [38, whole]);

        combat::slay(&mut world, Some(hero), other);
        assert_eq!(on(&world), [30.0, 0.0, 0.0]);
    }

    /// The jars of a tomb have six skills for it, of which one weighs half of a hundred.
    #[test]
    fn a_monster_draws_what_it_casts_as_it_dies() {
        let jar = [(1, 50), (2, 10)];
        let drawn = [0.0, 50.0, 50.1, 60.0, 60.1].map(|drawn| last_of(&jar, drawn));
        assert_eq!(drawn, [Some(1), Some(1), Some(2), Some(2), None]);
        assert_eq!(last_of(&[(1, 0), (2, 100)], 99.0), Some(1));
    }

    /// Who kills a monster is struck by its last skill, gets the buff it is, or has to fight the
    /// helper it calls.
    #[test]
    fn a_monster_casts_its_last_skill_on_who_kills_it() {
        let kills = |last: String| {
            let mut refdata = lair(MANGNYANG, "0");
            let own = [(77, "27"), (78, "2"), (83, "162")];
            let own = monster_row(MONSTERS[0], &own);
            refdata.add_characters(&own).unwrap();
            refdata.add_skills(&last).unwrap();
            let (mut world, _, hero, mob) = against(refdata, character("Hero", 985.0, 1419.0));
            combat::slay(&mut world, Some(hero), mob);
            (world, hero, mob)
        };
        let hp = |world: &World, uid| world.player(uid).unwrap().character.hp;

        // `'att'`
        let strikes = skill("162", "68", &["6386804", "9", "100", "20", "20", "100"]);
        let (world, hero, _) = kills(strikes);
        let (unhurt, whole, _) = kills(skill("161", "68", &[]));
        assert!(hp(&world, hero) < hp(&unhurt, whole));

        // `'dura'` and `'dru'`
        let buff = [(1, "162"), (8, "2"), (22, "1"), (23, "1"), (29, "1")];
        let buff = [&buff[..], &[(66, "100"), (67, "68"), (68, "3")]].concat();
        let params = [
            (69, "1685418593"),
            (70, "300000"),
            (71, "6582901"),
            (73, "5"),
        ];
        let (world, hero, _) = kills(row(119, &[&buff[..], &params].concat()));
        assert_ne!(world.boosts(hero), unhurt.boosts(whole));

        // `'ssou'`
        let calls = skill("162", "68", &["1936945013", "1933", "0", "1", "1"]);
        let (mut world, hero, mob) = kills(calls);
        steps(&mut world, 5 * STEPS_PER_SECOND);
        let helper = world.monsters().find(|(uid, it)| *uid != mob && it.hp > 0);
        let (helper, _) = helper.expect("it was called");
        assert_eq!(fight::foe(&world, helper), Some(hero));
    }
}
