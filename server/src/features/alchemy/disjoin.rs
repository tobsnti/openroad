//! Taking alchemy material apart: each piece becomes the elements that its row names, which
//! a tablet makes a stone of. That takes some rondo of its own kind. No capture has it, so
//! the checks, their codes, the beats and the order of the packets are the original's
//! [F OpenVSRO, e404152d5].
//!
//! Idea: the request names whole stacks. The first comes apart at once, each other one on a
//! later beat of the character's own one-second timer. Until the last did, the `alchemy`
//! dimension keeps the bag as it is, and the player can stop what is left.

use std::collections::{BTreeMap, VecDeque};

use packets::agent::alchemy::{Alchemy7155Step, Alchemy7155Stopped};
use packets::Packet;
use sro_textdata::itemdata::{ItemDataRow, VOID_RONDO};

use super::answer::{take, tell_left};
use super::apart::{in_stacks, stacks_with, stow_all};
use super::codes::{NOTHING_NAMED, NOT_ENOUGH_RONDO, NOT_POSSIBLE, WRONG_KIND};
use super::stuff::find;
use super::tablet::{answer, lying_in, Kind};
use super::BEATS;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{SessionId, World};

const MATERIAL: Kind = (3, 3, 11, 4);

/// The stacks that wait, by the unique id of the character at work.
#[derive(Default)]
pub(super) struct Waiting(BTreeMap<u32, Stacks>);

struct Stacks {
    /// The step that the first of them comes apart on.
    due: u64,
    /// By their serial numbers.
    left: VecDeque<u64>,
}

/// The stacks in `slots` come apart, the first of them now. Nothing does if one of them is
/// no material or is named twice.
pub(super) fn begin(
    world: &mut World,
    session: SessionId,
    uid: u32,
    slots: &[u8],
) -> Result<Alchemy7155Step, u16> {
    let refdata = world.refdata();
    let bag = &world.player(uid).ok_or(NOT_POSSIBLE)?.character.bag;
    if slots.is_empty() {
        return Err(NOTHING_NAMED);
    }
    stacks_with(VOID_RONDO, 1, bag, refdata).ok_or(WRONG_KIND)?;
    let mut left = VecDeque::new();
    for slot in slots {
        let (stack, _) = lying_in(*slot, MATERIAL, bag, refdata)?;
        if left.contains(&stack.serial) {
            return Err(WRONG_KIND);
        }
        left.push_back(stack.serial);
    }
    let step = next_apart(world, session, uid, &mut left)?;
    wait(world, uid, left, BEATS);
    Ok(step)
}

/// Whether stacks of the character `uid` wait.
pub(super) fn waits(world: &World, uid: u32) -> bool {
    world.state::<Waiting>().0.contains_key(&uid)
}

/// The stacks that wait stay as they are.
pub(super) fn stop(world: &mut World, uid: u32) {
    world.state_mut::<Waiting>().0.remove(&uid);
}

/// Who dies is told that it was stopped.
pub(super) fn interrupted(world: &mut World, uid: u32) {
    let waiting = world.state_mut::<Waiting>().0.remove(&uid);
    if let (Some(_), Some(session)) = (waiting, world.session_of(uid)) {
        tell_stopped(world, session, None);
    }
}

/// The next stack of everybody whose beat has come. One that cannot come apart ends it for
/// those behind it too.
pub(super) fn tend(world: &mut World) {
    let now = world.steps();
    let waiting = &mut world.state_mut::<Waiting>().0;
    let due: Vec<_> = waiting
        .extract_if(.., |_, stacks| stacks.due <= now)
        .collect();
    for (uid, Stacks { mut left, .. }) in due {
        let Some(session) = world.session_of(uid) else {
            continue;
        };
        match next_apart(world, session, uid, &mut left) {
            Ok(step) => {
                // The original counts the beat of a stack to the next one.
                wait(world, uid, left, BEATS - 1);
                world.send(session, answer(Ok(step)));
            }
            Err(code) => tell_stopped(world, session, Some(code)),
        }
    }
}

/// The first of the stacks that are `left` comes apart in so many beats, if there is one.
fn wait(world: &mut World, uid: u32, left: VecDeque<u64>, beats: u8) {
    if !left.is_empty() {
        let due = world.beat_after(uid, beats);
        let waiting = &mut world.state_mut::<Waiting>().0;
        waiting.insert(uid, Stacks { due, left });
    }
}

fn tell_stopped(world: &mut World, session: SessionId, code: Option<u16>) {
    let stopped = Alchemy7155Stopped { code };
    world.send(session, Packet::Alchemy7155Stopped(stopped));
}

/// The first of `stacks` comes apart as a whole. The client is told of the elements, then
/// of the stack and the rondo that are gone.
fn next_apart(
    world: &mut World,
    session: SessionId,
    uid: u32,
    stacks: &mut VecDeque<u64>,
) -> Result<Alchemy7155Step, u16> {
    let refdata = world.refdata();
    let bag = &world.player(uid).ok_or(NOT_POSSIBLE)?.character.bag;
    let (stack, row) = find(stacks.pop_front(), bag, refdata).ok_or(NOT_POSSIBLE)?;
    let needed = u64::from(stack.count) * row.void_rondo();
    let rondo = stacks_with(VOID_RONDO, needed, bag, refdata).ok_or(NOT_ENOUGH_RONDO)?;
    let elements = elements_of(&stack, row, refdata).ok_or(NOT_POSSIBLE)?;
    stow_all(world, session, uid, elements)?;
    let Item {
        serial,
        slot,
        count,
        ..
    } = stack;
    for (serial, count) in [(serial, count)].into_iter().chain(rondo) {
        let left = take(world, uid, serial, count);
        tell_left(world, session, &left);
    }
    let count = count.into();
    Ok(Alchemy7155Step::Ran { slot, count })
}

/// What `stack` becomes, `None` if the data do not have it.
fn elements_of(stack: &Item, row: &ItemDataRow, refdata: &RefData) -> Option<Vec<Item>> {
    let mut elements = Vec::new();
    for nth in 1..=4 {
        let element = refdata.item_named(row.param_desc(nth)?)?;
        let of_each = u64::try_from(row.param(nth)?).ok()?;
        let count = of_each * u64::from(stack.count);
        elements.extend(in_stacks(element, count, refdata));
    }
    Some(elements)
}
