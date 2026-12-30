//! The matches: in each two teams fight for points in an arena of their own [F OpenVSRO,
//! e404152d5].
//!
//! Idea: a member gets its team points for each foe and each monster it kills. Who falls
//! comes back at the gate of its team, and so do monsters where they were. The fight begins a
//! while after the teams came in, and ends a while before the round does: in between
//! everybody is safe from everybody.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::TAU;

use packets::agent::barena::{
    ArenaGame, ArenaKind, ArenaNotice, ArenaOutcome, ArenaRank, ArenaSide, ArenaUpdate,
};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::ingame::CharacterDied;

use super::teams::Teams;
use super::{notify, reward, tell, uid_of};
use crate::arena::{Arena, ArenaMonsters};
use crate::features::combat::api::{rise_at, spare};
use crate::features::party::api as party;
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::{Character, Position};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    /// What a team gets for a foe that a member of it kills.
    const FOE: u32 = 6;
    r.state::<Matches>();
    r.timer(Stage::Timers, |world| {
        let matches = world.state::<Matches>().0.keys();
        for layer in matches.copied().collect::<Vec<_>>() {
            tick(world, layer);
        }
    });
    r.foes(CharacterDied::FREE_BATTLE, foes);
    r.matches(in_match, raises);
    r.on_enter(comes_in);
    r.on_kill(monster_fell);
    r.on_death(|world, death| score(world, death.by, FOE));
    r.on_leave(leaves);
    r.on_close(|world, layer| {
        world.state_mut::<Matches>().0.remove(&layer);
    });
    r.look(look);
    r.record(
        |record| Some(&mut record.extras.as_mut()?.team),
        |world, c| ArenaSide::byte(side(world, c)),
    );
}

/// The matches by the layers of their arenas, until these close.
#[derive(Default)]
struct Matches(BTreeMap<Layer, Match>);

struct Match {
    kind: ArenaKind,
    game: ArenaGame,
    arena: Arena,
    /// The step at which the teams came in, and the one at which the round is over.
    began: u64,
    ends: u64,
    /// Who is in it, by the ids in the store. Who logs out is not any more.
    members: BTreeMap<u32, Member>,
    /// What the teams have, that of [`ArenaSide::A`] first.
    score: [u32; 2],
    /// The step at which the members were told the score last, and whether it is another now.
    told: u64,
    untold: bool,
    /// Its monsters by their unique ids.
    monsters: HashMap<u32, ArenaMonsters>,
    /// The step at which the next one comes for each that a character killed.
    due: Vec<(u64, ArenaMonsters)>,
    /// The step at which who fell comes back, by the ids in the store.
    rising: BTreeMap<u32, u64>,
}

struct Member {
    side: ArenaSide,
    /// As the others read it: who wears the suit of its job goes by its alias.
    name: String,
    /// What it got its team.
    points: u32,
}

/// So long after the teams came in they fight, and so long before the round is over no more.
const PAUSE: u64 = 15 * STEPS_PER_SECOND;

impl Match {
    fn runs(&self, now: u64) -> bool {
        (self.began + PAUSE..self.ends - PAUSE).contains(&now)
    }
}

/// The `teams` come into an arena of their own, for a round that is over in `length` seconds.
/// Without one they stay where they are.
pub(super) fn begin(
    world: &mut World,
    (kind, game): (ArenaKind, ArenaGame),
    teams: Teams,
    length: u64,
) -> Option<()> {
    /// How long the copy of the arena is there at most, and how long with nobody in it, in
    /// milliseconds.
    const LASTS: u32 = 3_600_000;
    const LASTS_EMPTY: u32 = 120_000;
    let arena = world.refdata().arenas.get(&(game, teams.size))?.clone();
    let layer = travel::open(world, arena.world, LASTS, LASTS_EMPTY)?;
    let now = world.steps();
    let rows = arena.monsters.iter();
    let rows = rows.filter(|row| row.levels == teams.levels);
    let monsters: Vec<ArenaMonsters> = rows.copied().collect();
    let members = teams.members.iter().filter_map(|(id, side)| {
        let name = sight::shown_name(world, uid_of(world, *id)?);
        let (side, points) = (*side, 0);
        Some((*id, Member { side, name, points }))
    });
    let its = Match {
        kind,
        game,
        arena,
        began: now,
        ends: now + length * STEPS_PER_SECOND,
        members: members.collect(),
        score: [0; 2],
        told: 0,
        untold: false,
        monsters: HashMap::new(),
        due: vec![],
        rising: BTreeMap::new(),
    };
    world.state_mut::<Matches>().0.insert(layer, its);
    for row in monsters {
        for _ in 0..row.count {
            place(world, layer, row);
        }
    }
    for (id, side) in teams.members {
        let uid = uid_of(world, id)?;
        if kind != ArenaKind::Party {
            party::leave(world, uid);
        }
        let gate = gate(world, layer, side)?;
        travel::start_teleport(world, uid, gate);
    }
    Some(())
}

