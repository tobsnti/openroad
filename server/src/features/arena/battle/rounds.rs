//! When there is a round, and what everybody is told of it.

use std::collections::BTreeMap;

use packets::agent::barena::{ArenaGame, ArenaKind, ArenaNotice, ArenaOffer, ArenaUpdate};
use packets::agent::job::Job;
use packets::Packet;

use super::{entry, game, notify, teams, uid_of};
use crate::clock::unix_now;
use crate::outfit::worn_suit;
use crate::registrar::Registrar;
use crate::tick::{self, Stage, STEPS_PER_SECOND};
use crate::timetable::{time_of_day, DAY};
use crate::tsv::{columns, lines};
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Rounds>();
    r.timer(Stage::Timers, tick);
}

const PLAN: &str = include_str!("../../../../data/arena_rounds.tsv");

pub(super) struct Rounds {
    /// Of each kind there is one at a time.
    on: BTreeMap<ArenaKind, Round>,
    /// When which kind comes round every day, in seconds after midnight.
    pub(super) plan: Vec<(ArenaKind, u64)>,
    /// The moment at which the plan was looked at last, in seconds since 1970.
    seen: Option<u64>,
}

impl Default for Rounds {
    fn default() -> Rounds {
        let row = |[kind, start]: [&str; 2]| {
            let kind = match kind {
                "random" => ArenaKind::Random,
                "party" => ArenaKind::Party,
                "guild" => ArenaKind::Guild,
                "job" => ArenaKind::Job,
                other => panic!("there are no rounds of `{other}`"),
            };
            (kind, time_of_day(start))
        };
        Rounds {
            on: BTreeMap::new(),
            plan: lines(PLAN).map(columns).map(row).collect(),
            seen: None,
        }
    }
}

struct Round {
    /// The step at which the teams come in.
    starts: u64,
    /// The first who registered in front.
    entries: Vec<Entry>,
}

impl Round {
    /// Whether players may register at the step `now`.
    fn is_open(&self, now: u64) -> bool {
        now + SHUTS * STEPS_PER_SECOND < self.starts
    }
}

pub(super) struct Entry {
    /// Who registered itself, its party or its guild, by the id in the store.
    pub(super) by: u32,
    pub(super) game: ArenaGame,
    /// Who shall come of the guild, by the ids in the store.
    pub(super) named: Vec<u32>,
}

/// Nobody may register any more so many seconds before the teams come in.
const SHUTS: u64 = 300;
const LAST_CALL: u64 = 60;
/// So often everybody is told that players may still register.
const REMINDS: u64 = 600;

/// How many seconds after players may register the teams come in, and when the round is over
/// [V Shard, _Schedule], as in the captures of all four kinds [V capture, peer vSRO].
const fn times(kind: ArenaKind) -> (u64, u64) {
    match kind {
        ArenaKind::Random => (600, 900),
        ArenaKind::Guild => (900, 2_400),
        ArenaKind::Party | ArenaKind::Job => (3_300, 4_500),
    }
}

/// The kinds that `plan` has begin after the moment `seen` and by the moment `now`.
fn due(plan: &[(ArenaKind, u64)], seen: u64, now: u64) -> Vec<ArenaKind> {
    let began = |start: u64| now - (now % DAY + DAY - start) % DAY;
    let due = plan.iter().filter(|(_, start)| began(*start) > seen);
    due.map(|(kind, _)| *kind).collect()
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
    let starts = world.steps() + times(kind).0 * STEPS_PER_SECOND;
    let on = &mut world.state_mut::<Rounds>().on;
    if games == 0 || on.contains_key(&kind) {
        return false;
    }
    let entries = vec![];
    on.insert(kind, Round { starts, entries });
    tell_everybody(world, ArenaUpdate::Opens { kind, games });
    true
}

/// The teams of the round of `kind` come in a minute from now, whatever the plan says. Whether
/// there is a round that would have taken longer.
pub fn hurry(world: &mut World, kind: ArenaKind) -> bool {
    let next = world.steps() + 1;
    let soon = next + LAST_CALL * STEPS_PER_SECOND;
    let round = world.state_mut::<Rounds>().on.get_mut(&kind);
    let Some(round) = round.filter(|round| round.starts > soon) else {
        return false;
    };
    let was_open = round.starts > next + SHUTS * STEPS_PER_SECOND;
    round.starts = soon;
    if was_open {
        tell_everybody(world, ArenaUpdate::Shuts { kind, unused: 0 });
    }
    true
}

/// Whether players may register for `game` in a round of `kind` now.
pub(super) fn is_open(world: &World, kind: ArenaKind, game: ArenaGame) -> bool {
    let round = world.state::<Rounds>().on.get(&kind);
    round.is_some_and(|round| round.is_open(world.steps())) && games(world).any(|its| its == game)
}

