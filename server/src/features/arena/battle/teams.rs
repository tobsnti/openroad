//! Who meets whom: the teams of the matches that a round has [F OpenVSRO, e404152d5].

use std::cmp::Reverse;

use fastrand::Rng;
use packets::agent::barena::ArenaSide;

/// Who comes into one match, and into which arena.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Teams {
    /// How many characters a team has places for there: 8, 16 or 32.
    pub(super) size: u8,
    /// Whose monsters there are ([`crate::arena::ArenaMonsters::levels`]).
    pub(crate) levels: u8,
    /// The characters by their ids in the store.
    pub(crate) members: Vec<(u32, ArenaSide)>,
}

/// Characters by their ids in the store, with the highest level each ever had.
type Players = Vec<(u32, u8)>;

impl Teams {
    /// `teams` meet in the smallest arena that has a place for each, and which gate is whose
    /// is chance. The monsters are for what `level` makes of all levels.
    fn meet(teams: [&[(u32, u8)]; 2], level: Level, chance: &mut Rng) -> Teams {
        let all = teams.concat();
        let sides = match chance.bool() {
            true => [ArenaSide::A, ArenaSide::B],
            false => [ArenaSide::B, ArenaSide::A],
        };
        let members = teams.into_iter().zip(sides);
        let members = members.flat_map(|(team, side)| team.iter().map(move |(id, _)| (*id, side)));
        Teams {
            size: match all.len() {
                ..=16 => 8,
                17..=32 => 16,
                _ => 32,
            },
            levels: group(level(&all)),
            members: members.collect(),
        }
    }
}

/// The one level that counts for a match between such players.
type Level = fn(&[(u32, u8)]) -> u32;

pub(super) fn average(players: &[(u32, u8)]) -> u32 {
    let sum: u32 = players.iter().map(|(_, level)| u32::from(*level)).sum();
    sum / players.len() as u32
}

pub(crate) fn highest(players: &[(u32, u8)]) -> u32 {
    let levels = players.iter().map(|(_, level)| u32::from(*level));
    levels.max().unwrap_or(0)
}

/// Which of six groups of levels `level` is in, 1 the lowest, 0 for one below them all.
fn group(level: u32) -> u8 {
    const FROM: [u32; 6] = [20, 36, 51, 66, 81, 91];
    FROM.partition_point(|from| *from <= level) as u8
}

fn best_first(players: &mut Players) {
    players.sort_by_key(|(_, level)| Reverse(*level));
}

fn ids(players: &[(u32, u8)]) -> impl Iterator<Item = u32> + '_ {
    players.iter().map(|(id, _)| *id)
}

/// The matches of a round in which everybody registers alone, between `players`, and who is
/// left over.
///
/// The best meet the best: of the players by their levels each sixteen have a match. The last
/// may have fewer, but not an odd number, and at least four, or eight from the `level` 51 on.
pub(crate) fn draw(mut players: Players, level: Level, chance: &mut Rng) -> (Vec<Teams>, Vec<u32>) {
    const MOST: usize = 16;
    best_first(&mut players);
    let (mut matches, mut left) = (vec![], vec![]);
    for players in players.chunks(MOST) {
        let (odd, even) = players.split_at(players.len() % 2);
        // Of each four the two in the middle are a team, so that the levels even out.
        let outer = |at: usize| matches!(at % 4, 0 | 3);
        let (one, other): (Vec<_>, Vec<_>) =
            even.iter().enumerate().partition(|(at, _)| outer(*at));
        let [one, other] = [one, other]
            .map(|team| -> Players { team.into_iter().map(|(_, player)| *player).collect() });
        if even.is_empty() {
            left.extend(ids(odd));
            continue;
        }
        let teams = Teams::meet([&one, &other], level, chance);
        let least = if teams.levels <= 2 { 4 } else { 8 };
        if even.len() < least {
            left.extend(ids(players));
        } else {
            left.extend(ids(odd));
            matches.push(teams);
        }
    }
    (matches, left)
}

/// The matches of a round between `crews`, each a party or those that come of a guild, and who
/// is left over: by the highest level in each the best meets the next.
pub(super) fn pair(mut crews: Vec<Players>, chance: &mut Rng) -> (Vec<Teams>, Vec<u32>) {
    crews.retain(|crew| !crew.is_empty());
    crews.sort_by_key(|crew| Reverse(crew.iter().map(|(_, level)| *level).max()));
    let pairs = crews.chunks_exact(2);
    let left = ids(&pairs.remainder().concat()).collect();
    let matches = pairs.map(|pair| Teams::meet([&pair[0], &pair[1]], average, chance));
    (matches.collect(), left)
}

