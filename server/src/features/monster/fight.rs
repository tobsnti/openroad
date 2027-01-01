//! A monster that was hurt fights back, and one that attacks of itself goes for
//! whom it sees. It runs after its target, strikes when that is in reach, does
//! nothing for a while, and begins again. After five seconds without a blow it
//! only walks after a target that is far ahead, and after a while more it turns
//! to the next one who hits it. It takes its turns with the calm ones
//! ([`super::think`]); a fight is only what it has to remember between them.
//!
//! The rules are the original server's as OpenVSRO rebuilt them
//! [F OpenVSRO, e404152d5]; the captures show the run, the frames and the
//! pauses (47 blows) [V capture, peer vSRO], but neither a change of target nor
//! how far and how fast a monster follows.
//!
//! Several monsters do not stand in one spot: around each target there are
//! eight places, and each of them runs for one of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::TAU;

use packets::agent::job::Job;
use packets::region::is_dungeon;
use sro_textdata::characterdata::GuardKind;

use super::{characters_in, detour, raid, set_out, special, ASIDE};
use crate::features::combat::api as combat;
use crate::monster::{rest, Guard, Monster};
use crate::nest::Tactics;
use crate::outfit::is_robbed_by;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::sight::{self, Square};
use crate::store::Position;
use crate::tick::{steps, AI_STEPS, STEPS_PER_SECOND};
use crate::walk::{distance, heading, in_world, on_one_floor, short_of, span, Point};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Fights>();
    r.on_hurt(hurt);
    r.on_heal(healed);
    r.on_calm(calmed);
    r.on_kill(|world, _, uid| end(world, uid));
}

/// The monsters in a fight.
#[derive(Default)]
struct Fights {
    /// By the monster's uid.
    of: BTreeMap<u32, Fight>,
    /// Each with its target, the target first.
    after: BTreeSet<(u32, u32)>,
    /// The last blow of each, which outlasts the fight.
    blows: BTreeMap<u32, Blow>,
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

    /// The monsters whose target is `uid`.
    fn hunting(&self, uid: u32) -> impl Iterator<Item = u32> + '_ {
        let all = self.after.range((uid, 0)..=(uid, u32::MAX));
        all.map(|(_, monster)| *monster)
    }

    /// The place around its target that monster `uid` goes for, standing on
    /// `side` of it: the one on that side, or the nearest that no other monster
    /// has. If all are taken, two share one.
    fn place(&self, uid: u32, target: u32, side: u16) -> u16 {
        let others = self.hunting(target).filter(|other| *other != uid);
        let taken: Vec<u16> = others.filter_map(|of| self.of[&of].place).collect();
        let near = [0, 1, 7, 2, 6, 3, 5, 4].map(|turn| (side + turn) % PLACES);
        let free = near.into_iter().find(|place| !taken.contains(place));
        free.unwrap_or(side)
    }
}

#[derive(Clone, Copy)]
struct Blow {
    /// The step until which the monster does nothing after it.
    over: u64,
    /// Whether it goes ahead, and so on without its target.
    ahead: bool,
}

#[derive(Clone, Copy)]
struct Fight {
    target: Foe,
    /// Its place around the target ([`around`]).
    place: Option<u16>,
    /// Who may take the target's place ([`threaten`]).
    second: Option<Foe>,
    /// What it strikes with next, once it has chosen.
    next: Option<AttackSkill>,
    /// Twice this many steps without a blow, and it turns to the next who hits it
    /// ([`patience`]); 0 before it has chosen its first blow.
    patience: u64,
    /// The step of the last blow between the two, or when it got this target.
    since: u64,
    /// Whether it runs after its target, or walks.
    runs: bool,
}

impl Fight {
    /// One that begins at step `since`, with `uid`.
    fn with(uid: u32, threat: f32, since: u64) -> Fight {
        Fight {
            target: Foe { uid, threat },
            place: None,
            second: None,
            next: None,
            patience: 0,
            since,
            runs: true,
        }
    }
}

/// A character, a pet or another monster that the monster fights ([`combat::exposed`]), and how
/// much he hurt it.
#[derive(Clone, Copy)]
struct Foe {
    uid: u32,
    threat: f32,
}

