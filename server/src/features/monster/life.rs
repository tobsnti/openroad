//! The end of a monster and the next one of its nest.
//!
//! A nest starts with one monster and brings up another whenever its delay is
//! over, one at a time, until it is full. A dead one keeps its place until its
//! body is gone; the delay of a full nest begins only then. Nests of a limited
//! hive share its places: which of them the next monster comes from is drawn
//! each time, so a unique monster comes back somewhere else. Others bring their
//! monsters sooner for a [`crowd`]. All of this is [F OpenVSRO, e404152d5]; 14 of 17
//! returns in the captures fit it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::TAU;

use fastrand::Rng;

use super::crowd::{self, Crowd};
use super::{fight, special, unique};
use crate::features::combat::api as combat;
use crate::layer::Layer;
use crate::nest::{Nest, Tactics};
use crate::refdata::{MonsterRef, PARTY};
use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::walk::{distance, in_region, in_world, Point};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Nests>();
    r.on_start(|world| settle(world, Layer::SHARED));
    r.on_open(settle);
    r.on_close(clear);
    r.on_kill(|world, _, uid| fell(world, uid));
    r.on_dismiss(clear_away);
    r.timer(Stage::World, tend);
    r.timer(Stage::World, count_crowds);
}

#[derive(Default)]
struct Nests {
    /// By the layer: the nests of a copy come and go with it.
    broods: BTreeMap<Layer, Brood>,
    /// The bodies to take away, by the step.
    bodies: BTreeMap<u64, Vec<u32>>,
}

/// What the nests of a layer have and wait for. A nest is known by its index in
/// [`crate::refdata::RefData::nests_in`].
#[derive(Default)]
struct Brood {
    /// How many monsters each has, the bodies among them. Of a nest whose monsters come
    /// once it is how many came.
    having: Vec<u32>,
    /// Those whose next monster is due, by the step, and for how many steps
    /// each has waited then.
    due: BTreeMap<u64, Vec<(usize, u64)>>,
    /// The nests of each limited hive.
    hives: HashMap<u32, Vec<usize>>,
    /// The players at the nests of each hive that is for them.
    crowds: BTreeMap<u32, Crowd>,
    /// Those where a party killed since their last party monster.
    hunted: HashSet<usize>,
}

/// A nest: its layer, and its index there.
type At = (Layer, usize);

fn brood(world: &mut World, layer: Layer) -> &mut Brood {
    let broods = &mut world.state_mut::<Nests>().broods;
    broods.get_mut(&layer).expect("the layer is open")
}

fn nest(world: &World, (layer, at): At) -> Nest {
    let nest = world.refdata().nests_in(layer)[at];
    Nest {
        position: nest.position.in_layer(layer),
        ..nest
    }
}

/// The nest that monster `uid` is of.
fn nest_of(world: &World, uid: u32) -> Option<At> {
    let monster = world.monster(uid)?;
    Some((monster.position.layer, monster.nest?))
}

/// A dead monster's body lies 5 s, then it is taken away (0x3016), as on the
/// vSRO server (4.89 to 5.67 s after the killing swing, median 5.008, for 173
/// of 173 kills) [V capture, peer vSRO].
const BODY_STEPS: u64 = 150;

/// The rarities of a champion and a giant.
pub(super) const CHAMPION: u8 = 1;
const GIANT: u8 = 4;

/// How far the members of a party may be from their best to kill together.
const TOGETHER: f32 = 1000.0;

/// A layer opens, or the world starts: each nest of monsters that is awake gets its
/// first one, but of a limited hive's only as many as it may have, drawn by lot. The
/// original fills those in the order of its table; the lot is what it does at every
/// later one.
fn settle(world: &mut World, layer: Layer) {
    let nests = world.refdata().nests_in(layer).to_vec();
    let empty = Brood {
        having: vec![0; nests.len()],
        crowds: crowd::of(layer, &nests),
        ..Brood::default()
    };
    world.state_mut::<Nests>().broods.insert(layer, empty);
    let mut hives = BTreeMap::<u32, (u32, Vec<usize>)>::new();
    for (at, nest) in nests.iter().enumerate() {
        if nest.asleep || world.refdata().monster(nest.ref_id).is_none() {
            continue;
        }
        match nest.hive {
            Some((hive, most)) => hives.entry(hive).or_insert((most, vec![])).1.push(at),
            None => hatch(world, (layer, at), 0),
        }
    }
    for (hive, (most, mut of)) in hives {
        world.chance().shuffle(&mut of);
        let room: u32 = of.iter().map(|at| nests[*at].count).sum();
        let first = of.len().min(most as usize);
        for at in &of[..first] {
            hatch(world, (layer, *at), 0);
        }
        brood(world, layer).hives.insert(hive, of);
        for _ in first..most.min(room) as usize {
            draw(world, layer, hive);
        }
    }
}