/// What the character with the `id` in the store can register for: of two rounds the one that
/// shuts first. The original names the one that opened last, and none once either has shut.
pub(super) fn offer(world: &World, id: u32) -> ArenaOffer {
    if is_registered(world, id) {
        return ArenaOffer::Registered;
    }
    let open = world.state::<Rounds>().on.iter();
    let open = open.filter(|(_, round)| round.is_open(world.steps()));
    let first = open.min_by_key(|(_, round)| round.starts);
    first.map_or(ArenaOffer::None, |(kind, _)| ArenaOffer::Open {
        kind: *kind,
        games: bits(world),
    })
}

pub(super) fn is_registered(world: &World, id: u32) -> bool {
    let mut rounds = world.state::<Rounds>().on.values();
    rounds.any(|round| round.entries.iter().any(|entry| entry.by == id))
}

pub(super) fn enter(world: &mut World, kind: ArenaKind, entry: Entry) {
    let round = world.state_mut::<Rounds>().on.get_mut(&kind);
    round.expect("it is open").entries.push(entry);
}

/// The character with the `id` in the store is registered no more; for what it was.
pub(super) fn withdraw(world: &mut World, id: u32) -> Option<ArenaKind> {
    let mut rounds = world.state_mut::<Rounds>().on.iter_mut();
    rounds.find_map(|(kind, round)| {
        let at = round.entries.iter().position(|entry| entry.by == id)?;
        round.entries.remove(at);
        Some(*kind)
    })
}

fn tick(world: &mut World) {
    let steps = world.steps();
    if tick::fires(steps, STEPS_PER_SECOND) && bits(world) != 0 {
        let now = unix_now();
        let rounds = world.state_mut::<Rounds>();
        let seen = rounds.seen.replace(now).unwrap_or(now);
        for kind in due(&rounds.plan, seen, now) {
            open(world, kind);
        }
    }
    let on = world.state::<Rounds>().on.iter();
    let ages = on.map(|(kind, round)| {
        (
            *kind,
            steps + times(*kind).0 * STEPS_PER_SECOND - round.starts,
        )
    });
    let ages: Vec<(ArenaKind, u64)> = ages.collect();
    for (kind, age) in ages {
        if tick::fires(age, STEPS_PER_SECOND) {
            second(world, kind, age / STEPS_PER_SECOND);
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
        // Who is on the way out of the arena is told nothing.
        tell_everybody(world, ArenaUpdate::Ends { kind });
        game::end(world, kind);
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

/// The teams come in. Who may not come any more is told why, and who is not in the game is left
/// out.
fn start(world: &mut World, kind: ArenaKind) {
    let round = world.state_mut::<Rounds>().on.get_mut(&kind);
    let entries = std::mem::take(&mut round.expect("it starts").entries);
    let (starts, ends) = times(kind);
    let length = ends - starts;
    for its in games(world).collect::<Vec<_>>() {
        let entries = entries.iter().filter(|entry| entry.game == its);
        let crews: Vec<Vec<u32>> = entries
            .map(|entry| entry::crew(world, kind, entry))
            .collect();
        if crews.iter().all(Vec::is_empty) {
            continue;
        }
        let crews = crews.into_iter().map(|crew| {
            let come = crew.into_iter().filter_map(|uid| comes(world, uid, kind));
            come.collect::<Vec<_>>()
        });
        let crews: Vec<Vec<(u32, u8)>> = crews.collect();
        let (matches, left) = match kind {
            ArenaKind::Random => teams::draw(crews.concat(), teams::average, world.chance()),
            ArenaKind::Party | ArenaKind::Guild => teams::pair(crews, world.chance()),
            ArenaKind::Job => {
                let robs = |(id, _): &(u32, u8)| {
                    let c = &world.player_of(*id).expect("it may come").1.character;
                    worn_suit(world.refdata(), c) == Some(Job::Thief)
                };
                let (thieves, others) = crews.concat().into_iter().partition(robs);
                teams::split([others, thieves], world.chance())
            }
        };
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

/// The character `uid`, by its id in the store with the highest level it ever had, if it may
/// come into an arena now. If not it is told why.
fn comes(world: &mut World, uid: u32, kind: ArenaKind) -> Option<(u32, u8)> {
    if let Err(notice) = entry::may_come(world, uid, kind) {
        notify(world, uid, notice);
        return None;
    }
    let c = &world.player(uid)?.character;
    Some((c.id, c.max_level))
}

fn tell_everybody(world: &mut World, update: ArenaUpdate) {
    let everyone: Vec<SessionId> = world.players().map(|(_, p)| p.session).collect();
    world.broadcast(&everyone, Packet::ArenaUpdate(update));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A round begins once, however often somebody looks, and more than one may begin at once.
    #[test]
    fn the_plan_comes_round_every_day() {
        let plan = Rounds::default().plan;
        let at = |day: u64, time| day * DAY + time_of_day(time);
        let between = |seen, now| due(&plan, seen, now);
        assert_eq!(between(at(9, "15:59"), at(9, "16:00") - 1), []);
        let both = [ArenaKind::Guild, ArenaKind::Job];
        assert_eq!(between(at(9, "15:59"), at(9, "16:00")), both);
        assert_eq!(between(at(9, "16:00"), at(9, "16:01")), []);
        let night = between(at(9, "17:31"), at(10, "09:30"));
        assert_eq!(night, [ArenaKind::Random]);
    }
}
