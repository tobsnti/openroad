//! The blow of a monster or a companion: [`super::attack`] the other way round, with
//! the same frames, counters, areas ([`attack::reached`]) and rules of damage. When one
//! strikes, at whom and with what is its own business (`features/monster/fight.rs`,
//! `features/cos/battle.rs`).
//! What hits do to a character is here too, those of a foe as well ([`hurt`]).
//!
//! In the saddle the mount takes the blow for its rider: the frames name the
//! mount, and its row and its HP are what the hits reckon with [F OpenVSRO,
//! 3fd41c714].

use std::collections::{BTreeMap, HashMap};
use std::mem;

use packets::agent::ingame::{
    ActionKind, CharacterDied, DamageContent, ObjectActionUpdate, PerEntityDamage, SkillEnd,
    SkillEvent, SkillPartDamage, BARS_SOURCE_DAMAGE, BARS_SOURCE_GUARD,
};
use packets::Packet;

use super::attack::{self, seeing_both, CHARACTER_RADIUS, SWING_WORD};
use super::damage::{self, Dice};
use super::wear::{self, Hits};
use super::{ailment, curse, death, knockdown, penalty, stance, target, wall};
use crate::boosts::{Boosts, Value};
use crate::casting;
use crate::companion::Task;
use crate::features::buff::api as buff;
use crate::features::movement::api::{dismount, rise};
use crate::monster::Pace;
use crate::refdata::{AttackSkill, MonsterRef};
use crate::registrar::{Death, Registrar};
use crate::tick::{steps, Stage};
use crate::values;
use crate::walk::{distance, heading, in_world, radians};
use crate::world::World;

/// How near those of the party are that take a part of each hit [F OpenVSRO, e404152d5].
const SHARED_WITHIN: f32 = 1000.0;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Blows>();
    r.timer(Stage::Combat, step);
    r.on_kill(|world, _, uid| forget(world, uid));
}

/// Monster or companion `uid` is gone and strikes no more.
pub(crate) fn forget(world: &mut World, uid: u32) {
    world.state_mut::<Blows>().dice.remove(&uid);
    ailment::forget(world, uid);
    buff::forget(world, uid);
}

#[derive(Default)]
struct Blows {
    /// Those with a casting time, by the step their hits land.
    landing: BTreeMap<u64, Vec<Blow>>,
    /// The counters of the skills of each monster and companion.
    dice: HashMap<u32, HashMap<u32, Dice>>,
}

#[derive(Clone, Copy)]
struct Blow {
    by: u32,
    /// The character, companion or monster it is meant for.
    target: u32,
    /// Who takes it: the target, or the mount under it.
    takes: u32,
    skill: AttackSkill,
    instance: u32,
}

/// The model and the row of monster or companion `uid`.
pub(super) fn striker(world: &World, uid: u32) -> Option<(u32, MonsterRef)> {
    let monster = world.monster(uid).map(|m| (m.ref_id, m.data));
    monster.or_else(|| world.companion(uid).map(|c| (c.ref_id, c.data)))
}

/// The radius of the body of the monster, the companion or the character `uid`.
pub(crate) fn radius(world: &World, uid: u32) -> f32 {
    striker(world, uid).map_or(CHARACTER_RADIUS, |(_, data)| data.radius)
}

/// The attacks of monster or companion `uid`. Most transports have none.
fn attacks(world: &World, uid: u32) -> Vec<AttackSkill> {
    let striker = striker(world, uid);
    let attacks =
        striker.map(|(ref_id, data)| world.refdata().monster_attacks(ref_id, data.rarity & 0xf));
    attacks.unwrap_or_default()
}

/// What monster or companion `uid` strikes with next, `gap` from its target's body.
pub(crate) fn choose(world: &mut World, uid: u32, gap: f32) -> Option<AttackSkill> {
    let mut attacks = attacks(world, uid);
    attacks.retain(|attack| !attack.is_for_itself() && !attack.helps);
    draw(world, attacks, gap)
}

