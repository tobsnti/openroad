//! When the war for the fortresses is, when guilds can apply for it, and when the masters of
//! those that hold one can see to its taxes.
//!
//! Idea: a [`Plan`] says what comes every week. What it says of a moment follows from that moment
//! alone, so the server keeps only when it looked last: what differs between then and now has
//! just begun or ended. A server that starts in the middle of a war goes on with the rest of it.

use std::ops::Range;
use std::str::FromStr;

use packets::agent::siege::SiegeUpdate;

use super::{tell_everybody, war};
use crate::clock::unix_now;
use crate::registrar::Registrar;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::tsv;
use crate::world::World;

const MINUTE: u64 = 60;
const DAY: u64 = 24 * 60 * MINUTE;
const WEEK: u64 = 7 * DAY;
/// The first Sunday of the clock, which begins on a Thursday.
const FIRST_SUNDAY: u64 = 3 * DAY;
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// So long before a war everybody hears of it [F OpenVSRO, e404152d5].
const NOTICE: u64 = 30 * MINUTE;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Calendar>();
    r.timer(Stage::World, tick);
}

#[derive(Default)]
struct Calendar {
    /// Without one a war comes only by the admin commands.
    plan: Option<Plan>,
    /// When the server looked at the plan last.
    seen: Option<u64>,
    applications: bool,
    taxes: bool,
}

/// What comes every week, in seconds since its Sunday began, as a table like
/// `server/data/fortress_plan.tsv` says it.
#[derive(Debug)]
pub struct Plan {
    wars: Vec<Range<u64>>,
    applications: Vec<Range<u64>>,
    taxes: Vec<Range<u64>>,
}

impl Default for Plan {
    fn default() -> Self {
        let table = include_str!("../../../data/fortress_plan.tsv");
        table.parse().expect("a test reads this table")
    }
}

impl FromStr for Plan {
    type Err = String;

    fn from_str(table: &str) -> Result<Self, String> {
        let [mut wars, mut applications, mut taxes] = [const { Vec::new() }; 3];
        for line in tsv::lines(table) {
            match row(line) {
                Some(("war", span)) => wars.push(span),
                Some(("applications", span)) => applications.push(span),
                Some(("taxes", span)) => taxes.push(span),
                _ => return Err(format!("no time of a plan: `{line}`")),
            }
        }
        Ok(Self {
            wars,
            applications,
            taxes,
        })
    }
}

fn row(line: &str) -> Option<(&str, Range<u64>)> {
    let columns: Vec<&str> = line.split('\t').collect();
    let [kind, day, from, minutes] = columns[..] else {
        return None;
    };
    let day = DAYS.iter().position(|name| *name == day)? as u64;
    let (hour, minute) = from.split_once(':')?;
    let (hour, minute): (u64, u64) = (hour.parse().ok()?, minute.parse().ok()?);
    let lasts = minutes.parse::<u64>().ok()?.checked_mul(MINUTE)?;
    let is_one = hour < 24 && minute < 60 && (1..=WEEK).contains(&lasts);
    let from = day * DAY + (hour * 60 + minute) * MINUTE;
    is_one.then_some((kind, from..from + lasts))
}

/// When these come in the week of the moment `about` and in the ones beside it, in order.
fn dates(weekly: &[Range<u64>], about: u64) -> Vec<Range<u64>> {
    let since = about.saturating_sub(FIRST_SUNDAY);
    let sunday = FIRST_SUNDAY + since - since % WEEK;
    let weeks = [sunday.saturating_sub(WEEK), sunday, sunday + WEEK];
    let dates = weekly
        .iter()
        .flat_map(|span| weeks.map(|week| week + span.start..week + span.end));
    let mut dates: Vec<Range<u64>> = dates.collect();
    dates.sort_by_key(|date| date.start);
    dates
}

fn on_at(weekly: &[Range<u64>], now: u64) -> Option<Range<u64>> {
    let mut dates = dates(weekly, now).into_iter();
    dates.find(|date| date.contains(&now))
}

