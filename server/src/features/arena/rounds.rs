//! When there is a round, and what everybody is told of it.

use std::collections::BTreeMap;

use packets::agent::barena::{ArenaGame, ArenaKind, ArenaNotice, ArenaUpdate};
use packets::Packet;

use super::{entry, game, notify, teams, uid_of};
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Rounds>();
    r.timer(Stage::Timers, tick);
}

#[derive(Default)]
pub(super) struct Rounds {
    /// Of each kind there is one at a time.
    on: BTreeMap<ArenaKind, Round>,
    /// The minute of the wall clock when the schedule was looked at last.
    minute: Option<u64>,
}

struct Round {
    /// The step from which on players may register.
    opened: u64,
    /// Who registered, by the ids in the store, the first in front, and for which game.
    entries: Vec<(u32, ArenaGame)>,
}

/// Nobody may register any more so many seconds before the teams come in.
const SHUTS: u64 = 300;
const LAST_CALL: u64 = 60;
/// So often everybody is told that players may still register.
const REMINDS: u64 = 600;

/// How many seconds after players may register the teams come in, and when the round is over, as
/// in the captures of the four kinds [V capture, peer vSRO].
const fn times(kind: ArenaKind) -> (u64, u64) {
    match kind {
        ArenaKind::Random => (600, 900),
        ArenaKind::Guild => (900, 2_400),
        ArenaKind::Party | ArenaKind::Job => (3_300, 4_500),
    }
}

/// The kinds that begin at the `minute` of the wall clock, which counts from midnight. The
/// original's schedule is in no data of the user; the hours are ours [U].
fn due(minute: u64) -> Option<ArenaKind> {
    match (minute / 60 % 24, minute % 60) {
        (_, 0 | 30) => Some(ArenaKind::Random),
        _ => None,
    }
}

/// The games of a round, as far as the user's data has an arena for them.
fn games(world: &World) -> impl Iterator<Item = ArenaGame> + '_ {
    let has = |game: &ArenaGame| world.refdata().arenas.contains_key(&(*game, 8));
    [ArenaGame::Score].into_iter().filter(has)
}

fn bits(world: &World) -> u16 {
    games(world).map(ArenaGame::bit).sum()
}

/// Players may register for a round of `kind` from now on. Whether they may: a kind has one
/// round at a time, and there is none without an arena in the user's data.
pub fn open(world: &mut World, kind: ArenaKind) -> bool {
    let games = bits(world);
    let opened = world.steps();
    let on = &mut world.state_mut::<Rounds>().on;
    if games == 0 || on.contains_key(&kind) {
        return false;
    }
    let entries = vec![];
    on.insert(kind, Round { opened, entries });
    tell_everybody(world, ArenaUpdate::Opens { kind, games });
    true
}

/// Whether players may register for `game` in a round of `kind` now.
pub(super) fn is_open(world: &World, kind: ArenaKind, game: ArenaGame) -> bool {
    let round = world.state::<Rounds>().on.get(&kind);
    let shuts = (times(kind).0 - SHUTS) * STEPS_PER_SECOND;
    round.is_some_and(|round| world.steps() < round.opened + shuts)
        && games(world).any(|its| its == game)
}

pub(super) fn is_registered(world: &World, id: u32) -> bool {
    let mut rounds = world.state::<Rounds>().on.values();
    rounds.any(|round| round.entries.iter().any(|(by, _)| *by == id))
}

pub(super) fn enter(world: &mut World, id: u32, kind: ArenaKind, game: ArenaGame) {
    let round = world.state_mut::<Rounds>().on.get_mut(&kind);
    round.expect("it is open").entries.push((id, game));
}

/// The character with the `id` in the store is registered no more; for what it was.
pub(super) fn withdraw(world: &mut World, id: u32) -> Option<ArenaKind> {
    let mut rounds = world.state_mut::<Rounds>().on.iter_mut();
    rounds.find_map(|(kind, round)| {
        let at = round.entries.iter().position(|(by, _)| *by == id)?;
        round.entries.remove(at);
        Some(*kind)
    })
}

fn tick(world: &mut World) {
    let now = world.steps();
    if tick::fires(now, STEPS_PER_SECOND) && bits(world) != 0 {
        let minute = Some(unix_now() / 60);
        let last = std::mem::replace(&mut world.state_mut::<Rounds>().minute, minute);
        let turned = minute.filter(|_| last.is_some() && last != minute);
        if let Some(kind) = turned.and_then(due) {
            open(world, kind);
        }
    }
    let on = world.state::<Rounds>().on.iter();
    let on: Vec<(ArenaKind, u64)> = on
        .map(|(kind, round)| (*kind, now - round.opened))
        .collect();
    for (kind, since) in on {
        if tick::fires(since, STEPS_PER_SECOND) {
            second(world, kind, since / STEPS_PER_SECOND);
        }
    }
}

/// The round of `kind` is so many seconds old.
fn second(world: &mut World, kind: ArenaKind, age: u64) {
    let (starts, ends) = times(kind);
    let unused = 0;
    if age == starts {
        start(world, kind);
    } else if age == ends {
        world.state_mut::<Rounds>().on.remove(&kind);
        game::end(world, kind);
        tell_everybody(world, ArenaUpdate::Ends { kind });
    } else if age + SHUTS == starts {
        tell_everybody(world, ArenaUpdate::Shuts { kind, unused });
        tell_everybody(world, ArenaUpdate::InFiveMinutes { kind, unused });
    } else if age + LAST_CALL == starts {
        tell_everybody(world, ArenaUpdate::InOneMinute { kind, unused });
    } else if age > 0 && age + SHUTS < starts && age % REMINDS == 0 {
        let games = bits(world);
        tell_everybody(world, ArenaUpdate::StaysOpen { kind, games });
    }
}

/// The teams come in. Who registered and may not come any more is told why, and who is not in
/// the game is left out.
fn start(world: &mut World, kind: ArenaKind) {
    let round = world.state_mut::<Rounds>().on.get_mut(&kind);
    let entries = std::mem::take(&mut round.expect("it starts").entries);
    let (starts, ends) = times(kind);
    let length = ends - starts;
    for its in games(world).collect::<Vec<_>>() {
        let here = entries.iter().filter(|(_, game)| *game == its);
        let here: Vec<u32> = here.filter_map(|(id, _)| uid_of(world, *id)).collect();
        if here.is_empty() {
            continue;
        }
        let mut players = vec![];
        for uid in here {
            match entry::may_come(world, uid, kind) {
                Ok(()) => {
                    let c = &world.player(uid).expect("it may come").character;
                    players.push((c.id, c.level));
                }
                Err(notice) => notify(world, uid, notice),
            }
        }
        let (matches, left) = teams::draw(players, world.chance());
        for id in left {
            let uid = uid_of(world, id).expect("it was just there");
            notify(world, uid, ArenaNotice::TooFew);
        }
        for teams in matches {
            game::begin(world, (kind, its), teams, length);
        }
        tell_everybody(world, ArenaUpdate::Gathers { kind, game: its });
    }
}

fn tell_everybody(world: &mut World, update: ArenaUpdate) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::ArenaUpdate(update));
}