/// One of `attacks`, `gap` from the target's body: drawn by their weights, to which one
/// that reaches further adds half of what it reaches beyond. One without a weight is never
/// drawn [F OpenVSRO, e404152d5].
pub(crate) fn draw(
    world: &mut World,
    mut attacks: Vec<AttackSkill>,
    gap: f32,
) -> Option<AttackSkill> {
    attacks.retain(|attack| attack.weight > 0);
    for attack in &mut attacks {
        attack.weight += ((attack.reach - gap).max(0.0) / 2.0) as u32;
    }
    let sum: u32 = attacks.iter().map(|attack| attack.weight).sum();
    let mut lot = world.chance().u32(0..sum.max(1));
    attacks.into_iter().find(|attack| {
        let drawn = lot < attack.weight;
        if !drawn {
            lot -= attack.weight;
        }
        drawn
    })
}

/// For how many steps a monster or companion does nothing after it began to strike with
/// `skill`: for as long as the blow lasts at its `pace`, or for its delay if it has no length,
/// and a lot of up to as long again [F OpenVSRO, e404152d5]. In the captures the next blow of a
/// Mangnyang comes 2.75 to 4.60 s after one of 2.4 or 2.5 s, 14 times [V capture, peer vSRO].
pub(crate) fn pause(world: &mut World, skill: &AttackSkill, pace: Pace) -> u64 {
    let cast = &skill.cast;
    let lasts = match cast.duration_ms {
        0 => steps(cast.reuse_ms),
        _ => (steps(cast.lasts_ms()) as f32 * pace.lasts) as u64,
    };
    lasts + world.chance().u64(0..lasts.max(1))
}

/// Monster `by` casts the skill `id` on the character `target`: a buff, which they have at
/// once, or a strike.
pub(crate) fn cast(world: &mut World, by: u32, id: u32, target: u32) {
    let refdata = world.refdata();
    if let Some(buff) = refdata.buff(id) {
        buff::bestow(world, by, &buff, target);
        return;
    }
    let skill = refdata.attack_skill(id, None, &Boosts::default());
    if let Some(skill) = skill.filter(|skill| !skill.harmless) {
        strike(world, by, target, skill);
    }
}

/// Each of the monsters `on` has what the skill `id` of monster `by`, one of them, does for
/// them: a buff, HP or a cure.
pub(crate) fn help(world: &mut World, by: u32, id: u32, on: &[u32]) {
    let Some(buff) = world.refdata().buff(id) else {
        return;
    };
    for uid in on {
        buff::give(world, by, &buff, (*uid, 100), None);
        if let (Some(heal), Some(monster)) = (buff.heal, world.monster_mut(*uid)) {
            let share = u64::from(monster.data.max_hp) * u64::from(heal.of_max[0]) / 100;
            gains(world, *uid, heal.fixed[0] + share as u32);
        }
        if let Some(cure) = &buff.cures {
            ailment::cure(world, *uid, cure);
        }
    }
}

/// Monster `uid` has `hp` more, up to its most, and who has it selected is told.
fn gains(world: &mut World, uid: u32, hp: u32) {
    let monster = world.monster_mut(uid).expect("it is there to be healed");
    monster.hp = monster.data.max_hp.min(monster.hp + hp);
    attack::tell_hp(world, uid, buff::SOURCE_HEAL);
}

/// Who struck, `by`, gets what its hits drained of whom they are on ([`Toll::drained`]).
pub(super) fn drain(world: &mut World, by: u32, tolls: &[(u32, Toll)]) {
    let all = |n: usize| tolls.iter().map(|(_, toll)| toll.drained[n]).sum();
    let (hp, mp): (u32, u32) = (all(0), all(1));
    if hp + mp == 0 {
        return;
    }
    if world.monster(by).is_some() {
        gains(world, by, hp);
    } else if world.player(by).is_some() {
        values::heal(world, by, (hp, mp), buff::SOURCE_HEAL);
    }
}

