//! What whoever runs the server can read later of what became of the characters in their jobs: the
//! table `job_log`. The original logs the same events by the same numbers [F OpenVSRO,
//! e404152d5]. No client hears of it.

use packets::agent::job::JobProgress;

use super::safe_trade::{stars, trades};
use super::{career, character};
use crate::persist::rows::{Row, Value};
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Log>("job_log", &[include_str!("migrations/log/0001_log.sql")]);
    r.on_talk_end(set_off);
}

/// What the running action adds to the log.
#[derive(Default)]
pub(super) struct Log(pub(super) Vec<Row>);

/// By the original's number, and what more its line says.
#[derive(Clone, Copy)]
pub(super) enum Event {
    /// It killed a foe of its job: the id of that character.
    Killed = 19,
    /// It rose a level: the experience it got.
    Rose = 90,
    /// Its experience is another percent of its level: how much it got, or lost.
    Learned = 91,
    /// It left its job: the gold that its guild owed it.
    Left = 94,
    /// It went off with goods: their stars.
    SetOff = 98,
}

/// Adds a line on the character `uid` and how far it is in its job now. There is none on a
/// character without a job.
pub(super) fn add(world: &mut World, uid: u32, event: Event, more: impl Into<Value>) {
    let id = character(world, uid).id;
    let mut career = career(world, id);
    let Some(job) = career.job else {
        return;
    };
    let JobProgress { level, experience } = *career.progress_in(job);
    let row = vec![
        world.next_number("job_log").into(),
        (event as u8).into(),
        more.into(),
        id.into(),
        (job as u8).into(),
        career.alias.as_str().into(),
        level.into(),
        experience.into(),
        career.earnings.now().this_week.into(),
    ];
    world.state_mut::<Log>().0.push(row);
}

/// Who ends its talk with a trader of the towns goes off with the goods it has.
fn set_off(world: &mut World, uid: u32, npc: u32) {
    let stars = stars(world, uid);
    if stars > 0 && trades(world, npc) {
        add(world, uid, Event::SetOff, stars);
    }
}
