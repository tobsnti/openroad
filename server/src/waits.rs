//! For how long a character cannot use an item again. A potion holds up the next of its kind, and
//! what an item's row names beside its `COOLTIME` waits with it: all items of a group, or the
//! item alone ([`Waiting`]). Every feature that lets its items wait asks and says so here.
//!
//! A wait of less than five minutes is forgotten when its character leaves the game, but not by a
//! teleport. A longer one runs on meanwhile, and the client is told of it whenever the character
//! comes into the world (0x3077) [F OpenVSRO, e404152d5: PC_BLOCK_1F40].

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use packets::agent::prelude::{CharacterFinished, Cooldown, ITEM_USE_ERROR_REUSE_DELAY};
use packets::agent::wait::WaitUpdate;
use packets::Packet;
use sro_textdata::itemdata::Waiting;

use crate::clock::unix_now;
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::registrar::Registrar;
use crate::store::Store;
use crate::tick::steps;
use crate::world::World;

#[cfg(test)]
mod tests;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Short>();
    let tables = &[include_str!("waits/migrations/0001_waits.sql")];
    r.persist::<Long>("item_waits", tables);
    r.on_enter(replay);
    r.on_leave(|world, uid| {
        if world.session_of(uid).is_none() {
            let character = character(world, uid);
            world.state_mut::<Short>().0.remove(&character);
        }
    });
    r.on_erase(|world, character| {
        world.state_mut::<Long>().0.remove(character.id);
    });
}

/// From here on a wait outlives the visit of its character.
const LONG: Duration = Duration::from_secs(300);

/// The step from which on each thing can be used again, by the characters' ids in the store: a
/// teleport gives a character another uid.
#[derive(Default)]
struct Short(BTreeMap<u32, HashMap<Waiting, u64>>);

/// The long waits, by the characters' ids in the store.
struct Long(Kept<Ends>);

/// The second each wait ends at, in Unix time, by the item whose use began it.
#[derive(Clone, Default)]
struct Ends(BTreeMap<u32, u64>);

/// The id in the store of the character `uid`.
fn character(world: &World, uid: u32) -> u32 {
    let player = world.player(uid).expect("only a player uses items");
    player.character.id
}

/// Whether the character `uid` can use `what` now, or the refusal.
pub(crate) fn may_use(world: &World, uid: u32, what: Waiting) -> Result<(), u16> {
    let waits = world.state::<Short>().0.get(&character(world, uid));
    match waits.and_then(|waits| waits.get(&what)) {
        Some(from) if *from > world.steps() => Err(ITEM_USE_ERROR_REUSE_DELAY),
        _ => Ok(()),
    }
}

/// The character `uid` cannot use `what` again for so many milliseconds.
pub(crate) fn begin(world: &mut World, uid: u32, what: Waiting, ms: u32) {
    let from = world.steps() + steps(ms);
    let character = character(world, uid);
    let waits = &mut world.state_mut::<Short>().0;
    waits.entry(character).or_default().insert(what, from);
}

/// As [`may_use`], by what the row of the item `ref_id` says.
pub(crate) fn may_use_item(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let Some((what, _)) = reuse(world, ref_id) else {
        return Ok(());
    };
    let as_long = |(item, _)| reuse(world, item).is_some_and(|(other, _)| other == what);
    match left(world, uid).into_iter().any(as_long) {
        true => Err(ITEM_USE_ERROR_REUSE_DELAY),
        false => may_use(world, uid, what),
    }
}

/// The character `uid` used the item `ref_id`, and what its row says waits from now on.
pub(crate) fn begin_item(world: &mut World, uid: u32, ref_id: u32) {
    let Some((what, length)) = reuse(world, ref_id) else {
        return;
    };
    if length < LONG {
        let ms = length.as_millis().try_into().expect("five minutes at most");
        return begin(world, uid, what, ms);
    }
    let mut ends = BTreeMap::from_iter(left(world, uid));
    ends.insert(ref_id, unix_now() + length.as_secs());
    let character = character(world, uid);
    world.state_mut::<Long>().0.insert(character, Ends(ends));
}

/// What waits after a use of the item `ref_id`, and for how long.
fn reuse(world: &World, ref_id: u32) -> Option<(Waiting, Duration)> {
    world.refdata().item(ref_id)?.reuse_delay()
}

/// The long waits of the character `uid` that are not over, with their ends.
fn left(world: &World, uid: u32) -> Vec<(u32, u64)> {
    let ends = world.state::<Long>().0.get(character(world, uid));
    let now = unix_now();
    let ends = ends.into_iter().flat_map(|ends| &ends.0);
    ends.map(|(item, end)| (*item, *end))
        .filter(|(_, end)| *end > now)
        .collect()
}

/// The character `uid` came into the game, at the login or after a teleport, and its client is
/// told how long it still waits.
fn replay(world: &mut World, uid: u32) {
    let now = unix_now();
    let waits = left(world, uid).into_iter();
    let waits = Vec::from_iter(waits.map(|(ref_id, end)| Cooldown {
        ref_id,
        cooldown: u32::try_from((end - now) * 1000).unwrap_or(u32::MAX),
    }));
    let Some(session) = world.session_of(uid).filter(|_| !waits.is_empty()) else {
        return;
    };
    let finished = CharacterFinished {
        item_cooldown_count: waits.len() as u8,
        item_cooldowns: waits,
        skill_cooldown_count: 0,
        skill_cooldowns: Vec::new(),
    };
    world.send(session, Packet::CharacterFinished(finished));
}

/// The client of the character `uid` is told for how many seconds it still has the penalty with
/// this number ([`WaitUpdate`]).
pub(crate) fn tell_penalty(world: &mut World, uid: u32, penalty: u8, seconds: u64) {
    let Some(session) = world.session_of(uid).filter(|_| seconds > 0) else {
        return;
    };
    let seconds = i32::try_from(seconds).unwrap_or(i32::MAX);
    let update = WaitUpdate::Penalty { penalty, seconds };
    world.send(session, Packet::WaitUpdate(update));
}

static WAITS: Table = Table {
    name: "item_waits",
    key: 2,
    columns: &["character_id", "item_id", "ends_at"],
    unique: &[],
};

impl Record for Ends {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (item, end) in &self.0 {
            let row = vec![character.into(), (*item).into(), (*end).into()];
            rows.add(&WAITS, row);
        }
    }
}

impl Persist for Long {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut waits: BTreeMap<u32, Ends> = BTreeMap::new();
        for row in store.read(&WAITS, &[])? {
            let mut row = Reader::new(&WAITS, &row);
            let ends = waits.entry(row.take()?).or_default();
            ends.0.insert(row.take()?, row.take()?);
        }
        Ok(Self(waits.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
