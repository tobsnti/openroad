//! What the player, an apprentice, puts by of what it hunts, and what others of its academy gave
//! it [F OpenVSRO, e404152d5]. Both are points with a day to run, and
//! `hud::magic_state_board` has an icon for each.

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::academy_savings::{
    AcademyGift, AcademyGiftTime, AcademyGifts, AcademySavings, AcademySavingsTime,
};
use packets::agent::ingame::ReceiveExperience;

use super::news::{GIFT, LEADER_AWAY, SAVINGS_OVER};
use super::AcademyRoster;
use crate::plugins::net::news::{News, NewsTeller};

/// How long savings grow, and how long a gift lasts.
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How old savings must be to be shared.
const AN_HOUR: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointsFrom {
    /// The player saved them.
    Savings,
    /// The member with this id gave them.
    Gift(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct Points {
    pub from: PointsFrom,
    pub points: u32,
    /// When their day is over, on the clock of [`Time`].
    pub over: Duration,
}

impl Points {
    pub fn left(&self, now: Duration) -> Duration {
        self.over.saturating_sub(now)
    }

    /// How much of their day is left, from 1 to 0.
    pub fn part_left(&self, now: Duration) -> f32 {
        self.left(now).div_duration_f32(A_DAY)
    }

    /// Whether they are an hour old.
    pub fn can_be_shared(&self, now: Duration) -> bool {
        self.left(now) + AN_HOUR <= A_DAY
    }
}

/// The points of the player, in the order in which they came.
#[derive(Resource, Default, Debug)]
pub struct AcademyPoints(pub Vec<Points>);

impl AcademyPoints {
    pub fn get(&self, from: PointsFrom) -> Option<&Points> {
        self.0.iter().find(|points| points.from == from)
    }

    fn get_mut(&mut self, from: PointsFrom) -> Option<&mut Points> {
        self.0.iter_mut().find(|points| points.from == from)
    }

    /// Takes the place of what the player has from there.
    fn set(&mut self, from: PointsFrom, points: u32, over: Duration) {
        let new = Points { from, points, over };
        match self.get_mut(from) {
            Some(old) => *old = new,
            None => self.0.push(new),
        }
    }

    fn set_gift(&mut self, gift: &AcademyGift, now: Duration) {
        let over = now + minutes(gift.minutes_left);
        self.set(PointsFrom::Gift(gift.member_id), gift.points, over);
    }

    fn end(&mut self, from: PointsFrom) {
        self.0.retain(|points| points.from != from);
    }
}

fn minutes(count: u32) -> Duration {
    Duration::from_secs(60 * u64::from(count))
}

/// The server tells nothing of what ends as a member goes: its gift, and all the points of who
/// goes itself.
pub(super) fn end_with_members(roster: Res<AcademyRoster>, mut all: ResMut<AcademyPoints>) {
    all.0.retain(|points| match points.from {
        PointsFrom::Savings => roster.0.is_some(),
        PointsFrom::Gift(giver) => roster.by_id(giver).is_some(),
    });
}

/// 0x3C82, 0x3C86, 0xB483, 0x3C87, and what a kill changes, at the end of 0x3056.
pub(super) fn on_academy_points(
    mut savings: MessageReader<AcademySavings>,
    mut gifts: MessageReader<AcademyGifts>,
    mut savings_times: MessageReader<AcademySavingsTime>,
    mut gift_times: MessageReader<AcademyGiftTime>,
    mut gains: MessageReader<ReceiveExperience>,
    roster: Res<AcademyRoster>,
    time: Res<Time>,
    mut all: ResMut<AcademyPoints>,
    mut news: NewsTeller,
) {
    let now = time.elapsed();
    for savings in savings.read() {
        match *savings {
            AcademySavings::Begun {
                minutes_left,
                points,
            }
            | AcademySavings::Going {
                minutes_left,
                points,
            } => all.set(PointsFrom::Savings, points, now + minutes(minutes_left)),
            AcademySavings::TimeOver { points, .. } => {
                all.set(PointsFrom::Savings, points, now);
                news.tell(News(SAVINGS_OVER, Vec::new()));
            }
            AcademySavings::Passed | AcademySavings::Outgrown | AcademySavings::Gone => {
                all.end(PointsFrom::Savings);
            }
            AcademySavings::Other { kind } => {
                info!("academy: nothing reads the kind {kind} of 0x3C82 yet");
            }
        }
    }
    for gifts in gifts.read() {
        match gifts {
            AcademyGifts::Given { gifts } => {
                for gift in gifts {
                    all.set_gift(gift, now);
                    if let Some(giver) = roster.by_id(gift.member_id) {
                        news.tell(News(GIFT, vec![giver.name.clone()]));
                    }
                }
            }
            AcademyGifts::Kept { gifts } => {
                for gift in gifts {
                    all.set_gift(gift, now);
                }
            }
            AcademyGifts::Spent { gifts }
            | AcademyGifts::Outgrown { gifts }
            | AcademyGifts::Gone { gifts } => {
                for gift in gifts {
                    all.end(PointsFrom::Gift(gift.member_id));
                }
            }
            AcademyGifts::LeaderAway => news.tell(News(LEADER_AWAY, Vec::new())),
            AcademyGifts::Other { kind } => {
                info!("academy: nothing reads the kind {kind} of 0xB483 yet");
            }
        }
    }
    let savings_times = savings_times.read();
    let savings_times = savings_times.map(|time| (PointsFrom::Savings, time.minutes_left));
    let gift_times = gift_times.read();
    let gift_times = gift_times.map(|time| (PointsFrom::Gift(time.member_id), time.minutes_left));
    for (from, minutes_left) in savings_times.chain(gift_times) {
        if let Some(points) = all.get_mut(from) {
            points.over = now + minutes(minutes_left);
        }
    }
    for gain in gains.read() {
        let savings = gain.cumulated.map(|left| (PointsFrom::Savings, left));
        let gift = gain.accumulated;
        let gift = gift.map(|(giver, left)| (PointsFrom::Gift(giver), left));
        for (from, left) in savings.into_iter().chain(gift) {
            if let Some(points) = all.get_mut(from) {
                points.points = left;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::academy::{
        AcademyUpdate, ACADEMY_APPRENTICE, ACADEMY_LEADER, ACADEMY_LEFT,
    };

    use super::*;
    use crate::plugins::net::academy::tests::{academy, academy_app, member, told};

    /// The player is the leader, and the member 2 is an apprentice.
    fn app() -> App {
        let mut app = academy_app();
        let me = member(1, "Me", ACADEMY_LEADER);
        let apprentice = member(2, "Kid", ACADEMY_APPRENTICE);
        app.insert_resource(AcademyRoster(Some(academy(vec![me, apprentice]))));
        app
    }

    /// What the player has, and for how many minutes.
    fn all(app: &App) -> Vec<(PointsFrom, u32, u64)> {
        let now = app.world().resource::<Time>().elapsed();
        let points = app.world().resource::<AcademyPoints>().0.iter();
        points
            .map(|p| (p.from, p.points, p.left(now).as_secs() / 60))
            .collect()
    }

    fn wait(app: &mut App, count: u32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(minutes(count));
    }

    fn a_kill(cumulated: Option<u32>, accumulated: Option<(u32, u32)>) -> ReceiveExperience {
        ReceiveExperience {
            exp_origin: 9,
            experience: 100,
            sp_exp: 10,
            flags: 0,
            cumulated,
            accumulated,
            stat_points: None,
        }
    }

    #[test]
    fn savings_grow_until_the_player_shares_them() {
        let mut app = app();
        app.world_mut().write_message(AcademySavings::Begun {
            minutes_left: 1440,
            points: 0,
        });
        app.world_mut().write_message(a_kill(Some(10), None));
        app.update();
        assert_eq!(all(&app), [(PointsFrom::Savings, 10, 1440)]);

        for (after, can_be_shared) in [(59, false), (1, true)] {
            wait(&mut app, after);
            let now = app.world().resource::<Time>().elapsed();
            let points = app.world().resource::<AcademyPoints>();
            let savings = points.get(PointsFrom::Savings).unwrap();
            assert_eq!(savings.can_be_shared(now), can_be_shared);
        }
        assert_eq!(all(&app), [(PointsFrom::Savings, 10, 1380)]);

        app.world_mut().write_message(AcademySavings::Passed);
        app.update();
        assert!(all(&app).is_empty());
    }

    /// The server says nothing of the gift as the member goes.
    #[test]
    fn a_gift_lasts_as_long_as_its_giver_is_a_member() {
        let mut app = app();
        let gift = AcademyGift {
            minutes_left: 1440,
            member_id: 2,
            points: 40,
        };
        let gifts = vec![gift];
        app.world_mut().write_message(AcademyGifts::Given { gifts });
        app.world_mut().write_message(a_kill(None, Some((2, 30))));
        app.update();
        assert_eq!(told(&app), ["Received accumulated buff from [Kid]."]);
        assert_eq!(all(&app), [(PointsFrom::Gift(2), 30, 1440)]);

        app.world_mut().write_message(AcademyGiftTime {
            minutes_left: 10,
            member_id: 2,
        });
        app.update();
        assert_eq!(all(&app), [(PointsFrom::Gift(2), 30, 10)]);

        app.world_mut().write_message(AcademyUpdate::Left {
            member_id: 2,
            reason: ACADEMY_LEFT,
        });
        app.update();
        assert!(all(&app).is_empty());
    }
}