/// Whoever comes into an arena is safe for a moment, as after a death.
fn comes_in(world: &mut World, uid: u32) {
    const TIME: u64 = 62 * STEPS_PER_SECOND / 10;
    let player = world.player(uid).expect("it comes in");
    if side(world, &player.character).is_some() {
        spare(world, uid, TIME);
    }
}

/// The arenas of the round of `kind` close. Who fell and did not come back stands up where it
/// goes from there.
pub(super) fn end(world: &mut World, kind: ArenaKind) {
    let matches = world.state::<Matches>().0.iter();
    let over = matches.filter(|(_, its)| its.kind == kind);
    let over: Vec<Layer> = over.map(|(layer, _)| *layer).collect();
    for layer in over {
        for uid in world.characters_in(layer) {
            let player = world.player(uid).expect("it is in there");
            if player.dead {
                let to = player.character.lasting_place();
                rise_at(world, uid, to);
            }
        }
        travel::close(world, layer);
    }
}

/// A step of the match in `layer`.
fn tick(world: &mut World, layer: Layer) {
    /// The members are told so often how long they have been fighting.
    const CLOCK: u64 = 10 * STEPS_PER_SECOND;
    /// So long after they were told the score they are told it again at the earliest.
    const SCORE: u64 = 3 * STEPS_PER_SECOND;
    let now = world.steps();
    let matches = &mut world.state_mut::<Matches>().0;
    let its = matches
        .get_mut(&layer)
        .expect("it goes as its arena closes");
    if now == its.ends - PAUSE {
        return finish(world, layer);
    }
    if !its.runs(now) {
        return;
    }
    let length_ms = ms(its.ends - its.began);
    let fought = now - its.began - PAUSE;
    let clock = match fought {
        0 => Some(ArenaUpdate::Fights { length_ms }),
        _ if fought % CLOCK == 0 => Some(ArenaUpdate::Notice {
            notice: ArenaNotice::Clock {
                length_ms,
                elapsed_ms: ms(fought),
                kind: its.kind,
                game: its.game,
            },
        }),
        _ => None,
    };
    let untold = its.untold && now >= its.told + SCORE;
    let due = std::mem::take(&mut its.due);
    let (come, due): (Vec<_>, _) = due.into_iter().partition(|(at, _)| *at <= now);
    its.due = due;
    let rising = std::mem::take(&mut its.rising);
    let (up, rising): (BTreeMap<_, _>, _) = rising.into_iter().partition(|(_, at)| *at <= now);
    its.rising = rising;
    for (_, row) in come {
        place(world, layer, row);
    }
    for (id, _) in up {
        come_back(world, layer, id);
    }
    if let Some(update) = clock {
        tell_members(world, layer, update);
    }
    if untold {
        tell_score(world, layer);
    }
}

fn ms(steps: u64) -> u32 {
    (steps * 1_000 / STEPS_PER_SECOND) as u32
}

