//! When the shrines open and close, and for whom. What the time of day says is compared with
//! what was decided last, so a server that starts in the middle of an opening goes on with it,
//! and one that was off when a shrine opened opens it when it starts.

use packets::agent::ingame::{NoticeUpdate, ShrineTimes};
use packets::agent::shrine::ShrinePoints;
use packets::Packet;

use super::{region, standing, worlds, Shrine, Standing, Standings};
use crate::clock::{civil_time, unix_now};
use crate::gameworld::HALL;
use crate::tick::{fires, STEPS_PER_SECOND};
use crate::timetable::{Opening, Period, Timetable};
use crate::tsv::{columns, lines};
use crate::world::{SessionId, World};

const PERIODS: &str = include_str!("../../../../data/shrine_openings.tsv");

/// When the shrines open, in the order of [`Shrine::ALL`].
pub(super) struct Openings(pub(super) [Timetable; 3]);

impl Default for Openings {
    fn default() -> Openings {
        let of = |shrine: &str| {
            let rows = lines(PERIODS).map(columns::<3>);
            let its = rows.filter(|[name, ..]| *name == shrine);
            Timetable(
                its.map(|[_, start, length]| Period::read(start, length))
                    .collect(),
            )
        };
        Openings(["anubis", "haroeris", "selkis"].map(of))
    }
}

/// The last moment that [`run`] saw, in seconds since 1970.
#[derive(Default)]
pub(super) struct Seen(pub(super) Option<u64>);

/// How many minutes before a shrine opens those in front of it are told [F OpenVSRO, e404152d5].
const WARNINGS: [u8; 3] = [30, 10, 5];

/// Once a second, and when the server starts, before anybody is in the game.
pub(super) fn run(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let now = unix_now();
    let seen = world.state_mut::<Seen>().0.replace(now).unwrap_or(now);
    for shrine in Shrine::ALL {
        let table = &world.state::<Openings>().0[shrine as usize];
        let (last, next) = (table.last(now), table.next(now));
        let Standing { opened, side, .. } = standing(world, shrine);
        if now >= last.until {
            if side != 0 {
                close(world, shrine);
            }
        } else if opened < last.from {
            open(world, shrine, last, next);
        } else if side != 0 {
            worlds::keep(world, shrine, side, last);
        }
        for minutes in WARNINGS {
            let when = next - u64::from(minutes) * 60;
            if seen < when && when <= now {
                warn(world, shrine, minutes);
            }
        }
    }
}

pub(super) fn set(world: &mut World, shrine: Shrine, standing: Standing) {
    let standings = &mut world.state_mut::<Standings>().0;
    standings.insert(shrine as u32, standing);
}

/// The shrine opens for the side that has more points, for all if both have as many, and both
/// begin with none again. Its worlds are up first, then everybody in the game is told.
fn open(world: &mut World, shrine: Shrine, opening: Opening, next: u64) {
    let opened = opening.from;
    let ShrinePoints {
        traders_and_hunters,
        thieves,
    } = standing(world, shrine).points;
    let side = match traders_and_hunters.cmp(&thieves) {
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Less => 2,
        std::cmp::Ordering::Equal => 3,
    };
    let points = ShrinePoints::default();
    set(
        world,
        shrine,
        Standing {
            opened,
            side,
            points,
        },
    );
    worlds::keep(world, shrine, side, opening);
    let fought_for = shrine != Shrine::Selkis;
    let notice = NoticeUpdate::ShrineOpens {
        shrine: shrine as u8,
        side,
        times: fought_for.then(|| times(opened, next)),
    };
    tell(world, notice, |_, _| true);
}

/// The shrine is open for nobody any more. Its worlds end, and everybody in the game is told,
/// unless it is the one that nobody fights for.
fn close(world: &mut World, shrine: Shrine) {
    let was = standing(world, shrine);
    set(world, shrine, Standing { side: 0, ..was });
    worlds::end(world, shrine);
    if shrine != Shrine::Selkis {
        let shrine = shrine as u8;
        tell(
            world,
            NoticeUpdate::ShrineSide { shrine, side: 0 },
            |_, _| true,
        );
    }
}

fn warn(world: &mut World, shrine: Shrine, minutes: u8) {
    let shrine = shrine as u8;
    tell(
        world,
        NoticeUpdate::ShrineSoon { shrine, minutes },
        |world, uid| region(world, uid) == HALL,
    );
}

/// Tells `notice` to the characters in the game that `hears` names.
fn tell(world: &mut World, notice: NoticeUpdate, hears: fn(&World, u32) -> bool) {
    let hearers = world.players().filter(|(uid, _)| hears(world, *uid));
    let hearers: Vec<SessionId> = hearers.map(|(_, player)| player.session).collect();
    world.broadcast(&hearers, Packet::NoticeUpdate(notice));
}

/// The two moments, in seconds since 1970, as a client is told them.
pub(super) fn times(since: u64, opens: u64) -> ShrineTimes {
    let told = |unix| {
        let [_, month, day, hour, minute, _] = civil_time(unix);
        [month, day, hour, minute].map(|number| number as u8)
    };
    ShrineTimes {
        since: told(since),
        opens: told(opens),
    }
}