/// Monster or companion `by` strikes `target` with `skill`, and who sees both is
/// told (0xB070). The hits come along, or in a 0xB071 a casting time later (18
/// of 18) [V capture, peer vSRO]. A curse comes with them ([`curse::lay`]). For one that goes
/// [`AttackSkill::ahead`], a monster turns to `target` now and looks that way until it lands.
pub(crate) fn strike(world: &mut World, by: u32, target: u32, skill: AttackSkill) {
    let blow = Blow {
        by,
        target,
        takes: world.mover(target),
        skill,
        instance: world.next_action(),
    };
    let after = skill.follows(target);
    let angle = after.is_none().then(|| turn(world, by, target));
    let at_once = skill.cast.casting_ms == 0;
    let (kind, tolls) = if at_once {
        struck(world, by, after, &skill)
    } else {
        let at = world.steps() + steps(skill.cast.casting_ms);
        let landing = &mut world.state_mut::<Blows>().landing;
        landing.entry(at).or_default().push(blow);
        let begins = angle.map_or(ActionKind::None, |angle| ActionKind::Ahead { angle });
        (begins, Vec::new())
    };
    let update = ObjectActionUpdate::Success {
        unknown: SWING_WORD,
        skill_id: skill.cast.skill,
        source: by,
        instance: blow.instance,
        target: blow.takes,
        kind,
    };
    let both = seeing_both(world, target, Some(by));
    world.broadcast(&both, Packet::ObjectActionUpdate(update));
    if at_once {
        landed(world, by, &skill, tolls);
        curse::lay(world, by, after, &skill);
    }
}

/// Monster `by` turns to where `target` stands: the way it looks then, in radians.
fn turn(world: &mut World, by: u32, target: u32) -> f32 {
    let [from, to] = [by, target].map(|uid| target::at(world, uid).map(|(at, _)| in_world(at)));
    let way = from.zip(to).map_or(0, |(from, to)| heading(from, to));
    if let Some(monster) = world.monster_mut(by) {
        monster.position.heading = way;
    }
    radians(way)
}

/// The [`hits`] of `by` with `skill` on `target` as its frame tells them, and what they do; a
/// curse has none of its own.
fn struck(
    world: &mut World,
    by: u32,
    target: Option<u32>,
    skill: &AttackSkill,
) -> (ActionKind, Vec<(u32, Toll)>) {
    if skill.curse.is_some() {
        return (ActionKind::None, Vec::new());
    }
    let (damage, tolls) = hits(world, by, target, skill);
    let damage = Some(damage);
    (ActionKind::Attack { damage }, tolls)
}

/// Each step: the hits that are due land, unless who strikes has died or froze,
/// the target cannot be attacked any more, or it got on or off a mount since. What goes
/// [`AttackSkill::ahead`] lands whatever became of its target.
fn step(world: &mut World) {
    let now = world.steps();
    let due = world.state_mut::<Blows>().landing.remove(&now);
    for blow in due.unwrap_or_default() {
        let strikes = match world.monster(blow.by) {
            Some(monster) => monster.hp > 0 && monster.still_until <= now,
            None => {
                let lives = world.companion(blow.by).is_some_and(|pet| pet.hp > 0);
                lives && !attack::held(world, blow.by)
            }
        };
        let after = blow.skill.follows(blow.target);
        let there = |uid| world.mover(uid) == blow.takes && death::attackable(world, uid);
        if !strikes || !after.is_none_or(there) {
            continue;
        }
        let (kind, tolls) = struck(world, blow.by, after, &blow.skill);
        let end = SkillEnd::Success {
            instance: blow.instance,
            target: blow.takes,
            kind,
        };
        let seeing = seeing_both(world, blow.by, after);
        world.broadcast(&seeing, Packet::SkillEnd(end));
        landed(world, blow.by, &blow.skill, tolls);
        curse::lay(world, blow.by, after, &blow.skill);
    }
}

