//! A monster that was hurt fights back: it runs after its target, strikes when
//! that is in reach, does nothing for a while, and begins again. It takes its
//! turns with the calm ones ([`super::think`]); a fight is only what it has to
//! remember between them.
//!
//! The rules are the original server's as OpenVSRO rebuilt them
//! [F OpenVSRO, e404152d5]; the captures show the run, the frames and the
//! pauses (47 blows) [V capture, peer vSRO], but neither a change of target nor
//! how far a monster follows. Not modelled yet: that a monster which gets no
//! blow in takes the next one who hits it, that the others near join in when a
//! party attacks, and the places around a target, so that several monsters of
//! one side stand in one spot.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use packets::agent::prelude::MovementPositionUpdate;
use packets::Packet;

use super::set_out;
use super::wander::HOME_RADIUS;
use crate::features::combat::api as combat;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::{steps, STEPS_PER_SECOND};
use crate::walk::{in_world, short_of, Point};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Fights>();
    r.on_hurt(hurt);
    r.on_kill(|world, _, uid| {
        world.state_mut::<Fights>().0.remove(&uid);
    });
}

/// The monsters in a fight, by uid.
#[derive(Default)]
struct Fights(BTreeMap<u32, Fight>);

#[derive(Clone, Copy)]
struct Fight {
    target: Foe,
    /// Who takes the target's place when he hurt the monster more.
    second: Option<Foe>,
    /// What it strikes with next, once it has chosen.
    next: Option<AttackSkill>,
    /// The step until which it does nothing after a blow.
    busy_until: u64,
}

/// A character that hurt the monster, and how much.
#[derive(Clone, Copy)]
struct Foe {
    uid: u32,
    threat: f32,
}

/// What the hit that opens a fight counts more than its damage.
const OPENING: f32 = 1.15;

/// How far the target gets away before the monster lets go of it: 500 for
/// 11,557 of the 12,110 nests.
const CHASE: f32 = 500.0;

/// How many home radii a monster goes from its place before [`CHASE`] shrinks by
/// every unit more.
const LEASH: f32 = 1.5;

/// How long a monster stands when its fight is over: 2 to 6 s.
const REST_STEPS: RangeInclusive<u64> = 2 * STEPS_PER_SECOND..=6 * STEPS_PER_SECOND;

/// The radius of a character's body, 4 in the row of every player model.
const CHARACTER_RADIUS: f32 = 4.0;

/// Where a monster stops before a target that stands: at this part of its reach.
const PLACE: f32 = 0.8;

/// A monster on its way chooses a new one when no more than this is left of it.
const NEARLY_THERE: f32 = 30.0;

/// Or when the way to its target has turned by 5 degrees: their cosine.
const TURNED: f32 = 0.996_194_7;

/// Character `by` took `damage` off monster `uid`. The first to do so is its
/// target, the next one its second, and nobody else's damage counts. The second
/// becomes the target when he hurt it more, a third when he stands nearer, and
/// either when the monster cannot attack its target any more; the old target is
/// the second then.
fn hurt(world: &mut World, by: u32, uid: u32, damage: u32) {
    let damage = damage as f32;
    let Some(&(mut fight)) = world.state::<Fights>().0.get(&uid) else {
        let fight = Fight {
            target: Foe {
                uid: by,
                threat: damage * OPENING,
            },
            second: None,
            next: None,
            busy_until: 0,
        };
        world.state_mut::<Fights>().0.insert(uid, fight);
        return;
    };
    let here = world.monster(uid).map(|m| in_world(m.position));
    let gap = |foe: u32| Some(span(here?, stands(world, foe)?.0));
    let (old, new) = (gap(fight.target.uid), gap(by));
    if by == fight.target.uid {
        fight.target.threat += damage;
    } else if fight.second.is_none_or(|second| second.uid == by) {
        let before = fight.second.map_or(0.0, |second| second.threat);
        let second = Foe {
            uid: by,
            threat: before + damage,
        };
        if old.is_none() || second.threat > fight.target.threat {
            fight.second = Some(fight.target);
            fight.target = second;
        } else {
            fight.second = Some(second);
        }
    } else if new.is_some_and(|new| old.is_none_or(|old| new < old)) {
        fight.second = Some(fight.target);
        fight.target = Foe {
            uid: by,
            threat: 0.0,
        };
    }
    world.state_mut::<Fights>().0.insert(uid, fight);
}

