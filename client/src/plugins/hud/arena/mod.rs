//! Battle Arena: the fight the player is in, as the server tells it (0x34D2), and what stands on
//! the screen meanwhile.
//!
//! Idea: the original has a window for each part of the news and lets each keep its own share.
//! Here [`ArenaState`] keeps the fight, and what is shown follows from it.

use std::time::Duration;

use bevy::prelude::*;
use packets::agent::barena::{
    ArenaGame, ArenaKind, ArenaNotice, ArenaOutcome, ArenaRank, ArenaUpdate,
};

use crate::plugins::hud::hitcount::PointsEarned;
use crate::plugins::hud::match_clock::MatchClock;
use crate::scenes::SceneState;

mod digits;
mod result;
mod scoreboard;

#[derive(Resource, Default)]
pub struct ArenaState {
    /// The last round that gathered its teams. Everybody hears of it.
    round: Option<(ArenaKind, ArenaGame)>,
    /// The fight of the player itself, from its first second until everybody leaves.
    fight: Option<Fight>,
}

struct Fight {
    kind: ArenaKind,
    game: ArenaGame,
    /// The points of the team A and of the team B.
    points: (u32, u32),
    /// Who has most points, the best first.
    best: Vec<ArenaRank>,
    /// What it was worth. Comes in its last seconds, and goes when the player has read it.
    reward: Option<Reward>,
}

struct Reward {
    outcome: ArenaOutcome,
    coins: u8,
    skill_exp: u32,
}

impl Fight {
    fn new((kind, game): (ArenaKind, ArenaGame)) -> Self {
        Self {
            kind,
            game,
            points: (0, 0),
            best: Vec::new(),
            reward: None,
        }
    }
}

impl ArenaState {
    fn hears(&mut self, update: &ArenaUpdate) {
        match update {
            ArenaUpdate::Gathers { kind, game } => self.round = Some((*kind, *game)),
            ArenaUpdate::Fights { .. } => self.fight = self.round.map(Fight::new),
            ArenaUpdate::Ends { kind } => {
                self.round.take_if(|(round, _)| round == kind);
                self.fight.take_if(|fight| fight.kind == *kind);
            }
            ArenaUpdate::Rewards {
                outcome,
                coins,
                skill_exp,
                ..
            } => {
                if let Some(fight) = &mut self.fight {
                    fight.reward = Some(Reward {
                        outcome: *outcome,
                        coins: *coins,
                        skill_exp: *skill_exp,
                    });
                }
            }
            ArenaUpdate::Notice { notice } => self.notes(notice),
            _ => {}
        }
    }

    fn notes(&mut self, notice: &ArenaNotice) {
        // Who comes back into a running fight hears of it by the clock first.
        if let ArenaNotice::Clock { kind, game, .. } = notice {
            self.fight.get_or_insert_with(|| Fight::new((*kind, *game)));
        }
        let Some(fight) = &mut self.fight else {
            return;
        };
        match notice {
            ArenaNotice::Score { a, b, best } => {
                fight.points = (*a, *b);
                fight.best.clone_from(best);
            }
            ArenaNotice::FlagScore { a, b } => fight.points = (*a, *b),
            _ => {}
        }
    }
}

fn hear(
    mut updates: MessageReader<ArenaUpdate>,
    mut state: ResMut<ArenaState>,
    mut clock: ResMut<MatchClock>,
) {
    for update in updates.read() {
        let fought = state.fight.is_some();
        state.hears(update);
        if let Some(left) = left(update) {
            clock.start(left);
        }
        if fought && state.fight.is_none() {
            clock.stop();
        }
    }
}

/// What the player earns stands over it for a moment, as a blow does.
fn show_points(mut updates: MessageReader<ArenaUpdate>, mut earned: MessageWriter<PointsEarned>) {
    for update in updates.read() {
        if let ArenaUpdate::Notice {
            notice: ArenaNotice::Points { points },
        } = update
        {
            earned.write(PointsEarned(*points));
        }
    }
}

/// How long the fight still lasts, if `update` tells it.
fn left(update: &ArenaUpdate) -> Option<Duration> {
    let left = match update {
        ArenaUpdate::Fights { length_ms } => *length_ms,
        ArenaUpdate::Notice {
            notice:
                ArenaNotice::Clock {
                    length_ms,
                    elapsed_ms,
                    ..
                },
        } => length_ms.saturating_sub(*elapsed_ms),
        _ => return None,
    };
    Some(Duration::from_millis(left.into()))
}

fn forget(mut state: ResMut<ArenaState>, mut clock: ResMut<MatchClock>) {
    *state = default();
    clock.stop();
}

pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ArenaState>()
            .add_systems(Update, (hear, show_points))
            .add_systems(OnExit(SceneState::GameWorld), forget)
            .add_plugins((scoreboard::ArenaScoreboardPlugin, result::ArenaResultPlugin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::barena::ArenaSide;

    fn hears(state: &mut ArenaState, updates: impl IntoIterator<Item = ArenaUpdate>) {
        for update in updates {
            state.hears(&update);
        }
    }

    fn points(state: &ArenaState) -> Option<(u32, u32)> {
        state.fight.as_ref().map(|fight| fight.points)
    }

    fn told(notice: ArenaNotice) -> ArenaUpdate {
        ArenaUpdate::Notice { notice }
    }

    /// Everybody hears that a round gathers and ends, but only who fights has points.
    #[test]
    fn a_fight_lasts_from_its_start_to_the_end_of_its_round() {
        let (kind, game) = (ArenaKind::Random, ArenaGame::Score);
        let mut state = ArenaState::default();
        hears(&mut state, [ArenaUpdate::Gathers { kind, game }]);
        assert_eq!(points(&state), None);
        let score = ArenaNotice::Score {
            a: 12,
            b: 6,
            best: vec![ArenaRank {
                team: ArenaSide::byte(Some(ArenaSide::A)),
                name: "Ab".into(),
                points: 12,
            }],
        };
        let length_ms = 300_000;
        hears(&mut state, [ArenaUpdate::Fights { length_ms }, told(score)]);
        assert_eq!(points(&state), Some((12, 6)));
        let other = ArenaKind::Job;
        hears(&mut state, [ArenaUpdate::Ends { kind: other }]);
        assert!(state.fight.is_some(), "another round ended");
        hears(&mut state, [ArenaUpdate::Ends { kind }]);
        assert!(state.fight.is_none() && state.round.is_none());
    }

    #[test]
    fn the_clock_brings_a_fight_that_runs_already() {
        let (kind, game) = (ArenaKind::Guild, ArenaGame::Flag);
        let clock = ArenaNotice::Clock {
            length_ms: 2,
            elapsed_ms: 1,
            kind,
            game,
        };
        let mut state = ArenaState::default();
        let score = ArenaNotice::FlagScore { a: 1000, b: 1 };
        hears(&mut state, [told(score.clone())]);
        assert_eq!(points(&state), None);
        hears(&mut state, [told(clock.clone()), told(score), told(clock)]);
        assert_eq!(points(&state), Some((1000, 1)));
    }
}