/// A layer closes: its monsters go, and its nests.
fn clear(world: &mut World, layer: Layer) {
    let here = world.monsters().filter(|(_, m)| m.position.layer == layer);
    let here: Vec<u32> = here.map(|(uid, _)| uid).collect();
    for uid in here {
        take_away(world, uid);
    }
    world.state_mut::<Nests>().broods.remove(&layer);
}

/// Monster `uid` died this step: its body lies for a while, and its nest
/// remembers it if a party killed it.
fn fell(world: &mut World, uid: u32) {
    let gone = world.steps() + BODY_STEPS;
    let nest = nest_of(world, uid).filter(|_| killed_together(world, uid));
    if let Some((layer, at)) = nest {
        brood(world, layer).hunted.insert(at);
    }
    let bodies = &mut world.state_mut::<Nests>().bodies;
    bodies.entry(gone).or_default().push(uid);
    unique::killed(world, uid);
}

/// Whether a party that shares its EXP helped to kill monster `uid`, with two
/// or more of its members alive and at most [`TOGETHER`] from the character
/// that did the most [F OpenVSRO, e404152d5].
fn killed_together(world: &World, uid: u32) -> bool {
    let Some(monster) = world.monster(uid) else {
        return false;
    };
    let groups = combat::groups(world, &monster.hurt_by);
    let Some(killer) = groups.first().and_then(|group| world.player(group.best)) else {
        return false;
    };
    let at = killer.character.position;
    let near = |uid: &u32| {
        let hunter = world.player(*uid).filter(|p| !p.dead);
        hunter.is_some_and(|p| distance(p.character.position, at) <= TOGETHER)
    };
    let mut parties = groups.iter().map(|group| world.hunters(group.best));
    parties.any(|hunters| hunters.iter().filter(|uid| near(uid)).count() > 1)
}

/// Each step: the bodies whose time is up are taken away from the clients that
/// know them, and the nests whose delay is over bring up a monster.
fn tend(world: &mut World) {
    let now = world.steps();
    let nests = world.state_mut::<Nests>();
    let bodies = nests.bodies.remove(&now).unwrap_or_default();
    let mut due = vec![];
    for (layer, brood) in &mut nests.broods {
        let nests = brood.due.remove(&now).unwrap_or_default().into_iter();
        due.extend(nests.map(|(at, waited)| ((*layer, at), waited)));
    }
    for uid in bodies {
        clear_away(world, uid);
    }
    for (at, waited) in due {
        hatch(world, at, waited);
    }
}

/// Monster `uid` is no more, dead or alive, and who knows it is told (0x3016).
pub(super) fn take_away(world: &mut World, uid: u32) {
    fight::end(world, uid);
    special::forget(world, uid);
    combat::forget(world, uid);
    for session in world.observers(uid) {
        world.hide(session, uid);
    }
    world.remove_monster(uid);
}

/// Monster `uid` is no more, and its nest has a place again.
fn clear_away(world: &mut World, uid: u32) {
    let nest = nest_of(world, uid);
    take_away(world, uid);
    if let Some(at) = nest {
        vacate(world, at);
    }
}

/// The nest of `layer` with the number `id` wakes, if it still sleeps: its first monster comes up.
pub(super) fn wake(world: &mut World, layer: Layer, id: u32) {
    let mut nests = world.refdata().nests_in(layer).iter();
    let Some(at) = nests.position(|nest| nest.id == id && nest.asleep) else {
        return;
    };
    let model = world.refdata().nests_in(layer)[at].ref_id;
    if world.refdata().monster(model).is_some() && brood(world, layer).having[at] == 0 {
        hatch(world, (layer, at), 0);
    }
}

/// Nest `at` has a place again, if more than its first monsters come up there.
fn vacate(world: &mut World, at: At) {
    let nest = nest(world, at);
    if nest.once {
        return;
    }
    let having = &mut brood(world, at.0).having[at.1];
    *having -= 1;
    let was_full = *having + 1 == nest.count;
    match nest.hive {
        Some((hive, _)) => draw(world, at.0, hive),
        None if was_full => wait(world, at),
        // Its delay runs already.
        None => {}
    }
}