/// The matches of a round between the two sides of the jobs, the traders and the hunters in
/// front, and who is left over. The best meet the best, in teams as big as there are players
/// for on both sides, but of two only up to level 50.
pub(super) fn split(mut sides: [Players; 2], chance: &mut Rng) -> (Vec<Teams>, Vec<u32>) {
    sides.iter_mut().for_each(best_first);
    let [mut hunters, mut thieves] = sides.each_ref().map(Vec::as_slice);
    let mut matches = vec![];
    for size in [32, 16, 8, 4, 2] {
        while hunters.len() >= size && thieves.len() >= size {
            if size == 2 && hunters[0].1 > 50 {
                break;
            }
            let (these, those);
            (these, hunters) = hunters.split_at(size);
            (those, thieves) = thieves.split_at(size);
            matches.push(Teams::meet([these, those], average, chance));
        }
    }
    let left = ids(hunters).chain(ids(thieves)).collect();
    (matches, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `count` players from the id `first` on, all of `level`.
    fn of(first: u32, count: u32, level: u8) -> Players {
        (first..first + count).map(|id| (id, level)).collect()
    }

    /// The size and the levels of each match, and who is in its teams, that with the lowest id
    /// first.
    fn shown(matches: &[Teams]) -> Vec<(u8, u8, [Vec<u32>; 2])> {
        let shown = matches.iter().map(|teams| {
            let mut sides = [ArenaSide::A, ArenaSide::B].map(|side| {
                let its = teams.members.iter().filter(|(_, its)| *its == side);
                let mut its: Vec<u32> = its.map(|(id, _)| *id).collect();
                its.sort_unstable();
                its
            });
            sides.sort();
            (teams.size, teams.levels, sides)
        });
        shown.collect()
    }

    #[test]
    fn the_levels_are_in_six_groups() {
        let of = [19, 20, 35, 36, 50, 51, 65, 66, 80, 81, 90, 91, 140].map(group);
        assert_eq!(of, [0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]);
    }

    /// Of nineteen the best sixteen have a match, and the other three are too few: one is odd.
    #[test]
    fn who_registers_alone_meets_the_next_best() {
        let players = (0..19).map(|id| (id, 100 - id as u8)).collect();
        let (matches, left) = draw(players, average, &mut Rng::with_seed(1));
        let outer = vec![0, 3, 4, 7, 8, 11, 12, 15];
        let inner = vec![1, 2, 5, 6, 9, 10, 13, 14];
        assert_eq!(shown(&matches), [(8, 6, [outer, inner])]);
        assert_eq!(left, [16, 17, 18]);
    }

    #[test]
    fn from_level_51_a_match_needs_eight() {
        let drawn = |count, level| draw(of(0, count, level), average, &mut Rng::with_seed(1));
        assert_eq!(drawn(4, 50).0.len(), 1);
        assert_eq!(drawn(3, 50), (vec![], vec![0, 1, 2]));
        assert_eq!(drawn(7, 51), (vec![], (0..7).collect()));
        let (matches, left) = drawn(9, 51);
        assert_eq!((matches[0].members.len(), left), (8, vec![0]));
    }

    #[test]
    fn a_game_may_go_by_the_highest_level() {
        let players = || [of(0, 1, 51), of(1, 5, 40)].concat();
        let drawn = |level| draw(players(), level, &mut Rng::with_seed(1)).0;
        assert_eq!(drawn(average).len(), 1);
        assert_eq!(drawn(highest), []);
    }

    /// The highest level of a party decides whom it meets. Nobody of the second one may come.
    #[test]
    fn parties_and_guilds_meet_as_they_are() {
        let crews = vec![
            of(0, 5, 30),
            vec![],
            of(10, 6, 80),
            of(20, 7, 50),
            of(30, 9, 90),
        ];
        let (matches, left) = pair(crews, &mut Rng::with_seed(1));
        let ids = |first: u32, count: u32| (first..first + count).collect::<Vec<u32>>();
        let first = (8, 5, [ids(10, 6), ids(30, 9)]);
        let second = (8, 2, [ids(0, 5), ids(20, 7)]);
        assert_eq!(shown(&matches), [first, second]);
        assert!(left.is_empty());
        let guilds = vec![of(0, 10, 60), of(20, 10, 60), of(40, 10, 40)];
        let (matches, left) = pair(guilds, &mut Rng::with_seed(1));
        assert_eq!(shown(&matches), [(16, 3, [ids(0, 10), ids(20, 10)])]);
        assert_eq!(left, ids(40, 10));
    }

    /// Of 21 hunters and 22 thieves sixteen, four and none meet: the last are too good for two.
    #[test]
    fn hunters_and_thieves_meet_in_equal_numbers() {
        let sides = [of(0, 22, 60), of(100, 23, 60)];
        let (matches, left) = split(sides, &mut Rng::with_seed(1));
        let sizes = matches
            .iter()
            .map(|teams| (teams.size, teams.members.len()));
        assert_eq!(sizes.collect::<Vec<_>>(), [(16, 32), (8, 8)]);
        assert_eq!(left, [20, 21, 120, 121, 122]);
        let sides = [of(0, 3, 50), of(100, 2, 90)];
        let (matches, left) = split(sides, &mut Rng::with_seed(1));
        assert_eq!(shown(&matches), [(8, 4, [vec![0, 1], vec![100, 101]])]);
        assert_eq!(left, [2]);
    }
}