/// What the hits on a target deal together to who takes them and how they went, and who
/// takes which parts of them for it.
#[derive(Default)]
pub(super) struct Toll {
    pub dealt: u32,
    /// The HP it lost to them.
    pub took: u32,
    /// What they threaten a monster with ([`AttackSkill::taunt`]).
    pub threat: u32,
    /// The MP they cost it ([`Shares::by_mp`]).
    mp: u32,
    /// The HP and MP that who strikes gets for them ([`AttackSkill::drains`]).
    drained: [u32; 2],
    pub counted: Hits,
    parts: Vec<(u32, Vec<u32>)>,
    /// What who struck gets back of them ([`give_back`]).
    pub back: Vec<u32>,
}

impl Toll {
    /// What is no hit of a skill `dealt`: it wears nothing and breaks no song.
    pub(super) fn plain(dealt: u32) -> Self {
        Toll {
            dealt,
            threat: dealt,
            ..Toll::default()
        }
    }

    /// That of `hits` with `skill`, which `dealt` this much to one who `had` so many HP.
    pub(super) fn new(
        dealt: u32,
        hits: &[SkillPartDamage],
        shares: Shares,
        skill: &AttackSkill,
        had: u32,
    ) -> Self {
        let each = hits.iter().filter_map(SkillPartDamage::value);
        let part = |n: usize| (u64::from(dealt) * u64::from(skill.drains[n]) / 100) as u32;
        Toll {
            dealt,
            took: dealt.min(had),
            threat: skill.taunt.threat(each.map(|value| value.amount)),
            counted: Hits::from(hits),
            mp: shares.paid,
            drained: [part(0).min(had), part(1).min(shares.mp)],
            parts: shares.parts(),
            back: Vec::new(),
        }
    }
}

/// Who takes a part of each hit on a target for it, and which. In the saddle nobody does,
/// for the mount takes the hits [F OpenVSRO, e404152d5].
pub(super) struct Shares {
    /// Who holds a link to it, for how many percent ([`buff::taker`]), and the parts.
    taker: Option<(u32, u32)>,
    taken: Vec<u32>,
    /// How many percent the others take together ([`buff::divides`]), who they are, and the
    /// parts of each.
    percent: u32,
    others: Vec<u32>,
    parts: Vec<u32>,
    /// How many percent of what is left to it cost it MP instead
    /// ([`crate::boosts::Boosts::by_mp`]), and the MP it has and has paid.
    by_mp: u32,
    mp: u32,
    paid: u32,
}

impl Shares {
    pub(super) fn of(world: &World, target: u32, skill: &AttackSkill) -> Self {
        let on_foot = !world.rides(target);
        let taker = buff::taker(world, target, skill.magical).filter(|_| on_foot);
        let percent = buff::divides(world, target).filter(|_| on_foot);
        let own = world.player(target).filter(|_| on_foot);
        Shares {
            taker,
            taken: Vec::new(),
            percent: percent.unwrap_or(0),
            others: percent.map_or(Vec::new(), |_| others(world, target)),
            parts: Vec::new(),
            by_mp: own.map_or(0, |_| world.boosts(target).by_mp),
            mp: own.map_or(0, |own| own.character.mp),
            paid: 0,
        }
    }

    /// What a hit of `amount` takes off the HP of the target: who holds the link takes its
    /// part first, then the others theirs of the rest, or nobody if that is less than 1
    /// each. Then its own MP take theirs, 3 MP for 2 points, as long as there are any
    /// [F OpenVSRO, e404152d5].
    pub(super) fn kept(&mut self, amount: u32) -> u32 {
        let part = self.taker.map_or(0, |(_, percent)| amount * percent / 100);
        self.taken.extend((part > 0).then_some(part));
        let amount = amount - part;
        let kept = amount * (100 - self.percent) / 100;
        let kept = match (amount - kept).checked_div(self.others.len() as u32) {
            None | Some(0) => amount,
            Some(part) => {
                self.parts.push(part);
                kept
            }
        };
        let on_mp = kept * self.by_mp / 100;
        let cost = on_mp * 3 / 2;
        let paid = cost.min(self.mp - self.paid);
        self.paid += paid;
        kept - on_mp + (cost - paid) * 2 / 3
    }