/// Nest `at` has waited for `waited` steps, or not at all when its layer
/// opens: a monster comes up. But none does behind a wall: then the nest tries
/// again after half that time [F OpenVSRO, e404152d5].
fn hatch(world: &mut World, at: At, waited: u64) {
    let nest = nest(world, at);
    if brood(world, at.0).having[at.1] < nest.count {
        let row = world.refdata().monster(nest.ref_id);
        let row = row.expect("only a nest of monsters waits");
        let mut up = place(&nest, row.is_unique(), world.chance());
        let ground = &world.refdata().ground;
        let home = ground.nearest(nest.position);
        let Ok(height) = ground.way(home, in_world(up)) else {
            let since = world.steps() + 1;
            wait_for(world, at, since, (waited / 2).max(STEPS_PER_SECOND));
            return;
        };
        up.y = height;
        let having = &mut brood(world, at.0).having[at.1];
        *having += 1;
        let more = *having < nest.count;
        let party = party_comes(world, at);
        let (data, mut tactics) = next(&nest, row, party, world.chance());
        let guest = guest(world, at.0, &data);
        tactics.aggressive &= guest.is_none();
        let (ref_id, data) = guest.unwrap_or((nest.ref_id, data));
        let uid = world.place_monster(ref_id, up).expect("it has a row");
        let monster = world.monster_mut(uid).expect("it was just placed");
        (monster.home, monster.nest) = (home, Some(at.1));
        (monster.data, monster.hp, monster.tactics) = (data, data.max_hp, tactics);
        sight::monster_returned(world, uid);
        world.appeared(uid);
        if more && nest.hive.is_none() {
            wait(world, at);
        }
    } else if let Some((hive, _)) = nest.hive {
        // Another of the hive's places filled it since the lot fell on it.
        draw(world, at.0, hive);
    }
}

/// A place of `hive` goes to one of its nests in `layer` that has room, by lot.
fn draw(world: &mut World, layer: Layer, hive: u32) {
    let nests = world.refdata().nests_in(layer);
    let state = &world.state::<Nests>().broods[&layer];
    let roomy = |at: &usize| state.having[*at] < nests[*at].count;
    let of = state.hives[&hive].iter().copied();
    let of: Vec<usize> = of.filter(roomy).collect();
    if let Some(at) = world.chance().choice(of) {
        wait(world, (layer, at));
    }
}

/// The next monster of nest `at` is due after its delay.
fn wait(world: &mut World, at: At) {
    let steps = delay(world, at);
    let since = world.steps() + 1;
    wait_for(world, at, since, steps);
}

/// A time drawn from the delay of nest `at` and up to a second more, for the
/// original looks once a second.
fn delay(world: &mut World, (layer, at): At) -> u64 {
    let nest = nest(world, (layer, at));
    let (least, most) = nest.delay;
    let (least, most) = (u64::from(least), u64::from(most) + 1);
    let steps = least * STEPS_PER_SECOND..most * STEPS_PER_SECOND;
    let steps = world.chance().u64(steps);
    nest.crowd.map_or(steps, |hive| {
        brood(world, layer).crowds[&hive.id].shorten(steps)
    })
}

fn wait_for(world: &mut World, (layer, at): At, since: u64, steps: u64) {
    let due = (since + steps).max(world.steps() + 1);
    let waiting = brood(world, layer).due.entry(due).or_default();
    waiting.push((at, steps));
}

/// Every half a minute the players at the nests of each crowd are counted. Where that
/// changes the delays, the nests that wait draw theirs anew, from when they began to.
fn count_crowds(world: &mut World) {
    if !fires(world.steps(), crowd::EVERY) {
        return;
    }
    let players = crowd::players(world);
    let mut anew = vec![];
    for (layer, brood) in &mut world.state_mut::<Nests>().broods {
        for crowd in brood.crowds.values_mut() {
            if !crowd.count(&players) {
                continue;
            }
            for (due, waiting) in &mut brood.due {
                let its = waiting.extract_if(.., |(at, _)| crowd.has(*at));
                anew.extend(its.map(|(at, steps)| ((*layer, at), due - steps)));
            }
        }
    }
    for (at, since) in anew {
        let steps = delay(world, at);
        wait_for(world, at, since, steps);
    }
}

