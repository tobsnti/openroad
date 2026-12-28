//! Alchemy: an elixir strengthens equipment (0x7150), an attribute stone gives one
//! of its white values another roll, a magic stone gives it a blue value (0x7151),
//! either may change another value too ([`assimilation`]), equipment can be taken apart
//! (0x7157, [`apart`]), so can material (0x7155, [`disjoin`]), and with a tablet the
//! elements of both become a stone (0x7155 too, [`tablet`]). A smith gives a costume a blue
//! value (0x34A9, [`costume`]).
//! The checks, their order and their codes, the chance, the price of a failure and the
//! order of the packets are the original's [F OpenVSRO, 3fd41c714], as far as this
//! server has what they read: some blue values help ([`charges`]), but no skill brings
//! luck, no item is rented, and an advanced elixir is refused as no stuff for alchemy. So
//! is, which is ours, a magic stone whose value comes to nothing here yet.
//!
//! Idea: the request only names the items. The alchemy runs on the fourth beat of
//! the character's own one-second timer, and until then the `alchemy` dimension
//! keeps the items where they are: who is at work can only chat, look for a party
//! and cancel. What comes of it is one action, so the store has all of it or
//! nothing.

mod answer;
mod apart;
mod assimilation;
mod attribute;
mod charges;
mod codes;
mod costume;
mod disjoin;
mod fuse;
mod magic;
mod stone;
mod stuff;
mod tablet;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use packets::agent::alchemy::{
    Alchemy7155Request, AlchemyReinforceRequest, AlchemyReinforceResponse, AlchemyStoneRequest,
    ALCHEMY_TYPE_ADVANCED_ELIXIR, ALCHEMY_TYPE_ATTRIBUTE_STONE, ALCHEMY_TYPE_ELIXIR,
    ALCHEMY_TYPE_MAGIC_STONE,
};

use crate::features::movement::api as movement;
use crate::registrar::{Phases, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::{Reason, SessionId, World};
use answer::{answer, refuse};
use stuff::Stuff;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Works>();
    r.state::<disjoin::Waiting>();
    r.handle(with_elixir, Phases::GAME);
    r.handle(with_stone, Phases::GAME);
    r.handle(apart::take_apart, Phases::GAME);
    r.handle(tablet::make, Phases::GAME);
    r.handle(costume::grant, Phases::GAME);
    r.refusal::<Alchemy7155Request>(|_, _| tablet::answer(Err(codes::BUSY)));
    r.timer(Stage::Timers, tend);
    r.timer(Stage::Timers, disjoin::tend);
    r.on_interrupt(interrupted);
    r.on_interrupt(disjoin::interrupted);
    r.dimension("alchemy", |world, uid| {
        let works = world.state::<Works>().0.contains_key(&uid);
        if works {
            AT_WORK
        } else if disjoin::waits(world, uid) {
            CRAFTS
        } else {
            0
        }
    });
}

/// The original's values of the alchemy dimension (`server/data/msgfilter.tsv`).
const AT_WORK: u8 = 2;
const CRAFTS: u8 = 1;

/// The beats until alchemy runs.
const BEATS: u8 = 4;

/// The alchemy that waits, by the unique id of the character at work.
#[derive(Default)]
struct Works(BTreeMap<u32, Work>);

struct Work {
    /// The step it runs on.
    due: u64,
    kind: Kind,
    stuff: Stuff,
}

/// What the equipment is changed with.
#[derive(Clone, Copy)]
enum Kind {
    Elixir,
    AttributeStone,
    MagicStone,
}

/// 0x7150: an elixir strengthens the equipment, or what waits is dropped.
fn with_elixir(
    world: &mut World,
    session: SessionId,
    request: AlchemyReinforceRequest,
) -> Result<(), Reason> {
    match request {
        AlchemyReinforceRequest::Cancel => cancel(world, session, Kind::Elixir),
        AlchemyReinforceRequest::Fuse {
            alchemy_type: ALCHEMY_TYPE_ELIXIR | ALCHEMY_TYPE_ADVANCED_ELIXIR,
            slots,
        } => begin(world, session, Kind::Elixir, &slots),
        AlchemyReinforceRequest::Fuse { .. } => Err(Reason::NotHandled),
    }
}

/// 0x7151: a stone changes the equipment, or what waits is dropped.
fn with_stone(
    world: &mut World,
    session: SessionId,
    request: AlchemyStoneRequest,
) -> Result<(), Reason> {
    match request {
        AlchemyStoneRequest::Cancel => cancel(world, session, Kind::AttributeStone),
        AlchemyStoneRequest::Fuse {
            stone_type: ALCHEMY_TYPE_ATTRIBUTE_STONE,
            slots,
        } => begin(world, session, Kind::AttributeStone, &slots),
        AlchemyStoneRequest::Fuse {
            stone_type: ALCHEMY_TYPE_MAGIC_STONE,
            slots,
        } => begin(world, session, Kind::MagicStone, &slots),
        AlchemyStoneRequest::Fuse { .. } => Err(Reason::NotHandled),
    }
}

/// Alchemy with what lies in the named slots starts. The client hears of it when
/// it ran, or at once if it is refused. A second one while the first waits is
/// refused, whatever the kind of either, and the first is gone without a word: its
/// items were loaded already.
fn begin(world: &mut World, session: SessionId, kind: Kind, slots: &[u8]) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    movement::halt(world, uid);
    let waiting = world.state_mut::<Works>().0.remove(&uid);
    let loaded = waiting.map(|work| work.stuff).unwrap_or_default();
    let bag = &world.player(uid).ok_or(Reason::NotHandled)?.character.bag;
    match loaded.with(kind, slots, bag, world.refdata()) {
        Ok(stuff) => {
            let due = world.beat_after(uid, BEATS);
            let works = &mut world.state_mut::<Works>().0;
            works.insert(uid, Work { due, kind, stuff });
        }
        Err(code) => refuse(world, session, kind, code),
    }
    Ok(())
}

/// Drops what waits, whatever kind of alchemy the request was for. On the beat
/// before it runs it is too late, and then, as without any, there is no answer.
fn cancel(world: &mut World, session: SessionId, kind: Kind) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let now = world.steps();
    let works = &mut world.state_mut::<Works>().0;
    let waits = works.get(&uid);
    if waits.is_some_and(|work| now + STEPS_PER_SECOND < work.due) {
        works.remove(&uid);
        answer(world, session, kind, AlchemyReinforceResponse::cancelled());
    }
    Ok(())
}

/// Who dies drops its alchemy, however late.
fn interrupted(world: &mut World, uid: u32) {
    let dropped = world.state_mut::<Works>().0.remove(&uid);
    if let (Some(work), Some(session)) = (dropped, world.session_of(uid)) {
        let cancelled = AlchemyReinforceResponse::cancelled();
        answer(world, session, work.kind, cancelled);
    }
}

/// Runs the alchemy that is due. That of a character that left goes with it.
fn tend(world: &mut World) {
    let now = world.steps();
    let works = &mut world.state_mut::<Works>().0;
    let due: Vec<(u32, Work)> = works.extract_if(.., |_, work| work.due <= now).collect();
    for (uid, work) in due {
        let Some(session) = world.session_of(uid) else {
            continue;
        };
        match work.kind {
            Kind::Elixir => fuse::run(world, session, uid, work.stuff),
            Kind::AttributeStone => stone::run(world, session, uid, work, attribute::roll_anew),
            Kind::MagicStone => stone::run(world, session, uid, work, magic::give),
        }
    }
}