/// The turn of monster `uid` if it fights; false if it does not.
pub(super) fn decide(world: &mut World, uid: u32) -> bool {
    let Some(&fight) = world.state::<Fights>().0.get(&uid) else {
        return false;
    };
    let Some(monster) = world.monster(uid) else {
        return true;
    };
    let (ref_id, moving) = (monster.ref_id, monster.walk.is_some());
    let (here, home) = (in_world(monster.position), in_world(monster.home));
    let far = (span(here, home) - LEASH * HOME_RADIUS).max(0.0);
    let target = stands(world, fight.target.uid);
    let target = target.filter(|(there, _)| span(here, *there) <= CHASE - far);
    let Some((there, walks)) = target else {
        let_go(world, uid);
        return true;
    };
    let now = world.steps();
    if now < fight.busy_until {
        return true;
    }
    let radius = world.refdata().monster(ref_id).map_or(0.0, |m| m.radius);
    let radii = radius + CHARACTER_RADIUS;
    let gap = span(here, there);
    let next = fight.next.or_else(|| choose(world, ref_id, gap - radii));
    let Some(skill) = next else {
        // A monster without an attack stands and takes it.
        halt(world, uid);
        return true;
    };
    let reach = skill.reach + radii;
    let placed = !moving || walks || gap <= PLACE * reach;
    let mut fight = Fight { next, ..fight };
    if gap.trunc() <= reach && placed {
        halt(world, uid);
        combat::strike(world, uid, fight.target.uid, skill);
        let lasts = steps(skill.casting_ms + skill.duration_ms);
        fight.busy_until = now + lasts + world.chance().u64(0..=lasts);
        fight.next = None;
    } else {
        let to = if walks {
            there
        } else {
            short_of(here, there, PLACE * reach)
        };
        run(world, uid, to);
    }
    world.state_mut::<Fights>().0.insert(uid, fight);
    true
}

/// Where character `uid` stands, and whether it walks; `None` if a monster
/// cannot attack it.
fn stands(world: &World, uid: u32) -> Option<(Point, bool)> {
    let player = world
        .player(uid)
        .filter(|_| combat::attackable(world, uid))?;
    Some((in_world(player.character.position), player.walk.is_some()))
}

fn span(a: Point, b: Point) -> f32 {
    (b.x - a.x).hypot(b.z - a.z)
}

/// What a monster of model `ref_id` strikes with next, `gap` from its target's
/// body: drawn by the weights of its attacks, to which one that reaches further
/// adds half of what it reaches beyond.
fn choose(world: &mut World, ref_id: u32, gap: f32) -> Option<AttackSkill> {
    let mut attacks = world.refdata().monster_attacks(ref_id);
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

/// Monster `uid` runs to `to`, where its target is or its place before it. On
/// its way there it goes on as it goes, unless it is nearly there or `to` lies
/// elsewhere by now.
fn run(world: &mut World, uid: u32, to: Point) {
    let monster = world.monster(uid).expect("a monster that fights is there");
    let here = in_world(monster.position);
    if let Some(walk) = monster.walk {
        let left = span(here, walk.to);
        let ways = (walk.to.x - here.x) * (to.x - here.x) + (walk.to.z - here.z) * (to.z - here.z);
        let straight = ways >= TURNED * left * span(here, to);
        if span(walk.to, to) < 1.0 || left > NEARLY_THERE && straight {
            return;
        }
    }
    set_out(world, uid, to, true);
}

/// Monster `uid` stops where it is. If it was on its way, whoever sees it is
/// told where that is (0xB023), right before its blow (14 of 14)
/// [V capture, peer vSRO].
fn halt(world: &mut World, uid: u32) {
    let walking = world.monster_mut(uid).filter(|m| m.walk.is_some());
    let Some(monster) = walking else {
        return;
    };
    monster.walk = None;
    let at = monster.position;
    let stopped = MovementPositionUpdate {
        unique_id: uid,
        region: at.region,
        x: at.x,
        y: at.y,
        z: at.z,
        heading: at.heading,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::MovementPositionUpdate(stopped));
}

/// Monster `uid` fights no more and stands for a while. Its HP stay as they
/// are, and so does who hurt it.
fn let_go(world: &mut World, uid: u32) {
    world.state_mut::<Fights>().0.remove(&uid);
    halt(world, uid);
    let until = world.steps() + world.chance().u64(REST_STEPS);
    if let Some(monster) = world.monster_mut(uid) {
        monster.rest_until = until;
    }
}
