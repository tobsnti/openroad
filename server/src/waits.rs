//! For how long a character cannot use an item or cast a skill again. A potion holds up the next
//! of its kind. What an item's row names beside its `COOLTIME` waits with it: all items of a group,
//! or the item alone ([`Waiting`]). A skill waits with those of its group. Every feature that lets
//! something wait asks and says so here.
//!
//! A wait of less than five minutes is forgotten when its character leaves the game, but not by a
//! teleport. A longer one runs on meanwhile, and the client is told of it whenever the character
//! comes into the world (0x3077) [F OpenVSRO, e404152d5: PC_BLOCK_1F40].

use std::collections::{BTreeMap, HashMap};

use packets::agent::prelude::{CharacterFinished, Cooldown, ITEM_USE_ERROR_REUSE_DELAY};
use packets::agent::wait::WaitUpdate;
use packets::Packet;
use sro_textdata::itemdata::Waiting;

use crate::clock::unix_now;
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::refdata::{cooldown_group, Cast};
use crate::registrar::Registrar;
use crate::store::Store;
use crate::tick::steps;
use crate::world::World;

#[cfg(test)]
mod tests;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Waits>();
    let tables = &[include_str!("waits/migrations/0001_waits.sql")];
    r.persist::<Long>("waits", tables);
    r.on_enter(resume);
    r.on_leave(|world, uid| {
        if world.session_of(uid).is_none() {
            let character = character(world, uid);
            world.state_mut::<Waits>().0.remove(&character);
        }
    });
    r.on_erase(|world, character| {
        world.state_mut::<Long>().0.remove(character.id);
    });
}

/// From so many milliseconds on, a wait outlives the visit of its character.
const LONG: u32 = 300_000;

/// The step from which on each thing can be used again, by the characters' ids in the store: a
/// teleport gives a character another uid.
#[derive(Default)]
struct Waits(BTreeMap<u32, HashMap<What, u64>>);

/// What waits as one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum What {
    Items(Waiting),
    /// The skills of a group: each is checked by this alone, which every cast of one of them sets
    /// [V original server]. In the user's data SMASH A and D share group 2, and PIERCE A has 17.
    Skills(u8),
    /// A skill of no group.
    Skill(u32),
}

impl What {
    /// What waits with the skill `id` of `group`, which is 0 for none.
    fn with_skill(id: u32, group: u8) -> Self {
        match group {
            0 => Self::Skill(id),
            _ => Self::Skills(group),
        }
    }
}

/// The long waits, by the characters' ids in the store.
struct Long(Kept<Ends>);

