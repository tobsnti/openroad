//! A monster that was hurt fights back: it runs after its target, strikes when
//! that is in reach, does nothing for a while, and begins again. It takes its
//! turns with the calm ones ([`super::think`]); a fight is only what it has to
//! remember between them.
//!
//! The rules are the original server's as OpenVSRO rebuilt them
//! [F OpenVSRO, e404152d5]; the captures show the run, the frames and the
//! pauses (47 blows) [V capture, peer vSRO], but neither a change of target nor
//! how far a monster follows. Not modelled yet: that a monster which gets no
//! blow in takes the next one who hits it, and that the others near join in
//! when a party attacks.
//!
//! Several monsters do not stand in one spot: around each target there are
//! eight places, and each of them runs for one of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use packets::agent::prelude::MovementPositionUpdate;
use packets::Packet;

use super::set_out;
use super::wander::HOME_RADIUS;
use crate::features::combat::api as combat;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::{steps, STEPS_PER_SECOND};
use crate::walk::{heading, in_world, short_of, Point};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Fights>();
    r.on_hurt(hurt);
    r.on_kill(|world, _, uid| world.state_mut::<Fights>().set(uid, None));
}

/// The monsters in a fight.
#[derive(Default)]
struct Fights {
    /// By the monster's uid.
    of: BTreeMap<u32, Fight>,
    /// Each with its target, the target first.
    after: BTreeSet<(u32, u32)>,
}

impl Fights {
    /// Monster `uid` fights like this from now on, or no more.
    fn set(&mut self, uid: u32, fight: Option<Fight>) {
        let before = match fight {
            Some(fight) => self.of.insert(uid, fight),
            None => self.of.remove(&uid),
        };
        if let Some(before) = before {
            self.after.remove(&(before.target.uid, uid));
        }
        if let Some(fight) = fight {
            self.after.insert((fight.target.uid, uid));
        }
    }

    /// The place around its target that monster `uid` goes for, standing on
    /// `side` of it: the one on that side, or the nearest that no other monster
    /// has. If all are taken, two share one.
    fn place(&self, uid: u32, target: u32, side: u16) -> u16 {
        let all = self.after.range((target, 0)..=(target, u32::MAX));
        let others = all.filter(|(_, other)| *other != uid);
        let taken: Vec<u16> = others.filter_map(|(_, of)| self.of[of].place).collect();
        let near = [0, 1, 7, 2, 6, 3, 5, 4].map(|turn| (side + turn) % PLACES);
        let free = near.into_iter().find(|place| !taken.contains(place));
        free.unwrap_or(side)
    }
}

#[derive(Clone, Copy)]
struct Fight {
    target: Foe,
    /// Its place around the target ([`around`]).
    place: Option<u16>,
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

/// The places around a target, 45 degrees apart.
const PLACES: u16 = 8;

/// How far they are from the target that stands: at this part of the monster's
/// reach.
const CLOSE: f32 = 0.8;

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
    let Some(&(mut fight)) = world.state::<Fights>().of.get(&uid) else {
        let fight = Fight {
            target: Foe {
                uid: by,
                threat: damage * OPENING,
            },
            place: None,
            second: None,
            next: None,
            busy_until: 0,
        };
        world.state_mut::<Fights>().set(uid, Some(fight));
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
    world.state_mut::<Fights>().set(uid, Some(fight));
}

/// The turn of monster `uid` if it fights; false if it does not.
pub(super) fn decide(world: &mut World, uid: u32) -> bool {
    let Some(&fight) = world.state::<Fights>().of.get(&uid) else {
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
    let side = heading(there, here) / (1 << 13);
    let place = world.state::<Fights>().place(uid, fight.target.uid, side);
    let mut fight = Fight {
        next,
        place: Some(place),
        ..fight
    };
    // On its way to its place, it goes on to it, unless the target walks.
    if gap.trunc() <= reach && (walks || !moving) {
        halt(world, uid);
        combat::strike(world, uid, fight.target.uid, skill);
        let lasts = steps(skill.casting_ms + skill.duration_ms);
        fight.busy_until = now + lasts + world.chance().u64(0..=lasts);
        fight.next = None;
    } else {
        let at = around(there, place, CLOSE * reach);
        let to = if walks {
            short_of(here, at, span(here, at) - gap)
        } else {
            at
        };
        run(world, uid, to);
    }
    world.state_mut::<Fights>().set(uid, Some(fight));
    true
}

/// Place `place` around a target at `there`, `away` from it. The first is at 22.5
/// degrees, so each lies in the middle of its side.
fn around(there: Point, place: u16, away: f32) -> Point {
    let (sin, cos) = ((f32::from(place) + 0.5) / f32::from(PLACES) * TAU).sin_cos();
    Point {
        x: there.x + away * cos,
        y: there.y,
        z: there.z + away * sin,
    }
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

/// Monster `uid` runs to `to`, its place or, behind a target that walks, as far
/// in that direction as the target is away. On its way there it goes on as it
/// goes, unless it is nearly there or `to` lies elsewhere by now.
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
    world.state_mut::<Fights>().set(uid, None);
    halt(world, uid);
    let until = world.steps() + world.chance().u64(REST_STEPS);
    if let Some(monster) = world.monster_mut(uid) {
        monster.rest_until = until;
    }
}
