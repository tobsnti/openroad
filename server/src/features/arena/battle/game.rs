//! The matches: in each two teams fight for points in an arena of their own [F OpenVSRO,
//! e404152d5].
//!
//! Idea: the fight itself is a match like others ([`crate::features::arena::matches`]). In one
//! game a member gets its team points for each foe and each monster it kills, and for a monster
//! that fell another comes. In the other a team has points for each flag on its flagpoles, and
//! one for each foe that fell. The fight begins a while after the teams came in, and ends a while
//! before the round does.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, HashMap};

use packets::agent::barena::{
    ArenaGame, ArenaKind, ArenaNotice, ArenaOutcome, ArenaRank, ArenaSide, ArenaUpdate,
};
use packets::Packet;

use super::teams::Teams;
use super::{notify, reward};
use crate::arena::ArenaMonsters;
use crate::features::arena::matches::{self, Kit, News, Rules};
use crate::features::travel::api::arrival;
use crate::layer::Layer;
use crate::registrar::{Death, Registrar};
use crate::sight;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Games>();
    r.timer(Stage::Timers, |world| {
        let games = world.state::<Games>().0.keys();
        for layer in games.copied().collect::<Vec<_>>() {
            tick(world, layer);
        }
    });
    r.on_kill(monster_fell);
    r.on_death(foe_fell);
    r.earned_buffs(KIT.buffs, matches::carried);
    r.on_close(|world, layer| {
        world.state_mut::<Games>().0.remove(&layer);
    });
}

/// The models `NPC_BATTLE_ARENA_FLAGWAR_FLAGPOLE_*`, `.._FLAP_FLAGPOLE_*` and `.._FLAG`, and
/// `SKILL_BATTLE_ARENA_FLAG_GET_01`.
const KIT: Kit = Kit {
    poles: [[26_842, 26_843], [26_840, 26_841], [26_844, 26_845]],
    flag: 26_846,
    buffs: &[31_202],
    tells,
};

/// The games by the layers of their arenas, until these close.
#[derive(Default)]
struct Games(BTreeMap<Layer, Game>);

struct Game {
    kind: ArenaKind,
    game: ArenaGame,
    /// What who won, lost or drew gets ([`crate::arena::Arena::rewards`]).
    rewards: [f32; 3],
    /// The step at which the teams came in, and the one at which the round is over.
    began: u64,
    ends: u64,
    /// What the teams got for whom they killed, that of [`ArenaSide::A`] first, and how many
    /// flags are on their flagpoles.
    score: [u32; 2],
    flags: [usize; 2],
    /// What who scored got its team, by the ids in the store.
    points: HashMap<u32, u32>,
    /// The step at which the members were told the score last, and whether it is another now.
    told: u64,
    untold: bool,
    /// Its monsters by their unique ids.
    monsters: HashMap<u32, ArenaMonsters>,
    /// The step at which the next one comes for each that a character killed.
    due: Vec<(u64, ArenaMonsters)>,
}

impl Game {
    /// What the teams have, that of [`ArenaSide::A`] first.
    fn total(&self) -> [u32; 2] {
        const FLAG: u32 = 1_000;
        [0, 1].map(|side| self.score[side] + FLAG * self.flags[side] as u32)
    }
}

/// So long after the teams came in they fight, and so long before the round is over no more.
const PAUSE: u64 = 15 * STEPS_PER_SECOND;