/// What the hit that opens a fight counts more than its damage.
const OPENING: f32 = 1.15;

/// How much nearer than its target another of an owner and its pets is that a robber goes
/// for instead.
const NEARER: f32 = 15.0;

/// How many home radii a monster goes from its place before its chase shrinks by
/// every unit more.
const LEASH: f32 = 1.5;

/// A monster that attacks of itself looks around at every fourth of its turns,
/// every 1.2 s; the original's do every 1.0 to 1.5 s.
const LOOKS: u64 = 4;

/// So long after the last blow between the two, a monster runs on only after a
/// target nearer than [`near`], and walks after one farther away
/// [F OpenVSRO, e404152d5].
const TIRES: u64 = 5 * STEPS_PER_SECOND;

/// It looks how near that is at every fifth of its turns, every 1.5 s.
const PACES: u64 = 5;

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

/// The character or pet `by` took `damage` off monster `uid`. The hit that opens its
/// fight counts more, and others join in ([`called`]), each half as much as the one
/// before. A mercenary's hits stir nothing: it is no foe of a monster.
fn hurt(world: &mut World, by: u32, uid: u32, damage: u32) {
    if world.is_mercenary(by) {
        return;
    }
    let (threat, now) = (damage as f32, world.steps());
    if let Some(fight) = world.state_mut::<Fights>().of.get_mut(&uid) {
        if fight.target.uid == by {
            fight.since = now;
        }
        return threaten(world, by, uid, threat);
    }
    let mut halved = threat;
    for other in called(world, by, uid) {
        threaten(world, by, other, halved.max(1.0));
        halved = (halved / 2.0).trunc();
    }
    threaten(world, by, uid, threat * OPENING);
}

/// Character `by` healed `uid` by `hp`: every monster that hunts `uid` is
/// threatened by the healer with half of that, what `uid` lacked or not
/// [F OpenVSRO, e404152d5].
fn healed(world: &mut World, by: u32, uid: u32, hp: u32) {
    let hunting: Vec<u32> = world.state::<Fights>().hunting(uid).collect();
    for monster in hunting {
        threaten(world, by, monster, (hp / 2) as f32);
    }
}

/// Character `by` threatens monster `uid` by so much `less`. That one fights nobody any more
/// once its target does not threaten it, and else turns to its second only when that hits it
/// again ([`threaten`]) [F OpenVSRO, e404152d5].
fn calmed(world: &mut World, by: u32, uid: u32, less: u32) {
    let Some(fight) = world.state_mut::<Fights>().of.get_mut(&uid) else {
        return;
    };
    let foes = [Some(&mut fight.target), fight.second.as_mut()];
    let Some(foe) = foes.into_iter().flatten().find(|foe| foe.uid == by) else {
        return;
    };
    foe.threat = (foe.threat - less as f32).max(0.0);
    if fight.target.uid == by && fight.target.threat == 0.0 {
        let_go(world, uid);
    }
}