/// Whether the next monster of nest `at` is to be a party monster. After a party
/// killed there each has a chance of 50 in 101, until one was. A quest's own
/// monsters never are, nor those of a world that wants none [F OpenVSRO, e404152d5].
fn party_comes(world: &mut World, (layer, at): At) -> bool {
    let of = nest(world, (layer, at)).ref_id;
    let refdata = world.refdata();
    let never = refdata.is_quest_monster(of)
        || refdata
            .world_of(layer)
            .is_some_and(|it| it.no_party_monsters);
    let hunted = !never && brood(world, layer).hunted.contains(&at);
    let comes = hunted && world.chance().u32(..101) < 50;
    if comes {
        brood(world, layer).hunted.remove(&at);
    }
    comes
}

/// What comes up in `nest`, whose monsters are by their row what `row` says, and
/// how it behaves. In place of an ordinary one it is a champion or a giant as
/// often as the nest says; 15 of 101 of these are giants, but none up to level
/// 10. For a `party` it is a party monster besides, but only from level 10, a
/// champion from 20 and a giant from 30 [F OpenVSRO, e404152d5].
fn next(nest: &Nest, row: MonsterRef, party: bool, chance: &mut Rng) -> (MonsterRef, Tactics) {
    if row.rarity != 0 {
        return (row, nest.tactics);
    }
    let (class, from, tactics) = match nest.champions {
        Some((share, theirs)) if chance.u32(..101) < share => {
            match chance.u32(..101) < 15 && row.level > 10 {
                true => (GIANT, 30, theirs),
                false => (CHAMPION, 20, theirs),
            }
        }
        _ => (0, 10, nest.tactics),
    };
    let party = if party && row.level >= from { PARTY } else { 0 };
    (row.of_rarity(class | party), tactics)
}

/// Who comes up in `layer` in place of `champion`, if it is one and a module has a guest for it
/// ([`crate::registrar::Registrar::guest`]). The guest is an ordinary monster that attacks nobody
/// of itself, but one for a party if the champion was. The original has guests only in the worlds
/// that anybody can come back to [F OpenVSRO, e404152d5].
fn guest(world: &mut World, layer: Layer, champion: &MonsterRef) -> Option<(u32, MonsterRef)> {
    if layer != Layer::SHARED || champion.rarity & 0xf != CHAMPION {
        return None;
    }
    let registrar = world.registrar();
    let guests = registrar.guests().iter();
    let mut coming = guests.filter(|guest| (guest.comes)(world));
    let guest = coming.next().filter(|_| world.chance().bool())?;
    let row = world.refdata().monster(guest.ref_id)?;
    Some((guest.ref_id, row.of_rarity(champion.rarity & 0xf0)))
}

/// How far from the middle of its place, which is `spread` wide, a monster comes up: at 70 %
/// in the outer third, at 20 % in the middle one and at 10 % in the inner one.
pub(super) fn away(spread: f32, chance: &mut Rng) -> f32 {
    let third = match chance.u8(0..100) {
        0..70 => 2.0,
        70..90 => 1.0,
        _ => 0.0,
    };
    spread * (third + chance.f32()) / 3.0
}

/// Where a monster of `nest` comes up: in any direction, [`away`] from the nest. It faces
/// anywhere, but a unique one as its nest does.
fn place(nest: &Nest, unique: bool, chance: &mut Rng) -> Position {
    let mut up = nest.position;
    if !unique {
        up.heading = chance.u16(..);
    }
    around(up, nest.spread, chance)
}

