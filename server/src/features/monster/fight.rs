//! A monster that was hurt fights back, and one that attacks of itself goes for
//! whom it sees. It runs after its target, strikes when that is in reach, does
//! nothing for a while, and begins again. It takes its turns with the calm ones
//! ([`super::think`]); a fight is only what it has to remember between them.
//!
//! The rules are the original server's as OpenVSRO rebuilt them
//! [F OpenVSRO, e404152d5]; the captures show the run, the frames and the
//! pauses (47 blows) [V capture, peer vSRO], but neither a change of target nor
//! how far a monster follows. Not modelled yet: that a monster which gets no
//! blow in takes the next one who hits it.
//!
//! Several monsters do not stand in one spot: around each target there are
//! eight places, and each of them runs for one of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::TAU;

use packets::agent::prelude::MovementPositionUpdate;
use packets::Packet;

use super::{characters_in, set_out};
use crate::features::combat::api as combat;
use crate::monster::rest;
use crate::nest::Tactics;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::sight;
use crate::tick::{steps, AI_STEPS};
use crate::walk::{distance, heading, in_world, short_of, span, Point};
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

impl Fight {
    /// One that begins, with `uid`.
    fn with(uid: u32, threat: f32) -> Fight {
        Fight {
            target: Foe { uid, threat },
            place: None,
            second: None,
            next: None,
            busy_until: 0,
        }
    }
}

/// A character the monster fights, and how much he hurt it.
#[derive(Clone, Copy)]
struct Foe {
    uid: u32,
    threat: f32,
}

/// What the hit that opens a fight counts more than its damage.
const OPENING: f32 = 1.15;

/// How many home radii a monster goes from its place before its chase shrinks by
/// every unit more.
const LEASH: f32 = 1.5;

/// A monster that attacks of itself looks around at every fourth of its turns,
/// every 1.2 s; the original's do every 1.0 to 1.5 s.
const LOOKS: u64 = 4;

/// No monster more goes for a character of itself when so many are after it.
const MOST: usize = 6;

/// So many monsters at most join in when a party attacks another.
const JOINING: usize = 10;

/// How near the monster a member of the party counts for that.
const HUNTING: f32 = 1000.0;

/// The places around a target, 45 degrees apart.
const PLACES: u16 = 8;

/// How far they are from the target that stands: at this part of the monster's
/// reach.
const CLOSE: f32 = 0.8;

/// A monster on its way chooses a new one when no more than this is left of it.
const NEARLY_THERE: f32 = 30.0;

/// Or when the way to its target has turned by 5 degrees: their cosine.
const TURNED: f32 = 0.996_194_7;

/// Character `by` took `damage` off monster `uid`. The hit that opens its fight
/// counts more, and others join in ([`called`]), each half as much as the one
/// before.
fn hurt(world: &mut World, by: u32, uid: u32, damage: u32) {
    let threat = damage as f32;
    if world.state::<Fights>().of.contains_key(&uid) {
        return threaten(world, by, uid, threat);
    }
    let mut halved = threat;
    for other in called(world, by, uid) {
        threaten(world, by, other, halved.max(1.0));
        halved = (halved / 2.0).trunc();
    }
    threaten(world, by, uid, threat * OPENING);
}

/// Who joins in when character `by` opens the fight of monster `uid`, passive
/// ones too: where he does not hunt alone ([`World::hunters`]), as many of the
/// [`JOINING`] nearest monsters that it sees as living hunters are near it,
/// himself counted.
fn called(world: &World, by: u32, uid: u32) -> Vec<u32> {
    let hunters = world.hunters(by);
    let monster = world.monster(uid).zip(world.player(by));
    let Some((monster, player)) = monster.filter(|_| hunters.len() > 1) else {
        return Vec::new();
    };
    let data = monster.data;
    let far = match i16::from(data.level) - i16::from(player.character.level) {
        4.. => 1.4,
        1..=3 => 1.2,
        -3..=0 => 1.0,
        -6..=-4 => 0.8,
        _ => 0.6,
    };
    let sight = far * (monster.tactics.sight + data.radius);
    let here = in_world(monster.position);
    let regions = sight::within(monster.position.region, 1);
    let others = regions.flat_map(|region| world.placed_in(region));
    let others = others.filter(|other| **other != uid);
    let gaps = others.filter_map(|other| {
        let other_at = in_world(world.monster(*other).filter(|m| m.hp > 0)?.position);
        Some((span(here, other_at), *other))
    });
    let mut near: Vec<(f32, u32)> = gaps.filter(|(gap, _)| *gap <= sight).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hunters = hunters.iter().filter_map(|hunter| world.player(*hunter));
    let hunters = hunters.filter(|hunter| {
        !hunter.dead && distance(hunter.character.position, monster.position) <= HUNTING
    });
    let joining = near.into_iter().take(hunters.count().min(JOINING));
    joining.map(|(_, other)| other).collect()
}

