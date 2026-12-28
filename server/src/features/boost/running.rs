//! The effects that run on the characters, and what they add.

use std::collections::BTreeMap;

use packets::agent::item_param::{param_code, ItemParamEnded, ItemParamStarted};
use packets::Packet;

use super::item::{effect_of, Effect};
use crate::boosts::{Boosts, Value};
use crate::clock::unix_now;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Running>("boost", &[include_str!("migrations/0001_effects.sql")]);
    r.boosts(adds);
    r.on_enter(resume);
    r.timer(Stage::Timers, tend);
    r.on_erase(|world, character| {
        world.state_mut::<Running>().0.remove(character.id);
    });
}

/// The effects that run, by the characters' ids in the store. A character may be
/// away: its effects run out all the same.
pub(super) struct Running(pub Kept<Ends>);

/// The second each effect ends at, in Unix time, by the item behind it.
#[derive(Clone, Default)]
pub(super) struct Ends(pub BTreeMap<u32, u64>);

/// The items behind what runs on the character `uid`, with the second each ends at.
fn running(world: &World, uid: u32) -> Vec<(u32, u64)> {
    let player = world.player(uid);
    let ends = player.and_then(|player| world.state::<Running>().0.get(player.character.id));
    let ends = ends.into_iter().flat_map(|ends| &ends.0);
    ends.map(|(item, end)| (*item, *end)).collect()
}

/// Whether an effect with the parameter `code` runs on the character `uid`.
pub(super) fn runs(world: &World, uid: u32, code: u32) -> bool {
    let now = unix_now();
    let of_code = |item| effect_of(world.refdata(), item).is_some_and(|one| one.code == code);
    let mut all = running(world, uid).into_iter();
    all.any(|(item, end)| end > now && of_code(item))
}

/// The character `uid` used an item whose `effects` start now, and its client is
/// told.
pub(super) fn start(world: &mut World, uid: u32, effects: &[Effect]) {
    let player = world.player(uid).expect("who uses an item is a player");
    let character = player.character.id;
    let now = unix_now();
    let all = &mut world.state_mut::<Running>().0;
    let mut ends = all.get(character).cloned().unwrap_or_default();
    for one in effects {
        ends.0.insert(one.item, now + u64::from(one.seconds));
    }
    all.insert(character, ends);
    for one in effects {
        tell_started(world, uid, one, one.seconds);
    }
}

/// What the effects of the character `uid` add to what a kill gives it
/// ([`Value::Exp`]).
fn adds(world: &World, uid: u32) -> Boosts {
    let items = running(world, uid).into_iter().map(|(item, _)| item);
    let effects = items.filter_map(|item| effect_of(world.refdata(), item));
    effects
        .map(|one| {
            let value = match one.code == param_code::EXP {
                true => Value::Exp,
                false => Value::SkillExp,
            };
            Boosts::percent(value, one.percent as f32)
        })
        .sum()
}

/// The character `uid` came into the game, at the login or after a teleport. Its
/// client is told what runs on, with the time left, and what ran out while it was
/// away is over.
fn resume(world: &mut World, uid: u32) {
    let now = unix_now();
    for (item, end) in running(world, uid) {
        let left = end.checked_sub(now).filter(|left| *left > 0);
        match (left, effect_of(world.refdata(), item)) {
            (Some(left), Some(one)) => {
                let left = u32::try_from(left).unwrap_or(u32::MAX);
                tell_started(world, uid, &one, left);
            }
            _ => over(world, uid, item),
        }
    }
}

/// Each second the effects that have run out are over.
fn tend(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let now = unix_now();
    let mut ended = Vec::new();
    for (uid, _) in world.players() {
        let all = running(world, uid).into_iter();
        ended.extend(
            all.filter(|(_, end)| *end <= now)
                .map(|(item, _)| (uid, item)),
        );
    }
    for (uid, item) in ended {
        over(world, uid, item);
    }
}

/// The effect of the item `item` is over for the character `uid`: it is noted and
/// its client is told.
fn over(world: &mut World, uid: u32, item: u32) {
    let player = world.player(uid).expect("whose effect it is");
    let (character, session) = (player.character.id, player.session);
    let all = &mut world.state_mut::<Running>().0;
    let emptied = all.get_mut(character).is_some_and(|ends| {
        ends.0.remove(&item);
        ends.0.is_empty()
    });
    if emptied {
        all.remove(character);
    }
    if let Some(one) = effect_of(world.refdata(), item) {
        let ended = ItemParamEnded {
            unique_id: uid,
            ref_id: item,
            code: one.code,
        };
        world.send(session, Packet::ItemParamEnded(ended));
    }
}

/// The client of the character `uid` is told that `one` runs for `seconds` more.
fn tell_started(world: &mut World, uid: u32, one: &Effect, seconds: u32) {
    let session = world.player(uid).expect("whose effect it is").session;
    let started = ItemParamStarted {
        unique_id: uid,
        ref_id: one.item,
        code: one.code,
        value: one.percent,
        seconds: i32::try_from(seconds).unwrap_or(i32::MAX),
    };
    world.send(session, Packet::ItemParamStarted(started));
}