/// Somewhere around `middle`: in any direction, and [`away`] from it in `spread`.
pub(super) fn around(middle: Position, spread: f32, chance: &mut Rng) -> Position {
    if spread == 0.0 {
        return middle;
    }
    let away = away(spread, chance);
    let (sin, cos) = (chance.f32() * TAU).sin_cos();
    let there = in_world(middle);
    let (region, at) = in_region(Point {
        x: there.x + away * cos,
        z: there.z + away * sin,
        ..there
    });
    Position {
        region,
        x: at.x,
        z: at.z,
        ..middle
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::features::testing::shard;
    use crate::gameworld::GameWorld;
    use crate::refdata::RefData;

    /// A nest at the western edge of its region.
    fn nest() -> Nest {
        Nest {
            id: 0,
            hive_id: 0,
            ref_id: 1933,
            position: Position::at(25000, 10.0, 0.0, 900.0),
            count: 1,
            spread: 600.0,
            delay: (8, 12),
            hive: None,
            crowd: None,
            asleep: false,
            once: false,
            tactics: Tactics::default(),
            champions: None,
        }
    }

    /// 1000 monsters of [`nest`] come up within its 600 units, in this region
    /// and the next one: about 700 in the outer third and 100 in the inner one.
    #[test]
    fn most_monsters_come_up_in_the_outer_third_of_the_spread() {
        let nest = nest();
        let mut chance = Rng::with_seed(19);
        let (mut thirds, mut west) = ([0; 3], 0);
        for _ in 0..1000 {
            let up = place(&nest, false, &mut chance);
            thirds[(distance(up, nest.position) / 200.0) as usize] += 1;
            west += u32::from(up.region == 24999);
        }
        assert!((650..750).contains(&thirds[2]), "{thirds:?}");
        assert!((50..150).contains(&thirds[0]), "{thirds:?}");
        assert!((400..600).contains(&west), "{west}");
    }

    /// Of 101,000 monsters of a nest that says 10, about 8,515 come up as
    /// champions and 1,485 as giants, up to level 10 all of them as champions;
    /// each behaves as they do. An elite stays what it is.
    #[test]
    fn some_monsters_come_up_as_champions_and_giants() {
        let theirs = Tactics {
            aggressive: true,
            ..Tactics::default()
        };
        let nest = Nest {
            champions: Some((10, theirs)),
            ..nest()
        };
        let mut chance = Rng::with_seed(19);
        let mut come = |rarity, level| {
            let row = MonsterRef {
                rarity,
                level,
                ..MonsterRef::default()
            };
            let mut of = [0_u32; 7];
            for _ in 0..101_000 {
                let (data, tactics) = next(&nest, row, false, &mut chance);
                assert_eq!(tactics.aggressive, data.rarity != rarity);
                of[usize::from(data.rarity)] += 1;
            }
            of
        };
        let [_, champions, _, _, giants, ..] = come(0, 11);
        assert!(champions.abs_diff(8_515) < 400, "{champions}");
        assert!(giants.abs_diff(1_485) < 180, "{giants}");
        let [_, champions, _, _, giants, ..] = come(0, 10);
        assert!(champions.abs_diff(10_000) < 400, "{champions}");
        assert_eq!((giants, come(6, 60)[6]), (0, 101_000));
    }

    /// Where a party monster is to come up, an ordinary one is it from level 10,
    /// a champion from 20 and a giant from 30. An elite stays what it is.
    #[test]
    fn a_party_monster_has_the_level_for_its_class() {
        let mut chance = Rng::with_seed(19);
        let mut come = |share, rarity, level| {
            let nest = Nest {
                champions: Some((share, Tactics::default())),
                ..nest()
            };
            let row = MonsterRef {
                rarity,
                level,
                ..MonsterRef::default()
            };
            let up = (0..500).map(|_| next(&nest, row, true, &mut chance).0.rarity);
            Vec::from_iter(BTreeSet::from_iter(up))
        };
        assert_eq!([come(0, 0, 9), come(0, 0, 10)], [[0], [0x10]]);
        assert_eq!([come(101, 0, 19), come(101, 0, 20)], [[1, 4], [4, 0x11]]);
        assert_eq!(come(101, 0, 29), [4, 0x11]);
        assert_eq!(come(101, 0, 30), [0x11, 0x14]);
        assert_eq!(come(101, 6, 60), [6]);
    }

    /// Where a party killed one comes up in the end, but in a world that wants none
    /// never does [F OpenVSRO, e404152d5].
    #[test]
    fn a_world_may_want_no_party_monsters() {
        let copy = Layer::copy(63, 1);
        for no_party_monsters in [true, false] {
            let mut refdata = RefData::default();
            let of = GameWorld {
                no_party_monsters,
                nests: vec![nest()],
                ..GameWorld::default()
            };
            refdata.worlds.insert(63, of);
            let (mut world, _) = shard(refdata, |_| {}, vec![]);
            world.open(copy);
            brood(&mut world, copy).hunted.insert(0);
            let comes = (0..100).any(|_| party_comes(&mut world, (copy, 0)));
            assert_eq!(comes, !no_party_monsters);
        }
    }
}