    fn parts(self) -> Vec<(u32, Vec<u32>)> {
        let taken = self.taker.map(|(uid, _)| (uid, self.taken));
        let parts = self.others.into_iter().map(|uid| (uid, self.parts.clone()));
        taken.into_iter().chain(parts).collect()
    }
}

/// The living of the party that the character `uid` shares the EXP with,
/// [`SHARED_WITHIN`] of it.
fn others(world: &World, uid: u32) -> Vec<u32> {
    let character = |of: u32| &world.player(of).expect("it is in the game").character;
    let place = |of: u32| character(of).position;
    let near = |of: &u32| distance(place(*of), place(uid)) <= SHARED_WITHIN;
    let mut others = world.hunters(uid);
    others.retain(|of| *of != uid && character(*of).hp > 0 && near(of));
    others
}

/// The hits of `by` with `skill` on `target` and each other that it reaches
/// ([`attack::reached`]), and what they do to it ([`hits_on`]).
pub(super) fn hits(
    world: &mut World,
    by: u32,
    target: Option<u32>,
    skill: &AttackSkill,
) -> (DamageContent, Vec<(u32, Toll)>) {
    let (mut entities, mut tolls) = (Vec::new(), Vec::new());
    for (target, share, _) in attack::reached(world, by, target, skill, None) {
        let (told, toll) = hits_on(world, by, target, share, skill);
        entities.extend(told);
        tolls.push((target, toll));
    }
    let instance_count = skill.hits;
    let damage = DamageContent {
        instance_count,
        entities,
    };
    (damage, tolls)
}

/// The hits of `by` with `skill` on `target`, which takes `share` percent of their damage,
/// as they are told, taken off the HP of who takes them, and their [`Toll`].
fn hits_on(
    world: &mut World,
    by: u32,
    target: u32,
    share: u32,
    skill: &AttackSkill,
) -> (impl Iterator<Item = PerEntityDamage>, Toll) {
    let (_, data) = striker(world, by).expect("who strikes is there");
    let mut hitter = damage::monster_hitter(&data, skill);
    let boosts = world.boosts(by);
    let bonus = if skill.magical {
        Value::MagDamage
    } else {
        Value::PhyDamage
    };
    hitter.hit = boosts.on(Value::Hit, hitter.hit).max(0.0);
    hitter.bonus = boosts.on(bonus, 0.0);
    hitter.deals = boosts.on(Value::Dealt, 1.0);
    if skill.critical {
        hitter.critical = boosts.on(Value::Critical, hitter.critical as f32) as i32;
    }
    let mut parts = [(hitter, target::guard(world, target, skill))];
    parts[0].1.falls = knockdown::fall(world, by, target, skill.cast.skill);
    parts[0].1.returns = target::returns(world, by, target);
    let dice = &world.state::<Blows>().dice;
    let dice = dice.get(&by).and_then(|dice| dice.get(&skill.cast.skill));
    let mut dice = dice.copied().unwrap_or_default();
    let walled = wall::takes(world, target, skill, &mut parts, &mut dice);
    let mut shares = Shares::of(world, target, skill);
    let had = *target::hp(world, target);
    let mut hp = had;
    let (hits, dealt, back) = damage::roll(
        &parts[0],
        None,
        skill,
        |amount| shares.kept((amount * share / 100).max(1)),
        &mut hp,
        &mut dice,
        world.chance(),
    );
    *target::hp(world, target) = hp;
    let all = &mut world.state_mut::<Blows>().dice;
    all.entry(by).or_default().insert(skill.cast.skill, dice);
    let toll = Toll {
        back,
        ..Toll::new(dealt, &hits, shares, skill, had)
    };
    let struck = toll.counted.struck;
    if walled.is_none() || dealt > 0 {
        ailment::rouse(world, target, dealt > 0 && skill.magical);
    }
    let (by, own) = (world.master(by), skill.cast.skill);
    let guards = |walled: &wall::Walled| walled.keeps_off(world.refdata(), own);
    let drawn = if walled.as_ref().is_some_and(guards) {
        0
    } else {
        ailment::bring(world, by, target, own, struck)
    };
    let hits = damage::with_states(hits, drawn);
    knockdown::throw(world, target, parts[0].1.falls, &hits);
    (wall::told(world.mover(target), hits, walled), toll)
}

