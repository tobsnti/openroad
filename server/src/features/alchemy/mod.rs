//! Alchemy: an elixir strengthens equipment (0x7150). The checks, their order and
//! their codes, the chance, the price of a failure and the order of the packets
//! are the original's [F OpenVSRO, 3fd41c714], as far as this server has what they
//! read: its items have no magic options (the stones that help a fuse or soften
//! its failure) and are not rented, and an advanced elixir is refused as no stuff
//! for a fuse.
//!
//! Idea: the request only names the items. The fuse runs on the fourth beat of
//! the character's own one-second timer, and until then the `alchemy` dimension
//! keeps the items where they are: who is at work can only chat, look for a party
//! and cancel. What comes of the fuse is one action, so the store has all of it
//! or nothing.

mod codes;
mod fuse;
mod stuff;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use packets::agent::alchemy::{
    AlchemyReinforceRequest, AlchemyReinforceResponse, ALCHEMY_TYPE_ADVANCED_ELIXIR,
    ALCHEMY_TYPE_ELIXIR,
};
use packets::Packet;

use crate::features::movement::api as movement;
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};
use stuff::Stuff;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Works>();
    r.handle(request, Phases::GAME);
    r.timer(Stage::Timers, tend);
    r.on_interrupt(interrupted);
    r.dimension("alchemy", |world, uid| {
        let works = world.state::<Works>().0.contains_key(&uid);
        if works {
            AT_WORK
        } else {
            0
        }
    });
}

/// The original's value of the alchemy dimension (`server/data/msgfilter.tsv`).
const AT_WORK: u8 = 2;

/// The beats until a fuse runs.
const BEATS: u8 = 4;

/// The fuse that waits, by the unique id of the character at work.
#[derive(Default)]
struct Works(BTreeMap<u32, Work>);

struct Work {
    /// The step it runs on.
    due: u64,
    stuff: Stuff,
}

/// 0x7150: a fuse of what lies in the named slots starts, or the one that waits
/// is dropped. The client hears of a fuse when it ran, or at once if it is
/// refused. A second one while the first waits is refused, and the first is gone
/// without a word: its items were loaded already.
fn request(
    world: &mut World,
    session: SessionId,
    request: AlchemyReinforceRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let slots = match request {
        AlchemyReinforceRequest::Cancel => {
            cancel(world, session, uid);
            return Ok(());
        }
        AlchemyReinforceRequest::Fuse {
            alchemy_type: ALCHEMY_TYPE_ELIXIR | ALCHEMY_TYPE_ADVANCED_ELIXIR,
            slots,
        } => slots,
        AlchemyReinforceRequest::Fuse { .. } => return Err(Reason::NotHandled),
    };
    movement::halt(world, uid);
    let waiting = world.state_mut::<Works>().0.remove(&uid);
    let loaded = waiting.map(|work| work.stuff).unwrap_or_default();
    let bag = &world.player(uid).ok_or(Reason::NotHandled)?.character.bag;
    match loaded.with(&slots, bag, world.refdata()) {
        Ok(stuff) => {
            let due = world.beat_after(uid, BEATS);
            let works = &mut world.state_mut::<Works>().0;
            works.insert(uid, Work { due, stuff });
        }
        Err(code) => answer(world, session, AlchemyReinforceResponse::refused(code)),
    }
    Ok(())
}

/// Drops the fuse that waits. On the beat before it runs it is too late, and
/// then, as without a fuse, there is no answer.
fn cancel(world: &mut World, session: SessionId, uid: u32) {
    let now = world.steps();
    let works = &mut world.state_mut::<Works>().0;
    let waits = works.get(&uid);
    if waits.is_some_and(|work| now + STEPS_PER_SECOND < work.due) {
        works.remove(&uid);
        answer(world, session, AlchemyReinforceResponse::cancelled());
    }
}

/// Who dies drops its fuse, however late.
fn interrupted(world: &mut World, uid: u32) {
    let dropped = world.state_mut::<Works>().0.remove(&uid);
    if let (Some(_), Some(session)) = (dropped, world.session_of(uid)) {
        answer(world, session, AlchemyReinforceResponse::cancelled());
    }
}

/// Runs the fuses that are due. That of a character that left goes with it.
fn tend(world: &mut World) {
    let now = world.steps();
    let works = &mut world.state_mut::<Works>().0;
    let due: Vec<(u32, Work)> = works.extract_if(.., |_, work| work.due <= now).collect();
    for (uid, work) in due {
        if let Some(session) = world.session_of(uid) {
            fuse::run(world, session, uid, work.stuff);
        }
    }
}

fn answer(world: &mut World, session: SessionId, answer: AlchemyReinforceResponse) {
    world.send(session, Packet::AlchemyReinforceResponse(answer));
}