/// The second each of them ends at, in Unix time, by what began it.
#[derive(Clone, Default)]
struct Ends(BTreeMap<Used, u64>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Used {
    Item(u32),
    Skill(u32),
}

/// The id in the store of the character `uid`.
fn character(world: &World, uid: u32) -> u32 {
    let player = world.player(uid).expect("who uses or casts is a player");
    player.character.id
}

/// Whether the character `uid` can use `what` now, or the refusal.
pub(crate) fn may_use(world: &World, uid: u32, what: Waiting) -> Result<(), u16> {
    match waits(world, uid, What::Items(what)) {
        true => Err(ITEM_USE_ERROR_REUSE_DELAY),
        false => Ok(()),
    }
}

/// The character `uid` cannot use `what` again for so many milliseconds.
pub(crate) fn begin(world: &mut World, uid: u32, what: Waiting, ms: u32) {
    set(world, uid, What::Items(what), ms);
}

/// As [`may_use`], by what the row of the item `ref_id` says.
pub(crate) fn may_use_item(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    reuse(world, ref_id).map_or(Ok(()), |(what, _)| may_use(world, uid, what))
}

/// The character `uid` used the item `ref_id`, and what its row says waits from now on.
pub(crate) fn begin_item(world: &mut World, uid: u32, ref_id: u32) {
    if let Some((what, ms)) = reuse(world, ref_id) {
        start(world, uid, Used::Item(ref_id), What::Items(what), ms);
    }
}

/// Whether the character `uid` cannot cast `skill` yet.
pub(crate) fn skill_waits(world: &World, uid: u32, skill: &Cast) -> bool {
    waits(world, uid, What::with_skill(skill.skill, skill.group))
}

/// The character `uid` cast `skill` and cannot do so again for so many milliseconds.
pub(crate) fn begin_skill(world: &mut World, uid: u32, skill: &Cast, ms: u32) {
    let what = What::with_skill(skill.skill, skill.group);
    start(world, uid, Used::Skill(skill.skill), what, ms);
}

/// What waits after a use of the item `ref_id`, and for how many milliseconds.
fn reuse(world: &World, ref_id: u32) -> Option<(Waiting, u32)> {
    let (what, length) = world.refdata().item(ref_id)?.reuse_delay()?;
    Some((what, u32::try_from(length.as_millis()).ok()?))
}

fn waits(world: &World, uid: u32, what: What) -> bool {
    let waits = world.state::<Waits>().0.get(&character(world, uid));
    let from = waits.and_then(|waits| waits.get(&what));
    from.is_some_and(|from| *from > world.steps())
}

fn set(world: &mut World, uid: u32, what: What, ms: u32) {
    let from = world.steps() + steps(ms);
    let character = character(world, uid);
    let waits = &mut world.state_mut::<Waits>().0;
    waits.entry(character).or_default().insert(what, from);
}

/// As [`set`], and it is kept if it is long.
fn start(world: &mut World, uid: u32, used: Used, what: What, ms: u32) {
    set(world, uid, what, ms);
    if ms >= LONG {
        let mut ends = BTreeMap::from_iter(left(world, uid));
        ends.insert(used, unix_now() + u64::from(ms / 1000));
        let character = character(world, uid);
        world.state_mut::<Long>().0.insert(character, Ends(ends));
    }
}

/// The long waits of the character `uid` that are not over, with their ends.
fn left(world: &World, uid: u32) -> Vec<(Used, u64)> {
    let ends = world.state::<Long>().0.get(character(world, uid));
    let now = unix_now();
    let ends = ends.into_iter().flat_map(|ends| &ends.0);
    ends.map(|(used, end)| (*used, *end))
        .filter(|(_, end)| *end > now)
        .collect()
}

/// The character `uid` came into the game, at the login or after a teleport: its long waits go on,
/// and its client is told of them.
fn resume(world: &mut World, uid: u32) {
    let now = unix_now();
    let [mut items, mut skills] = [Vec::new(), Vec::new()];
    for (used, end) in left(world, uid) {
        let cooldown = u32::try_from((end - now) * 1000).unwrap_or(u32::MAX);
        let (what, ref_id, told) = match used {
            Used::Item(id) => {
                let what = reuse(world, id).map(|(what, _)| What::Items(what));
                (what, id, &mut items)
            }
            Used::Skill(id) => {
                let row = world.refdata().skill(id);
                let what = row.map(|row| What::with_skill(id, cooldown_group(row)));
                (what, id, &mut skills)
            }
        };
        if let Some(what) = what {
            set(world, uid, what, cooldown);
            told.push(Cooldown { ref_id, cooldown });
        }
    }
    let nothing = items.is_empty() && skills.is_empty();
    let Some(session) = world.session_of(uid).filter(|_| !nothing) else {
        return;
    };
    let finished = CharacterFinished {
        item_cooldown_count: items.len() as u8,
        item_cooldowns: items,
        skill_cooldown_count: skills.len() as u8,
        skill_cooldowns: skills,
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
    name: "waits",
    key: 3,
    columns: &["character_id", "is_skill", "used_id", "ends_at"],
    unique: &[],
};

impl Record for Ends {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (used, end) in &self.0 {
            let (is_skill, id) = match *used {
                Used::Item(id) => (false, id),
                Used::Skill(id) => (true, id),
            };
            let row = vec![character.into(), is_skill.into(), id.into(), (*end).into()];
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
            let used = match row.take()? {
                true => Used::Skill(row.take()?),
                false => Used::Item(row.take()?),
            };
            ends.0.insert(used, row.take()?);
        }
        Ok(Self(waits.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
