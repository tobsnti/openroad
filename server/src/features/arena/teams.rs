//! Who meets whom: the teams of the matches that a round has [F OpenVSRO, e404152d5].

use std::cmp::Reverse;

use fastrand::Rng;
use packets::agent::barena::ArenaSide;

/// Who comes into one match, and into which arena.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Teams {
    /// How many characters a team has places for there: 8, 16 or 32.
    pub(super) size: u8,
    /// Whose monsters there are ([`crate::arena::ArenaMonsters::levels`]).
    pub(super) levels: u8,
    /// The characters by their ids in the store.
    pub(super) members: Vec<(u32, ArenaSide)>,
}

/// Which of six groups of levels `level` is in, 1 the lowest, 0 for one below them all.
pub(super) fn group(level: u32) -> u8 {
    const FROM: [u32; 6] = [20, 36, 51, 66, 81, 91];
    FROM.partition_point(|from| *from <= level) as u8
}

/// The matches of a round in which everybody registers alone, between `players`, by their ids
/// in the store with their levels, and who is left over.
///
/// The best meet the best: of the players by their levels each sixteen have a match. The last
/// may have fewer, but not an odd number, and at least four, or eight where the levels are 51
/// on average.
pub(super) fn draw(mut players: Vec<(u32, u8)>, chance: &mut Rng) -> (Vec<Teams>, Vec<u32>) {
    const MOST: usize = 16;
    players.sort_by_key(|(_, level)| Reverse(*level));
    let (mut matches, mut left) = (vec![], vec![]);
    for players in players.chunks(MOST) {
        let (odd, even) = players.split_at(players.len() % 2);
        let sum: u32 = even.iter().map(|(_, level)| u32::from(*level)).sum();
        let levels = group(sum / even.len().max(1) as u32);
        let least = if levels <= 2 { 4 } else { 8 };
        if even.len() < least {
            left.extend(players.iter().map(|(id, _)| *id));
            continue;
        }
        left.extend(odd.iter().map(|(id, _)| *id));
        // Of each four the two in the middle are a team, so that the levels even out.
        let first = chance.bool();
        let side = |at: usize| match matches!(at % 4, 0 | 3) == first {
            true => ArenaSide::A,
            false => ArenaSide::B,
        };
        let members = even.iter().enumerate();
        matches.push(Teams {
            size: 8,
            levels,
            members: members.map(|(at, (id, _))| (*id, side(at))).collect(),
        });
    }
    (matches, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_are_in_six_groups() {
        let of = [19, 20, 35, 36, 50, 51, 65, 66, 80, 81, 90, 91, 140].map(group);
        assert_eq!(of, [0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]);
    }

    /// Of nineteen the best sixteen have a match, and of the other three the first is left
    /// over; two are too few.
    #[test]
    fn the_best_meet_the_best() {
        let players = (0..19).map(|id| (id, 100 - id as u8)).collect();
        let (matches, left) = draw(players, &mut Rng::with_seed(1));
        let [one] = &matches[..] else {
            panic!("{matches:?}")
        };
        let side = |side| one.members.iter().filter(move |(_, its)| *its == side);
        assert_eq!((one.size, one.levels, one.members.len()), (8, 6, 16));
        assert_eq!(
            [ArenaSide::A, ArenaSide::B].map(|its| side(its).count()),
            [8, 8]
        );
        let first: Vec<ArenaSide> = one.members[..4].iter().map(|(_, side)| *side).collect();
        assert!(first[0] == first[3] && first[1] == first[2] && first[0] != first[1]);
        assert_eq!(left, [16, 17, 18]);
    }

    #[test]
    fn from_level_51_a_match_needs_eight() {
        let of = |count: u32, level| {
            draw(
                (0..count).map(|id| (id, level)).collect(),
                &mut Rng::with_seed(1),
            )
        };
        assert_eq!(of(4, 50).0.len(), 1);
        assert_eq!(of(3, 50), (vec![], vec![0, 1, 2]));
        assert_eq!(of(7, 51), (vec![], (0..7).collect()));
        let (matches, left) = of(9, 51);
        assert_eq!((matches[0].members.len(), left), (8, vec![0]));
    }
}
