//! Where many players hunt, the monsters come back sooner.
//!
//! The data has hives for that ([`RefHive::by_players`]). Every half a minute the players
//! at their nests are counted, and the more there are for the monsters of a hive, the
//! shorter are the delays of its nests. That goes by the counts of two minutes, so a crowd
//! has to stay. All of this is [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;
use std::mem::replace;

use sro_textdata::nest::RefHive;

use crate::layer::Layer;
use crate::nest::Nest;
use crate::sight::{square, Square};
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

/// The steps from one count to the next.
pub(super) const EVERY: u64 = 30 * STEPS_PER_SECOND;

/// How many players are in each square.
pub(super) type Players = BTreeMap<Square, u32>;

pub(super) fn players(world: &World) -> Players {
    let mut players = Players::new();
    for (_, player) in world.players() {
        *players
            .entry(square(player.character.position))
            .or_default() += 1;
    }
    players
}

/// The hives for crowds in `layer`, which has `nests`, by their ids.
pub(super) fn of(layer: Layer, nests: &[Nest]) -> BTreeMap<u32, Crowd> {
    let mut crowds = BTreeMap::new();
    for (at, nest) in nests.iter().enumerate() {
        if let Some(hive) = nest.crowd {
            let crowd = crowds.entry(hive.id).or_insert_with(|| Crowd::empty(hive));
            let place = square(nest.position.in_layer(layer));
            crowd.nests.insert(at, place);
            crowd.monsters += nest.count;
        }
    }
    crowds
}

/// The players at the nests of a hive.
pub(super) struct Crowd {
    hive: RefHive,
    /// The nests by their index, and the square of each.
    nests: BTreeMap<usize, Square>,
    /// The most monsters that all of them have at a time.
    monsters: u32,
    /// The first of two counts, until the second is there.
    first: Option<u32>,
    /// The mean of the last two.
    mean: u32,
    /// By how many percent the delays are shorter.
    percent: u32,
}

impl Crowd {
    fn empty(hive: RefHive) -> Crowd {
        Crowd {
            hive,
            nests: BTreeMap::new(),
            monsters: 0,
            first: None,
            mean: 0,
            percent: 0,
        }
    }

    /// Whether nest `at` is one of its nests.
    pub(super) fn has(&self, at: usize) -> bool {
        self.nests.contains_key(&at)
    }

    /// Counts those of `players` in the square of each nest. Whether that changes the delays.
    pub(super) fn count(&mut self, players: &Players) -> bool {
        let squares = self.nests.values();
        let here: u32 = squares.filter_map(|square| players.get(square)).sum();
        let Some(first) = self.first.take() else {
            self.first = Some(here);
            return false;
        };
        let mean = (first + here) / 2;
        let before = replace(&mut self.mean, mean);
        let step = self.monsters as f32 / self.hive.monsters_per_player;
        let steps = (before + mean) / 2;
        let steps = steps.checked_div(step as u32).unwrap_or(0);
        let percent = (self.hive.speed_step * steps).min(self.hive.speed_most);
        replace(&mut self.percent, percent) != percent
    }

    /// What is left of a delay of `steps`. The part of a second at its end is not the nest's:
    /// it is how long the original takes to look.
    pub(super) fn shorten(&self, steps: u64) -> u64 {
        let look = steps % STEPS_PER_SECOND;
        let left = 100_u32.saturating_sub(self.percent);
        (steps - look) * u64::from(left) / 100 + look
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Position;

    /// The nest has 60 monsters, 20 for each player, so three players are a step of 30 %.
    #[test]
    fn a_crowd_shortens_the_delays_when_it_stays() {
        let place = Position::at(25_000, 100.0, 0.0, 100.0);
        let mut crowd = Crowd {
            nests: BTreeMap::from([(0, square(place))]),
            monsters: 60,
            ..Crowd::empty(RefHive {
                id: 1,
                by_players: 1,
                count: 0,
                monsters_per_player: 20.0,
                speed_step: 30,
                speed_most: 80,
                world: 1,
                hatches: 1,
            })
        };
        let percents = [6, 6, 6, 6, 20, 20, 0, 0, 0, 0].map(|players| {
            crowd.count(&Players::from([(square(place), players)]));
            crowd.percent
        });
        assert_eq!(percents, [0, 30, 30, 60, 60, 80, 80, 80, 80, 0]);
    }
}