/// Character `by` threatens monster `uid` with `threat`. The first to do so is
/// its target, the next one its second, and nobody else counts. The second
/// becomes the target when he threatens it more, a third when he stands nearer,
/// and either when the monster cannot attack its target any more; the old target
/// is the second then.
fn threaten(world: &mut World, by: u32, uid: u32, threat: f32) {
    let Some(&(mut fight)) = world.state::<Fights>().of.get(&uid) else {
        let fight = Fight::with(by, threat);
        world.state_mut::<Fights>().set(uid, Some(fight));
        return;
    };
    let here = world.monster(uid).map(|m| in_world(m.position));
    let gap = |foe: u32| Some(span(here?, stands(world, foe)?.0));
    let (old, new) = (gap(fight.target.uid), gap(by));
    if by == fight.target.uid {
        fight.target.threat += threat;
    } else if fight.second.is_none_or(|second| second.uid == by) {
        let before = fight.second.map_or(0.0, |second| second.threat);
        let second = Foe {
            uid: by,
            threat: before + threat,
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

/// The turn of monster `uid` if it attacks of itself and sees somebody whom it
/// can attack: it goes for the nearest. False if it stays calm.
pub(super) fn seek(world: &mut World, uid: u32, characters: &[(u16, u32)]) -> bool {
    let now = world.steps();
    let looks = (now / AI_STEPS + u64::from(uid)) % LOOKS == 0;
    let monster = world.monster(uid).filter(|_| looks);
    let Some(monster) = monster.filter(|m| m.hp > 0 && m.new_until <= now) else {
        return false;
    };
    let tactics = monster.tactics;
    if !tactics.aggressive {
        return false;
    }
    let sight = tactics.sight + monster.data.radius;
    let (here, home) = (in_world(monster.position), in_world(monster.home));
    // On its run home it only looks around once it has run as far as it sees.
    let way = monster.walk.filter(|_| monster.running);
    if way.is_some_and(|way| span(way.from, here) < sight) {
        return false;
    }
    let sight = sight.min(leash(here, home, tactics));
    let near = sight::within(monster.position.region, 1);
    let near = near.flat_map(|region| characters_in(characters, region));
    let gaps = near.filter_map(|foe| Some((span(here, stands(world, foe)?.0), foe)));
    let seen = gaps.filter(|(gap, _)| *gap <= sight);
    let Some((_, foe)) = seen.min_by(|a, b| a.0.total_cmp(&b.0)) else {
        return false;
    };
    let fights = world.state_mut::<Fights>();
    let after = fights.after.range((foe, 0)..=(foe, u32::MAX));
    if after.count() >= MOST {
        return false;
    }
    fights.set(uid, Some(Fight::with(foe, 0.0)));
    decide(world, uid)
}

/// The turn of monster `uid` if it fights; false if it does not.
pub(super) fn decide(world: &mut World, uid: u32) -> bool {
    let Some(&fight) = world.state::<Fights>().of.get(&uid) else {
        return false;
    };
    let Some(monster) = world.monster(uid) else {
        return true;
    };
    let moving = monster.walk.is_some();
    let radii = monster.data.radius + combat::CHARACTER_RADIUS;
    let (here, home) = (in_world(monster.position), in_world(monster.home));
    let leash = leash(here, home, monster.tactics);
    let target = stands(world, fight.target.uid);
    let target = target.filter(|(there, _)| span(here, *there) <= leash);
    let Some((there, walks)) = target else {
        let_go(world, uid);
        return true;
    };
    let now = world.steps();
    if now < fight.busy_until {
        return true;
    }
    let gap = span(here, there);
    let next = fight.next.or_else(|| choose(world, uid, gap - radii));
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
        let lasts = steps(skill.cast.lasts_ms());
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

/// How far away the target of a monster at `here` may be: its chase, less what
/// it is beyond [`LEASH`] home radii from its place.
fn leash(here: Point, home: Point, tactics: Tactics) -> f32 {
    tactics.chase - (span(here, home) - LEASH * tactics.home_radius).max(0.0)
}

/// Where character `uid` stands, and whether it walks; `None` if a monster
/// cannot attack it.
fn stands(world: &World, uid: u32) -> Option<(Point, bool)> {
    let player = world
        .player(uid)
        .filter(|_| combat::attackable(world, uid))?;
    Some((in_world(player.character.position), player.walk.is_some()))
}

/// What monster `uid` strikes with next, `gap` from its target's body: drawn by
/// the weights of its attacks, to which one that reaches further adds half of
/// what it reaches beyond.
fn choose(world: &mut World, uid: u32, gap: f32) -> Option<AttackSkill> {
    let monster = world.monster(uid)?;
    let class = monster.data.rarity & 0xf;
    let mut attacks = world.refdata().monster_attacks(monster.ref_id, class);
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
    let until = world.steps() + rest(world.chance());
    if let Some(monster) = world.monster_mut(uid) {
        monster.rest_until = until;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::testing::fight::{lair, MANGNYANG};
    use crate::features::testing::{empty_shard, row};

    /// An attack with `'mscc'` 18, as five monsters of the user's data have one,
    /// is for champions and giants alone.
    #[test]
    fn some_attacks_are_for_champions_and_giants_alone() {
        let mut refdata = lair(MANGNYANG, "0");
        let kind = [(1, "161"), (8, "2"), (21, "10"), (66, "100")];
        let params = ["6386804", "5", "100", "17", "19", "100", "1836278627", "18"];
        let params: Vec<_> = (69..).zip(params).collect();
        let second = row(119, &[&kind[..], &params[..]].concat());
        refdata.add_skills(&second).unwrap();
        let mut world = empty_shard(refdata, |_| {}, vec![]);
        let mob = world.monsters().next().unwrap().0;
        let mut strikes = |rarity| {
            world.monster_mut(mob).unwrap().data.rarity = rarity;
            let drawn = (0..100).filter_map(|_| choose(&mut world, mob, 0.0));
            BTreeSet::from_iter(drawn.map(|attack| attack.cast.skill))
        };
        assert_eq!(strikes(0), BTreeSet::from([160]));
        for special in [1, 4, 0x11] {
            assert_eq!(strikes(special), BTreeSet::from([160, 161]));
        }
    }
}