/// After the hits of `by` with `skill`, with what they did to each: `by` gets what they drained
/// ([`drain`]), what they dealt a monster counts for it ([`attack::lost`]), and anybody else is
/// [`hurt`]. In the end it takes what they give back of it ([`give_back`]).
pub(super) fn landed(world: &mut World, by: u32, skill: &AttackSkill, tolls: Vec<(u32, Toll)>) {
    drain(world, by, &tolls);
    let mut given = Vec::new();
    for (uid, mut toll) in tolls {
        given.push((uid, mem::take(&mut toll.back)));
        ailment::answer(world, uid, by, &toll);
        if world.monster(uid).is_none() {
            hurt(world, uid, skill.cast.skill, toll, by);
        } else if toll.dealt > 0 {
            attack::lost(world, by, uid, &toll, BARS_SOURCE_DAMAGE);
        }
    }
    for (uid, back) in given {
        give_back(world, by, skill.cast.skill, &back, uid);
    }
}

/// `uid` takes what `by` gives `back` of its hits with `skill`, if it still lives. That counts
/// for nobody unless it dies of it: a monster is the kill of `by` then, but a character only
/// dies of a monster and of a foe in free battle [F OpenVSRO, e404152d5].
pub(super) fn give_back(world: &mut World, uid: u32, skill: u32, back: &[u32], by: u32) {
    if back.is_empty() || !ailment::lives(world, uid) {
        return;
    }
    let left = *target::hp(world, uid);
    take(world, uid, skill, back);
    if world.monster(uid).is_none() {
        let in_battle = world.foes_by(uid, by) == Some(CharacterDied::FREE_BATTLE);
        let counts = in_battle || world.monster(by).is_some();
        lost(world, uid, if counts { by } else { 0 });
    } else if *target::hp(world, uid) == 0 {
        attack::lost(world, by, uid, &Toll::plain(left), BARS_SOURCE_DAMAGE);
    } else {
        attack::tell_hp(world, uid, BARS_SOURCE_DAMAGE);
    }
}

/// After hits of `by` with `skill` on `uid`, a companion or a character ([`suffer`]): the
/// modules are told of what one character took off another ([`World::struck`]).
pub(super) fn hurt(world: &mut World, uid: u32, skill: u32, toll: Toll, by: u32) {
    let dealt = toll.dealt;
    let [striker, struck] = [by, uid].map(|uid| world.master(uid));
    suffer(world, uid, skill, toll, by);
    if dealt > 0 {
        world.struck(striker, struck, dealt);
    }
}

/// What hits of `by` with `skill` do to `uid`. A companion that has an attack fights who
/// struck it, even if they dealt none, unless it fights already [F OpenVSRO, e404152d5]. One
/// without goes on with what it is about.
///
/// A character gets up if it sits, even if they dealt none [F OpenVSRO, e404152d5], and is in
/// a fight, in the saddle too [U]; what it wears may lose a point and what it plays may end,
/// then it has [`lost`] what they dealt, and after it the others their parts.
fn suffer(world: &mut World, uid: u32, skill: u32, toll: Toll, by: u32) {
    if let Some(companion) = world.companion(uid) {
        if !matches!(companion.task, Task::Fights(_)) && !attacks(world, uid).is_empty() {
            world.companion_mut(uid).expect("just seen").task = Task::Fights(by);
        }
        if toll.dealt > 0 {
            bled(world, uid, by, BARS_SOURCE_DAMAGE);
        }
        return;
    }
    let by = world.master(by);
    // One that shared the hits on another of the same area may have died of them.
    if world.player(uid).is_some_and(|player| player.dead) {
        return;
    }
    rise(world, uid);
    stance::engage(world, uid);
    world.stir(uid);
    if world.mount(uid).is_none() {
        wear::armour(world, uid, toll.counted);
        buff::struck(world, uid, toll.counted.struck);
    }
    casting::spend(world, uid, toll.mp);
    if toll.dealt > 0 {
        lost(world, uid, by);
    }
    for (uid, parts) in toll.parts {
        let lives = world.player(uid).is_some_and(|p| !p.dead);
        if lives && !parts.is_empty() {
            take_part(world, uid, skill, &parts, by);
        }
    }
}