/// The `teams` come into an arena of their own, for a round that is over in `length` seconds.
/// Without one they stay where they are.
pub(super) fn begin(
    world: &mut World,
    (kind, game): (ArenaKind, ArenaGame),
    teams: Teams,
    length: u64,
) -> Option<()> {
    let arena = world.refdata().arenas.get(&(game, teams.size))?.clone();
    let teleports = world.refdata().teleports();
    let gate = |id| Some((arrival(teleports, id)?, teleports.info.get(&id)?.radius));
    let [a, b] = arena.gates.map(gate);
    let began = world.steps();
    let ends = began + length * STEPS_PER_SECOND;
    let rules = Rules {
        gates: [a?, b?],
        fights: began + PAUSE..ends - PAUSE,
        back: 10 * STEPS_PER_SECOND,
        last_back: ends - 25 * STEPS_PER_SECOND,
        comes_back: Packet::ArenaUpdate(ArenaUpdate::Notice {
            notice: ArenaNotice::BackToGate,
        }),
    };
    let members = teams.members.into_iter().collect();
    let layer = matches::open(world, arena.world, members, rules)?;
    let its = Game {
        kind,
        game,
        rewards: arena.rewards,
        began,
        ends,
        score: [0; 2],
        flags: [0; 2],
        points: HashMap::new(),
        told: 0,
        untold: false,
        monsters: HashMap::new(),
        due: vec![],
    };
    world.state_mut::<Games>().0.insert(layer, its);
    matches::raise(world, layer, KIT, &arena.poles);
    let rows = arena.monsters.iter();
    for row in rows.filter(|row| row.levels == teams.levels) {
        for _ in 0..row.count {
            place(world, layer, *row);
        }
    }
    matches::gather(world, layer, kind == ArenaKind::Party);
    Some(())
}

/// The arenas of the round of `kind` close.
pub(super) fn end(world: &mut World, kind: ArenaKind) {
    let games = world.state::<Games>().0.iter();
    let over = games.filter(|(_, its)| its.kind == kind);
    for layer in over.map(|(layer, _)| *layer).collect::<Vec<_>>() {
        matches::close(world, layer);
    }
}