/// The fight in `layer` is over. Who is there yet, dead or not, gets what that brings.
fn finish(world: &mut World, layer: Layer) {
    if world.state::<Matches>().0[&layer].untold {
        tell_score(world, layer);
    }
    let its = &world.state::<Matches>().0[&layer];
    let (kind, score, [won, lost, drawn]) = (its.kind, its.score, its.arena.rewards);
    let members = its.members.iter().map(|(id, member)| (*id, member.side));
    for (id, side) in members.collect::<Vec<_>>() {
        let [own, other] = [side as usize, 1 - side as usize].map(|side| score[side]);
        let (outcome, rate) = match own.cmp(&other) {
            Ordering::Greater => (ArenaOutcome::Won, won),
            Ordering::Less => (ArenaOutcome::Lost, lost),
            Ordering::Equal => (ArenaOutcome::Drawn, drawn),
        };
        if let Some(uid) = inside(world, layer, id) {
            reward::give(world, uid, (kind, outcome), rate);
        }
    }
}

/// One of the monsters of `row` comes into `layer`.
fn place(world: &mut World, layer: Layer, row: ArenaMonsters) -> Option<()> {
    let heading = world.chance().u16(..);
    let at = near(
        world,
        row.around.facing(heading).in_layer(layer),
        row.radius,
    );
    let data = world.refdata().monster_as(row.ref_id, row.rarity)?;
    let uid = world.place_monster(row.ref_id, at)?;
    let monster = world.monster_mut(uid)?;
    (monster.data, monster.hp) = (data, data.max_hp);
    monster.tactics = row.tactics;
    sight::monster_returned(world, uid);
    world.appeared(uid);
    let its = world.state_mut::<Matches>().0.get_mut(&layer)?;
    its.monsters.insert(uid, row);
    Some(())
}

/// Somewhere at the gate where the team `side` comes into `layer`.
fn gate(world: &mut World, layer: Layer, side: ArenaSide) -> Option<Position> {
    let its = world.state::<Matches>().0.get(&layer)?;
    let gate = its.arena.gates[side as usize];
    let teleports = world.refdata().teleports();
    let radius = teleports.info.get(&gate)?.radius;
    let at = travel::arrival(teleports, gate)?;
    Some(near(world, at.in_layer(layer), radius))
}

/// Somewhere on the ground, `radius` units from `at` at most and with no wall in between.
fn near(world: &mut World, at: Position, radius: f32) -> Position {
    let chance = world.chance();
    let (angle, away) = (chance.f32() * TAU, chance.f32() * radius);
    let ground = &world.refdata().ground;
    let (Ok(there) | Err(there)) = ground.beside(ground.nearest(at), angle, away);
    there
}

/// The team of `c`, if it is in a match and there.
fn side(world: &World, c: &Character) -> Option<ArenaSide> {
    let its = world.state::<Matches>().0.get(&c.position.layer)?;
    Some(its.members.get(&c.id)?.side)
}

/// The unique id of the member with the `id` in the store, if it is in the arena `layer`.
fn inside(world: &World, layer: Layer, id: u32) -> Option<u32> {
    let uid = uid_of(world, id)?;
    let at = world.player(uid)?.character.position;
    (at.layer == layer).then_some(uid)
}

/// In an arena those of different teams are foes, as long as they fight. Nobody there is a foe
/// or a friend of who is not ([`Registrar::foes`]).
fn foes(world: &World, a: u32, b: u32) -> Option<bool> {
    let matches = &world.state::<Matches>().0;
    let [a, b] = [a, b].map(|uid| world.player(uid).map(|player| &player.character));
    let (a, b) = a.zip(b)?;
    let [here, there] = [a, b].map(|c| c.position.layer);
    let its = matches.get(&here).or_else(|| matches.get(&there))?;
    let is_other = side(world, a) != side(world, b);
    Some(here == there && is_other && its.runs(world.steps()))
}

/// Whether the match goes on that the character or the monster `uid` is in
/// ([`Registrar::matches`]).
fn in_match(world: &World, uid: u32) -> Option<bool> {
    let monster = world.monster(uid).map(|monster| monster.position);
    let at = monster.or_else(|| Some(world.player(uid)?.character.position))?;
    let its = world.state::<Matches>().0.get(&at.layer)?;
    Some(its.runs(world.steps()))
}