/// Character `uid`, or the mount under it, takes the `parts` of the hits of `skill` on
/// another, or what its curse takes. It does not get up for them and is in no fight
/// [F OpenVSRO, e404152d5].
pub(super) fn take_part(world: &mut World, uid: u32, skill: u32, parts: &[u32], by: u32) {
    take(world, uid, skill, parts);
    lost(world, uid, by);
}

/// Takes `parts` of the hits of `skill` on another off `uid`, or off the mount under it, and
/// tells who knows it (0xB0BC).
fn take(world: &mut World, uid: u32, skill: u32, parts: &[u32]) {
    let dealt: u32 = parts.iter().sum();
    let hp = target::hp(world, uid);
    *hp = hp.saturating_sub(dealt);
    let event = SkillEvent::Damage {
        ref_skill_id: skill,
        killing_blow: *hp == 0,
        target: world.mover(uid),
        damage: parts.to_vec(),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::SkillEvent(event));
}

/// Character `uid`, or the mount under it, has lost HP to `by` ([`bled`]).
fn lost(world: &mut World, uid: u32, by: u32) {
    let struck = world.mover(uid);
    bled(world, struck, by, BARS_SOURCE_DAMAGE);
}

/// `uid`, which is no monster, has lost HP of its own to `by`. The one client that shows them
/// is told what is left (0x3057), or a character dies (3 of 3) [V capture, peer vSRO], which
/// may cost it EXP ([`penalty`]) and is told to the modules ([`Registrar::on_death`]). That it
/// is told of the EXP before its death is [U]; both came in the same millisecond (3 of 3).
///
/// A mount without any left is gone, and its rider on foot [F OpenVSRO, 3fd41c714].
pub(super) fn bled(world: &mut World, uid: u32, by: u32, source: u16) {
    let died = *target::own_hp(world, uid) == 0;
    if let Some(companion) = world.companion_mut(uid) {
        companion.hurt_by = by;
        attack::tell_hp(world, uid, source);
        if died {
            world.companion_died(world.master(uid), world.master(by));
        }
    } else if !died {
        attack::tell_hp(world, uid, source);
    } else if let Some((rider, _)) = world.ridden(uid) {
        dismount(world, rider);
        world.companion_died(rider, by);
    } else {
        let cause = death::cause(world, uid, by);
        fall(world, uid, by, cause);
    }
}

/// The character `uid` has no HP left and dies of `cause` by `by`.
fn fall(world: &mut World, uid: u32, by: u32, cause: u8) {
    let level = target::level(world, uid);
    penalty::lose(world, uid, by, cause);
    death::die(world, uid, cause);
    world.died(Death {
        uid,
        by,
        cause,
        level,
    });
}

/// The guard of a town takes 2 % of its HP from the character `uid`, which dies of it as of a
/// monster [F OpenVSRO, e404152d5].
pub(super) fn guard_strikes(world: &mut World, uid: u32, max_hp: u32) {
    let taken = (f64::from(max_hp) * f64::from(0.02_f32)) as u32;
    let hp = target::own_hp(world, uid);
    *hp = hp.saturating_sub(taken);
    if *hp == 0 {
        return fall(world, uid, 0, CharacterDied::MONSTER);
    }
    attack::tell_hp(world, uid, BARS_SOURCE_GUARD);
}