/// A step of the game in `layer`.
fn tick(world: &mut World, layer: Layer) {
    /// The members are told so often how long they have been fighting.
    const CLOCK: u64 = 10 * STEPS_PER_SECOND;
    /// So long after they were told the score they are told it again at the earliest.
    const SCORE: u64 = 3 * STEPS_PER_SECOND;
    let now = world.steps();
    let runs = matches::runs(world, layer);
    let flags = matches::placed(world, layer);
    let games = &mut world.state_mut::<Games>().0;
    let its = games.get_mut(&layer).expect("it goes as its arena closes");
    its.untold |= std::mem::replace(&mut its.flags, flags) != flags;
    if now == its.ends - PAUSE {
        return finish(world, layer);
    }
    if !runs {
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
    for (_, row) in come {
        place(world, layer, row);
    }
    if let Some(update) = clock {
        matches::tell(world, layer, Packet::ArenaUpdate(update));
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
    if world.state::<Games>().0[&layer].untold {
        tell_score(world, layer);
    }
    let its = &world.state::<Games>().0[&layer];
    let (kind, score, [won, lost, drawn]) = (its.kind, its.total(), its.rewards);
    for (id, side) in matches::members(world, layer) {
        let [own, other] = [side as usize, 1 - side as usize].map(|side| score[side]);
        let (outcome, rate) = match own.cmp(&other) {
            Ordering::Greater => (ArenaOutcome::Won, won),
            Ordering::Less => (ArenaOutcome::Lost, lost),
            Ordering::Equal => (ArenaOutcome::Drawn, drawn),
        };
        if let Some(uid) = matches::inside(world, layer, id) {
            reward::give(world, uid, (kind, outcome), rate);
        }
    }
}

/// One of the monsters of `row` comes into `layer`.
fn place(world: &mut World, layer: Layer, row: ArenaMonsters) -> Option<()> {
    let heading = world.chance().u16(..);
    let around = row.around.facing(heading).in_layer(layer);
    let at = matches::near(world, around, row.radius);
    let data = world.refdata().monster_as(row.ref_id, row.rarity)?;
    let uid = world.place_monster(row.ref_id, at)?;
    let monster = world.monster_mut(uid)?;
    (monster.data, monster.hp) = (data, data.max_hp);
    monster.tactics = row.tactics;
    sight::monster_returned(world, uid);
    world.appeared(uid);
    let its = world.state_mut::<Games>().0.get_mut(&layer)?;
    its.monsters.insert(uid, row);
    Some(())
}

/// A character fell. In the game for flags the other team has a point for that, whoever did it.
fn foe_fell(world: &mut World, death: Death) {
    const FOE: u32 = 6;
    let fell = matches::side(world, death.uid);
    let games = &mut world.state_mut::<Games>().0;
    let its = fell.and_then(|(layer, side)| Some((games.get_mut(&layer)?, side)));
    match its {
        Some((its, side)) if its.game == ArenaGame::Flag => {
            its.score[1 - side as usize] += 1;
            its.untold = true;
        }
        _ => score(world, death.by, FOE),
    }
}

/// The character `uid` got its team `points`, if they fight and it is in one.
fn score(world: &mut World, uid: u32, points: u32) {
    let Some((layer, side)) = matches::side(world, uid) else {
        return;
    };
    let runs = matches::runs(world, layer);
    let id = world.player(uid).expect("it is in a team").character.id;
    let its = world.state_mut::<Games>().0.get_mut(&layer);
    let Some(its) = its.filter(|_| runs) else {
        return;
    };
    *its.points.entry(id).or_default() += points;
    its.score[side as usize] += points;
    its.untold = true;
    notify(world, uid, ArenaNotice::Points { points });
}

/// The members are told the score.
fn tell_score(world: &mut World, layer: Layer) {
    let now = world.steps();
    let games = &mut world.state_mut::<Games>().0;
    let its = games.get_mut(&layer).expect("who tells the score has one");
    (its.told, its.untold) = (now, false);
    let [a, b] = its.total();
    let notice = match its.game {
        ArenaGame::Score => {
            let best = best(world, layer);
            ArenaNotice::Score { a, b, best }
        }
        ArenaGame::Flag => ArenaNotice::FlagScore { a, b },
    };
    let update = ArenaUpdate::Notice { notice };
    matches::tell(world, layer, Packet::ArenaUpdate(update));
}

/// Who got its team the most, the best first. The others read the names of these as they see
/// them: who wears the suit of its job goes by its alias.
fn best(world: &World, layer: Layer) -> Vec<ArenaRank> {
    const BEST: usize = 5;
    let its = &world.state::<Games>().0[&layer];
    let members = matches::members(world, layer).into_iter();
    let scored = members.filter_map(|(id, side)| Some((*its.points.get(&id)?, id, side)));
    let mut best: Vec<(u32, u32, ArenaSide)> = scored.collect();
    best.sort_by_key(|(points, ..)| Reverse(*points));
    let best = best.into_iter().take(BEST);
    let best = best.filter_map(|(points, id, side)| {
        let (uid, _) = world.player_of(id)?;
        Some(ArenaRank {
            team: ArenaSide::byte(Some(side)),
            name: sight::shown_name(world, uid),
            points,
        })
    });
    best.collect()
}

/// What the character `to` is told of the flags. Only who is at a flagpole hears of that.
fn tells(news: News, to: u32) -> Option<Packet> {
    let notice = match news {
        News::AtPole { who } if who != to => return None,
        News::AtPole { .. } => ArenaNotice::AtFlagpole,
        News::Taken { by } => ArenaNotice::FlagTaken { by },
        News::TakenByFoe => ArenaNotice::FoeTookFlag,
        News::Dropped => ArenaNotice::FlagDropped,
        News::Placed { side, by } => ArenaNotice::FlagPlaced { side, by },
        News::IsTaken => ArenaNotice::FlagIsTaken,
        News::IsPlaced => ArenaNotice::FlagIsPlaced,
        News::HasOne => ArenaNotice::HasFlag,
    };
    let update = ArenaUpdate::Notice { notice };
    Some(Packet::ArenaUpdate(update))
}

/// For a monster that a character killed another comes after a while.
fn monster_fell(world: &mut World, killer: u32, monster: u32) {
    let now = world.steps();
    let mut games = world.state_mut::<Games>().0.values_mut();
    let fell = games.find_map(|its| Some((its.monsters.remove(&monster)?, its)));
    let Some((row, its)) = fell else {
        return;
    };
    its.due
        .push((now + u64::from(row.delay) * STEPS_PER_SECOND, row));
    score(world, killer, row.points);
}