/// Who joins in when character `by`, or its pet, opens the fight of monster `uid`,
/// passive ones too: where he does not hunt alone ([`World::hunters`]), as many of the
/// [`JOINING`] nearest monsters that it sees as living hunters are near it,
/// himself counted.
fn called(world: &World, by: u32, uid: u32) -> Vec<u32> {
    let by = world.master(by);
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
    let squares = sight::around(monster.position, sight);
    let others = squares.flat_map(|square| world.placed_in(square));
    let others = others.filter(|other| **other != uid);
    let gaps = others.filter_map(|other| {
        let at = world.monster(*other).filter(|m| m.hp > 0)?.position;
        on_one_floor(at, monster.position).then_some((span(here, in_world(at)), *other))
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

/// The character or pet `by` threatens monster `uid` with `threat`. The first to do so is
/// its target, the next one its second, and nobody else counts. The second becomes the
/// target when he threatens it more, or when there was no blow between the monster and its
/// target for twice its [`patience`], and so at once before it has chosen its first; a third
/// does when he stands nearer, and either when the monster cannot attack its target any more.
/// The old target is the second then [F OpenVSRO, e404152d5].
fn threaten(world: &mut World, by: u32, uid: u32, threat: f32) {
    let now = world.steps();
    let Some(&(mut fight)) = world.state::<Fights>().of.get(&uid) else {
        let fight = Fight::with(by, threat, now);
        world.state_mut::<Fights>().set(uid, Some(fight));
        return;
    };
    let here = world.monster(uid).map(|m| m.position);
    let gap = |foe: u32| Some(distance(here?, combat::exposed(world, uid, foe)?.0));
    let target = fight.target.uid;
    let (old, new) = (gap(target), gap(by));
    if by == target {
        fight.target.threat += threat;
    } else if fight.second.is_none_or(|second| second.uid == by) {
        let before = fight.second.map_or(0.0, |second| second.threat);
        let second = Foe {
            uid: by,
            threat: before + threat,
        };
        let idle = now >= fight.since + 2 * fight.patience;
        if old.is_none() || idle || second.threat > fight.target.threat {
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
    if fight.target.uid != target {
        fight.since = now;
    }
    world.state_mut::<Fights>().set(uid, Some(fight));
}

/// The delay of `skill` in steps, and a lot of up to a fifth of it more (0.5 s at least, 2 s at
/// most) [F OpenVSRO, e404152d5].
fn patience(world: &mut World, skill: &AttackSkill) -> u64 {
    let delay = skill.cast.reuse_ms;
    steps(delay) + world.chance().u64(0..=steps((delay / 5).clamp(500, 2000)))
}

/// Monster `uid` fights no more.
pub(super) fn end(world: &mut World, uid: u32) {
    let fights = world.state_mut::<Fights>();
    fights.set(uid, None);
    fights.blows.remove(&uid);
}

/// Whether monster `uid` fights.
pub(super) fn fights(world: &World, uid: u32) -> bool {
    world.state::<Fights>().of.contains_key(&uid)
}

/// Whom the calm `monster` with `uid` goes for: the nearest of those, a pet as well as
/// its owner [F OpenVSRO, e404152d5], whom it sees and can attack, if it attacks of
/// itself, looks around at this turn and fewer than [`MOST`] are after that one, which a
/// relentless one does not mind. A buff may hide both from it while it looks
/// ([`Boosts::unseen_by`]). A robber looks at each turn for its prey alone ([`preys`]),
/// however many are after that. Any that is confused goes for the nearest monster
/// ([`combat::confused`]).
///
/// [`Boosts::unseen_by`]: crate::boosts::Boosts::unseen_by
pub(super) fn sees(
    world: &World,
    uid: u32,
    monster: &Monster,
    characters: &[(Square, u32)],
) -> Option<u32> {
    let (now, side) = (world.steps(), monster.data.side);
    let looks = side.is_some() || (now / AI_STEPS + u64::from(uid)) % LOOKS == 0;
    let (tactics, confused) = (monster.tactics, combat::confused(world, uid).is_some());
    let goes = tactics.aggressive || confused;
    if !looks || !goes || monster.hp == 0 || monster.new_until > now {
        return None;
    }
    if world.in_match(uid) == Some(false) {
        return None;
    }
    let sight = tactics.sight + monster.data.radius;
    let (here, home) = (in_world(monster.position), in_world(monster.home));
    // On its run home it only looks around once it has run as far as it sees.
    let way = monster.walk.filter(|_| monster.running);
    if way.is_some_and(|way| span(way.from, here) < sight) {
        return None;
    }
    let sight = sight.min(leash(here, home, tactics));
    let near = sight::around(monster.position, sight);
    let near: Vec<u32> = if confused {
        let placed = near.flat_map(|square| world.placed_in(square)).copied();
        let is_monster = |uid| world.monster(uid).is_some_and(|m| m.structure.is_none());
        let others = placed.filter(|other| *other != uid && is_monster(*other));
        others.collect()
    } else if monster.guard.is_some() {
        // No pet and no flag, but whatever else a guild has posted [F OpenVSRO, e404152d5].
        let fights = |its: Guard| its.kind != GuardKind::Flag;
        let is_posted = |uid: &u32| {
            let its = world.monster(*uid).and_then(|its| its.guard);
            its.is_some_and(fights)
        };
        let both = near.flat_map(|square| {
            let players = characters_in(characters, square);
            let players = players.filter(|uid| world.player(*uid).is_some());
            let posted = world.placed_in(square).iter().copied();
            players.chain(posted.filter(is_posted))
        });
        both.collect()
    } else {
        let characters = near.flat_map(|square| characters_in(characters, square));
        characters.collect()
    };
    let gaps = near.into_iter().filter_map(|foe| {
        let at = combat::exposed(world, uid, foe)?.0;
        on_one_floor(at, monster.position).then_some((span(here, in_world(at)), foe))
    });
    let hidden = |foe: u32| {
        let owner = world.companion(foe).map_or(foe, |pet| pet.owner);
        let boosts = world.boosts(owner);
        boosts.unseen_by(monster.data.rarity, monster.data.level)
    };
    let wanted = |foe: u32| confused || side.is_none_or(|side| preys(world, side, foe));
    let seen = gaps.filter(|(gap, foe)| *gap <= sight && wanted(*foe) && !hidden(*foe));
    let (_, foe) = seen.min_by(|a, b| a.0.total_cmp(&b.0))?;
    let hunting = world.state::<Fights>().hunting(foe).count();
    (hunting < MOST || side.is_some() || tactics.relentless || confused).then_some(foe)
}

/// Whether a robber on the side of `side` goes for the character or pet `foe` of itself
/// ([`is_robbed_by`]).
fn preys(world: &World, side: Job, foe: u32) -> bool {
    let owner = world.player(world.master(foe));
    owner.is_some_and(|owner| is_robbed_by(world.refdata(), &owner.character, side))
}

/// Whom the robber `by` at `here` goes for that is after `foe`: another of an owner and its pets,
/// if that is [`NEARER`] or `foe` cannot be struck [F OpenVSRO, e404152d5].
pub(super) fn nearer(world: &World, by: u32, here: Position, foe: u32) -> u32 {
    let gap = |uid: u32| Some(distance(here, combat::exposed(world, by, uid)?.0));
    let owner = world.master(foe);
    let pets = world.companions_of(owner).map(|(pet, _)| pet);
    let pets = pets.filter(|pet| !world.is_mercenary(*pet));
    let all = std::iter::once(owner).chain(pets);
    let gaps = all.filter_map(|uid| Some((gap(uid)?, uid)));
    let nearest = gaps.min_by(|a, b| a.0.total_cmp(&b.0));
    let other = nearest.filter(|(near, _)| gap(foe).is_none_or(|gap| gap - near >= NEARER));
    other.map_or(foe, |(_, uid)| uid)
}

/// Whom monster `uid` fights.
pub(super) fn foe(world: &World, uid: u32) -> Option<u32> {
    let fight = world.state::<Fights>().of.get(&uid);
    fight.map(|fight| fight.target.uid)
}

/// The monsters that fight whom monster `uid` fights, it among them.
pub(super) fn squad(world: &World, uid: u32) -> Vec<u32> {
    let fights = world.state::<Fights>();
    let foe = fights.of.get(&uid).map(|fight| fight.target.uid);
    foe.map_or_else(|| vec![uid], |foe| fights.hunting(foe).collect())
}

/// Monster `uid` goes for the character or pet `foe` of itself.
pub(super) fn open(world: &mut World, uid: u32, foe: u32) {
    let fight = Fight::with(foe, 0.0, world.steps());
    world.state_mut::<Fights>().set(uid, Some(fight));
    decide(world, uid);
}

/// The turn of monster `uid`, which fights. Until its last blow is over it does nothing but let
/// go of a target that it can fight no more, or of a character or a pet if it was confused since
/// that blow. Not even that while the blow goes ahead [F OpenVSRO, e404152d5].
pub(super) fn decide(world: &mut World, uid: u32) {
    let fight = world.state::<Fights>().of.get(&uid).copied();
    let Some((mut fight, monster)) = fight.zip(world.monster(uid)) else {
        return;
    };
    let now = world.steps();
    let last = world.state::<Fights>().blows.get(&uid).copied();
    let last = last.filter(|blow| now < blow.over);
    if last.is_some_and(|blow| blow.ahead) {
        return;
    }
    let confused = combat::confused(world, uid);
    let before = confused.is_some_and(|(since, _)| since >= fight.since);
    if before && world.monster(fight.target.uid).is_none() {
        return let_go(world, uid);
    }
    if monster.data.side.is_some() {
        fight.target.uid = nearer(world, uid, monster.position, fight.target.uid);
    }
    let (moving, pace, position) = (monster.walk.is_some(), monster.pace, monster.position);
    let relentless = monster.tactics.relentless;
    let radii = monster.data.radius + combat::radius(world, fight.target.uid);
    let (here, home) = (in_world(position), in_world(monster.home));
    // Another world is farther than any leash.
    let leash = if relentless {
        f32::MAX
    } else {
        leash(here, home, monster.tactics)
    };
    let target = combat::exposed(world, uid, fight.target.uid);
    let target = target.filter(|_| world.in_match(uid) != Some(false));
    let target = target.filter(|(at, _)| distance(position, *at) <= leash);
    let target = target.filter(|(at, _)| gets_to(world, position, *at));
    let Some((target, walks)) = target else {
        return let_go(world, uid);
    };
    if last.is_some() {
        return;
    }
    let there = in_world(target);
    let level = on_one_floor(target, position);
    let gap = span(here, there);
    if fight.next.is_none() {
        fight.next = special::choose(world, uid, gap - radii);
        fight.patience = fight.next.map_or(0, |skill| patience(world, &skill));
    }
    let Some(skill) = fight.next else {
        // A monster without an attack stands and takes it.
        return world.halt_monster(uid);
    };
    let reach = skill.reach + radii;
    let second = fight.second.filter(|second| {
        let at = combat::exposed(world, uid, second.uid);
        relentless && gap > reach && at.is_some_and(|(at, _)| distance(position, at) <= reach)
    });
    if let Some(second) = second {
        fight.target.uid = second.uid;
        (fight.second, fight.since) = (None, now);
        world.state_mut::<Fights>().set(uid, Some(fight));
        return decide(world, uid);
    }
    let side = heading(there, here) / (1 << 13);
    let place = world.state::<Fights>().place(uid, fight.target.uid, side);
    fight.place = Some(place);
    let looks = (now / AI_STEPS + u64::from(uid)).is_multiple_of(PACES);
    if looks && now >= fight.since + TIRES {
        fight.runs = gap < near(position.region, walks);
    }
    // On its way to its place, it goes on to it, unless the target walks.
    let reaches = gap.trunc() <= reach && level && (walks || !moving);
    if skill.is_for_itself() || reaches {
        world.halt_monster(uid);
        if skill.is_for_itself() || skill.helps {
            special::cast(world, uid, &skill, None);
        } else {
            combat::strike(world, uid, fight.target.uid, skill);
        }
        if !fights(world, uid) {
            // It died of its own blow.
            return;
        }
        raid::struck(world, uid);
        let blow = Blow {
            over: now + combat::pause(world, &skill, pace),
            ahead: skill.ahead,
        };
        world.state_mut::<Fights>().blows.insert(uid, blow);
        fight.since = now;
        fight.next = None;
    } else {
        let at = around(world, target, place, CLOSE * reach);
        let to = if walks {
            short_of(here, at, span(here, at) - gap)
        } else {
            at
        };
        follow(world, uid, to, at, fight.runs);
    }
    world.state_mut::<Fights>().set(uid, Some(fight));
}

/// Whether `to` is on the floor of `from`, or the straight way leads there, as on a ramp.
/// The stairs are too far away to look for them at each turn: in the Donwhang cave the way
/// between two nests above each other is 3,833 units long at least.
fn gets_to(world: &World, from: Position, to: Position) -> bool {
    let end = |y| Position { y, ..to };
    let way = || world.refdata().ground.way(from, in_world(to));
    on_one_floor(from, to) || way().is_ok_and(|y| on_one_floor(end(y), to))
}

/// Place `place` around a target at `there`, `away` from it. The first is at 22.5
/// degrees, so each lies in the middle of its side. If there is a wall on the way
/// from the target, the place is before that. The original draws one without
/// ground towards the target [F OpenVSRO, e404152d5].
fn around(world: &World, there: Position, place: u16, away: f32) -> Point {
    let angle = (f32::from(place) + 0.5) / f32::from(PLACES) * TAU;
    let (Ok(place) | Err(place)) = world.refdata().ground.beside(there, angle, away);
    in_world(place)
}

/// How far away the target of a monster at `here` may be: its chase, less what
/// it is beyond [`LEASH`] home radii from its place.
fn leash(here: Point, home: Point, tactics: Tactics) -> f32 {
    tactics.chase - (span(here, home) - LEASH * tactics.home_radius).max(0.0)
}

/// How near a target is that a monster in `region` keeps running after, if the
/// target `walks` or stands [F OpenVSRO, e404152d5].
fn near(region: u16, walks: bool) -> f32 {
    match (is_dungeon(region), walks) {
        (false, true) => 100.0,
        (false, false) => 150.0,
        (true, true) => 200.0,
        (true, false) => 250.0,
    }
}

/// Monster `uid` runs or walks to `to`, its `place` or, behind a target that walks,
/// as far in that direction as the target is away. On its way there it goes on
/// as it goes, unless it is nearly there or `to` lies elsewhere by now. If a wall
/// is in the way it goes around it ([`detour`]), 20 units in one go unless the way
/// gets free.
fn follow(world: &mut World, uid: u32, to: Point, place: Point, running: bool) {
    let next = detour(world, uid, to, place);
    let monster = world.monster(uid).expect("a monster that fights is there");
    let here = in_world(monster.position);
    if let Some(walk) = monster.walk.filter(|_| monster.running == running) {
        let left = span(here, walk.to);
        let ways = (walk.to.x - here.x) * (to.x - here.x) + (walk.to.z - here.z) * (to.z - here.z);
        let straight = ways >= TURNED * left * span(here, to);
        let goes_on = if next == to {
            left > NEARLY_THERE && straight
        } else {
            left <= ASIDE
        };
        if span(walk.to, next) < 1.0 || goes_on {
            return;
        }
    }
    set_out(world, uid, next, running);
}

/// Monster `uid` fights no more and stands for a while. Its HP stay as they
/// are, and so does who hurt it.
fn let_go(world: &mut World, uid: u32) {
    world.state_mut::<Fights>().set(uid, None);
    world.halt_monster(uid);
    let until = world.steps() + rest(world.chance());
    if let Some(monster) = world.monster_mut(uid) {
        monster.rest_until = until;
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::*;
    use crate::features::testing::fight::{lair, MANGNYANG};
    use crate::features::testing::{character, empty_shard, row, REGION};
    use crate::ground::Ground;
    use crate::refdata::RefData;
    use crate::walk::in_region;

    /// Around a target 10 units south of a wall, the four places on that side lie
    /// before the wall and the others 30 units away.
    #[test]
    fn no_place_is_behind_a_wall() {
        let wall = 1429.0;
        let across = (Vec2::new(0.0, wall), Vec2::new(1920.0, wall));
        let mut refdata = RefData::default();
        refdata.ground = Ground::flat(REGION, 0.0, vec![across]);
        let world = empty_shard(refdata, |_| {}, vec![]);
        let target = character("Hero", 969.0, wall - 10.0).position;
        for place in 0..PLACES {
            let at = around(&world, target, place, 30.0);
            let away = span(at, in_world(target));
            assert!(in_region(at).1.z < wall, "{place}: {at:?}");
            assert_eq!(place < 4, away < 29.0, "{place}: {at:?}");
        }
    }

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
            let drawn = (0..100).filter_map(|_| combat::choose(&mut world, mob, 0.0));
            BTreeSet::from_iter(drawn.map(|attack| attack.cast.skill))
        };
        assert_eq!(strikes(0), BTreeSet::from([160]));
        for special in [1, 4, 0x11] {
            assert_eq!(strikes(special), BTreeSet::from([160, 161]));
        }
    }
}