/// The character `uid` got its team `points`, if they fight and it is in one.
fn score(world: &mut World, uid: u32, points: u32) {
    let now = world.steps();
    let Some(c) = world.player(uid).map(|player| &player.character) else {
        return;
    };
    let (id, layer) = (c.id, c.position.layer);
    let its = world.state_mut::<Matches>().0.get_mut(&layer);
    let Some(its) = its.filter(|its| its.runs(now)) else {
        return;
    };
    let Some(member) = its.members.get_mut(&id) else {
        return;
    };
    member.points += points;
    its.score[member.side as usize] += points;
    its.untold = true;
    notify(world, uid, ArenaNotice::Points { points });
}

/// The members are told the score, and who got the most of it.
fn tell_score(world: &mut World, layer: Layer) {
    const BEST: usize = 5;
    let now = world.steps();
    let matches = &mut world.state_mut::<Matches>().0;
    let its = matches
        .get_mut(&layer)
        .expect("who tells the score has one");
    (its.told, its.untold) = (now, false);
    let scored = its.members.values().filter(|member| member.points > 0);
    let mut best: Vec<&Member> = scored.collect();
    best.sort_by_key(|member| Reverse(member.points));
    let best = best.into_iter().take(BEST).map(|member| ArenaRank {
        team: ArenaSide::byte(Some(member.side)),
        name: member.name.clone(),
        points: member.points,
    });
    let best = best.collect();
    let [a, b] = its.score;
    let notice = ArenaNotice::Score { a, b, best };
    tell_members(world, layer, ArenaUpdate::Notice { notice });
}

fn tell_members(world: &mut World, layer: Layer, update: ArenaUpdate) {
    let members = world.state::<Matches>().0[&layer].members.keys();
    let members: Vec<u32> = members.filter_map(|id| uid_of(world, *id)).collect();
    for uid in members {
        tell(world, uid, update.clone());
    }
}

/// For a monster that a character killed another comes after a while.
fn monster_fell(world: &mut World, killer: u32, monster: u32) {
    let now = world.steps();
    let mut matches = world.state_mut::<Matches>().0.values_mut();
    let fell = matches.find_map(|its| Some((its.monsters.remove(&monster)?, its)));
    let Some((row, its)) = fell else {
        return;
    };
    its.due
        .push((now + u64::from(row.delay) * STEPS_PER_SECOND, row));
    score(world, killer, row.points);
}

/// Who fell in a match comes back a while after it asks for that ([`Registrar::matches`]), but
/// near the end of the round it has to wait for that.
fn raises(world: &mut World, uid: u32) -> bool {
    const TAKES: u64 = 10 * STEPS_PER_SECOND;
    const LAST: u64 = 25 * STEPS_PER_SECOND;
    let back = world.steps() + TAKES;
    let fell = world.player(uid).filter(|player| player.dead);
    let Some(c) = fell.map(|player| &player.character) else {
        return false;
    };
    let (id, layer, side) = (c.id, c.position.layer, side(world, c));
    let Some(its) = world.state_mut::<Matches>().0.get_mut(&layer) else {
        return false;
    };
    if side.is_some() && !its.rising.contains_key(&id) && back + LAST <= its.ends {
        its.rising.insert(id, back);
        notify(world, uid, ArenaNotice::BackToGate);
    }
    true
}

/// The member with the `id` in the store comes back at its gate in `layer`, unless somebody
/// raised it already.
fn come_back(world: &mut World, layer: Layer, id: u32) -> Option<()> {
    let uid = inside(world, layer, id)?;
    let player = world.player(uid)?;
    if player.dead {
        let side = side(world, &player.character)?;
        let gate = gate(world, layer, side)?;
        rise_at(world, uid, gate);
    }
    Some(())
}

/// Who logs out is in no team any more, but who only goes to another place is.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    let player = world.player(uid).expect("who leaves is a player");
    let id = player.character.id;
    for its in world.state_mut::<Matches>().0.values_mut() {
        its.members.remove(&id);
    }
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    let player = world.player(uid);
    if let (SpawnKind::Player { bytes, .. }, Some(player)) = (&mut shown.kind, player) {
        bytes.team = ArenaSide::byte(side(world, &player.character));
    }
}
