//! What a character has done: its penalty points, its murders of the day and those that are not
//! forgiven yet [F OpenVSRO, e404152d5].
//!
//! Idea: a murder is forgiven two days after the last penalty point is gone, the next two days
//! later, whether the character is in the game or not, and with a new day begins a new count.
//! So the record says until when it holds, and whoever reads it, reads what is left of it now
//! ([`Crimes::as_of`]). Only its client has to be told when something ends.
//!
//! **Stated deviation:** a day ends at midnight in UTC, in the original where its server stands.

use packets::agent::murder::{MurdersTodayUpdate, MurdersUpdate, PenaltyPointsUpdate};
use packets::Packet;

use super::marked;
use crate::clock::unix_now;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_crimes.sql")];
    r.persist::<Records>("murder", steps);
    r.state::<Atoned>();
    r.timer(Stage::Timers, tend);
    r.on_erase(|world, character| {
        world.state_mut::<Records>().0.remove(character.id);
    });
    r.record(
        |c| Some(&mut c.stats.as_mut()?.pk_penalty),
        |w, c| of(w, c.id).points,
    );
    r.record(
        |c| Some(&mut c.stats.as_mut()?.daily_pk),
        |w, c| of(w, c.id).today,
    );
    r.record(
        |c| Some(&mut c.stats.as_mut()?.total_pk),
        |w, c| of(w, c.id).murders,
    );
}

/// The most penalty points and the most murders that count.
pub(super) const MOST_POINTS: u32 = PenaltyPointsUpdate::MOST;
pub(super) const MOST_MURDERS: u8 = MurdersTodayUpdate::MOST;

const DAY: u64 = 86_400;
/// How long it takes until a murder is forgiven.
const FORGIVEN_AFTER: u64 = 2 * DAY;

/// By the characters' ids in the store.
pub(super) struct Records(pub(super) Kept<Crimes>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Crimes {
    /// With any the character is a murderer.
    pub(super) points: u32,
    /// The murders that are not forgiven yet.
    pub(super) murders: u16,
    /// When the next of them is, in Unix time; 0 without any and while there are points.
    pub(super) forgiven_at: u64,
    /// The murders of [`Self::day`].
    pub(super) today: u8,
    /// In days since 1970; 0 without any murder of the day.
    pub(super) day: u32,
}

impl Crimes {
    /// What is left of them at `now`, in Unix time.
    pub(super) fn as_of(mut self, now: u64) -> Self {
        if self.today == 0 || u64::from(self.day) != now / DAY {
            (self.today, self.day) = (0, 0);
        }
        if self.points > 0 || self.murders == 0 {
            self.forgiven_at = 0;
        } else if self.forgiven_at == 0 {
            self.forgiven_at = now + FORGIVEN_AFTER;
        }
        while self.forgiven_at > 0 && self.forgiven_at <= now {
            self.murders -= 1;
            self.forgiven_at += FORGIVEN_AFTER;
            if self.murders == 0 {
                self.forgiven_at = 0;
            }
        }
        self
    }

    /// After the murder, at `now`, of one that was `below` levels below the murderer.
    pub(super) fn murdered(mut self, below: u8, now: u64) -> Self {
        let most = u16::from(MOST_MURDERS);
        self.murders = (self.murders + 1).min(most);
        let points = u32::from(self.murders).div_ceil(2) * 1200;
        self.points = (self.points + points).min(MOST_POINTS);
        self.today = (self.today + 2 * (below / 5) + 1).min(MOST_MURDERS);
        self.day = (now / DAY) as u32;
        self
    }
}

/// What the character with this id in the store has done.
pub(super) fn of(world: &World, character: u32) -> Crimes {
    let crimes = world.state::<Records>().0.get(character).copied();
    crimes.unwrap_or_default().as_of(unix_now())
}

/// Makes `change` to what the character `uid` has done. Its client is told what is new.
pub(super) fn settle(world: &mut World, uid: u32, change: impl FnOnce(Crimes) -> Crimes) {
    let player = world.player(uid).expect("who has done it is in the world");
    let (session, id) = (player.session, player.character.id);
    let before = world.state::<Records>().0.get(id).copied();
    let before = before.unwrap_or_default();
    let now = unix_now();
    let after = change(before.as_of(now)).as_of(now);
    if after == before {
        return;
    }
    if after.murders != before.murders {
        let murders = after.murders;
        world.send(session, Packet::MurdersUpdate(MurdersUpdate { murders }));
    }
    marked(world, uid, |world| {
        let records = &mut world.state_mut::<Records>().0;
        if after == Crimes::default() {
            records.remove(id);
        } else {
            records.insert(id, after);
        }
    });
    if after.points != before.points {
        let points = after.points;
        let told = PenaltyPointsUpdate { points };
        world.send(session, Packet::PenaltyPointsUpdate(told));
    }
    if after.today != before.today {
        let murders = after.today;
        let told = MurdersTodayUpdate { murders };
        world.send(session, Packet::MurdersTodayUpdate(told));
    }
}

/// The dead of this step, by uid, each with the penalty points its death pays. They count only
/// after everybody was told of the death, for what it costs depends on them.
#[derive(Default)]
struct Atoned(Vec<(u32, u32)>);

/// The character `uid` died, which takes `points` off its penalty points and one off its murders
/// of the day.
pub(super) fn atones(world: &mut World, uid: u32, points: u32) {
    world.state_mut::<Atoned>().0.push((uid, points));
}

fn tend(world: &mut World) {
    let atoned = std::mem::take(&mut world.state_mut::<Atoned>().0);
    for (uid, points) in atoned {
        if world.player(uid).is_some() {
            settle(world, uid, |crimes| Crimes {
                points: crimes.points.saturating_sub(points),
                today: crimes.today.saturating_sub(1),
                ..crimes
            });
        }
    }
    if fires(world.steps(), STEPS_PER_SECOND) {
        let players = world.players().map(|(uid, p)| (uid, p.character.id));
        let records = &world.state::<Records>().0;
        let known = players.filter(|(_, id)| records.get(*id).is_some());
        for uid in known.map(|(uid, _)| uid).collect::<Vec<_>>() {
            settle(world, uid, |crimes| crimes);
        }
    }
}