impl Plan {
    /// The last war that is over, and the one that is on or comes next.
    pub(super) fn wars(&self, now: u64) -> [Option<Range<u64>>; 2] {
        let dates = dates(&self.wars, now);
        let over = dates.iter().filter(|date| date.end <= now);
        let next = dates.iter().find(|date| date.end > now);
        [over.last().cloned(), next.cloned()]
    }

    /// When guilds apply for the war that begins at `war`.
    pub(super) fn applications(&self, war: u64) -> Option<Range<u64>> {
        let dates = dates(&self.applications, war).into_iter();
        dates.take_while(|date| date.start < war).last()
    }
}

/// From now on the wars come by this plan.
pub fn set_plan(world: &mut World, plan: Plan) {
    world.state_mut::<Calendar>().plan = Some(plan);
}

pub(super) fn plan(world: &World) -> Option<&Plan> {
    world.state::<Calendar>().plan.as_ref()
}

/// Whether a war is on, or so near that everybody has heard of it.
pub(super) fn war_is_near(world: &World) -> bool {
    let now = unix_now();
    let next = plan(world).and_then(|plan| {
        let [_, next] = plan.wars(now);
        next
    });
    war::is_on(world) || next.is_some_and(|war| war.start <= now + NOTICE)
}

/// Whether guilds can apply for the next war.
pub(super) fn takes_applications(world: &World) -> bool {
    world.state::<Calendar>().applications
}

/// Whether the masters can see to the taxes of their fortresses.
pub(super) fn takes_taxes(world: &World) -> bool {
    world.state::<Calendar>().taxes
}

/// Guilds can apply for the next war from now on, or no longer, and everybody hears of it.
/// Whether that is new.
pub fn take_applications(world: &mut World, open: bool) -> bool {
    let news = [
        SiegeUpdate::ApplicationsEnded,
        SiegeUpdate::ApplicationsOpen,
    ];
    turn(world, |calendar| &mut calendar.applications, open, news)
}

/// The masters can see to the taxes of their fortresses from now on, or no longer, and everybody
/// hears of it. Whether that is new.
pub fn take_taxes(world: &mut World, open: bool) -> bool {
    let news = [SiegeUpdate::TaxesClosed, SiegeUpdate::TaxesOpen];
    turn(world, |calendar| &mut calendar.taxes, open, news)
}

/// Turns something off or on, and tells everybody the one or the other of `news`.
fn turn(
    world: &mut World,
    what: fn(&mut Calendar) -> &mut bool,
    on: bool,
    news: [SiegeUpdate; 2],
) -> bool {
    let before = what(world.state_mut());
    if std::mem::replace(before, on) == on {
        return false;
    }
    let [off_now, on_now] = news;
    tell_everybody(world, if on { on_now } else { off_now });
    true
}

fn tick(world: &mut World) {
    if world.steps() % STEPS_PER_SECOND == 0 {
        look(world, unix_now());
    }
}

/// What the plan has for the moment `now` and had not when the server looked last begins, and
/// the other way round ends. A war ends by itself ([`war`]).
pub(super) fn look(world: &mut World, now: u64) {
    let calendar = world.state_mut::<Calendar>();
    let Some(plan) = &calendar.plan else {
        return;
    };
    let seen = calendar.seen.replace(now);
    let new = |weekly: &[Range<u64>], ahead: u64| {
        let at = |time| on_at(weekly, time + ahead);
        let is = at(now);
        (seen.and_then(at) != is).then_some(is)
    };
    let soon = new(&plan.wars, NOTICE).flatten();
    let begins = new(&plan.wars, 0).flatten();
    let applications = new(&plan.applications, 0);
    let taxes = new(&plan.taxes, 0);
    if let Some(date) = applications {
        take_applications(world, date.is_some());
    }
    if let Some(date) = taxes {
        take_taxes(world, date.is_some());
    }
    // Who looks for the first time may see a war that is nearer.
    if seen.is_some() && soon.is_some() && !war::is_on(world) {
        tell_everybody(world, SiegeUpdate::WarInThirtyMinutes);
    }
    if let Some(war) = begins {
        war::start(world, (war.end - now) * STEPS_PER_SECOND);
    }
}
