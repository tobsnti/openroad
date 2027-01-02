//! Accounts, characters and what they own, and the seam to what keeps them
//! (ADR 0013 §7).
//!
//! Idea: a [`Store`] knows rows and nothing about the game. It reads them and
//! writes a change set whole or not at all; which rows stand for a character is
//! said once, in [`crate::persist::tables`]. So [`MemoryStore`], which tests
//! and the bench use, and [`crate::pg_store::PgStore`] keep the same rows.
//! What asks a running store, and when, is [`crate::persist`].
//!
//! Passwords exist only as argon2id hashes. Checking one costs tens of
//! milliseconds by design, so [`verify`] belongs on a gateway connection's
//! thread, never in a step and never on the storage thread.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use argon2::password_hash::{PasswordHash, SaltString};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use packets::agent::character_data::SpawnPosition;
use rand_core::OsRng;

use crate::blue::BlueValues;
use crate::layer::Layer;
use crate::persist::rows::{Change, Row, Rows, Table, Value};
use crate::persist::tables::{self, Counters, CHANGE_SET};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(pub u32);

/// A character as the store keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    /// The store's id of the character, given when the store takes it in, as
    /// a database row's id. A drop names its owner by it (decision 0021 E3).
    pub id: u32,
    pub name: String,
    /// The characterdata row of the character's model.
    pub ref_id: u32,
    pub scale: u8,
    pub level: u8,
    /// The highest level it reached, which its record shows; the original's
    /// STR balance reckons with it (decision 0025 E6).
    pub max_level: u8,
    pub exp: u64,
    pub skill_exp: u32,
    pub gold: u64,
    pub skill_points: u32,
    pub strength: u16,
    pub intellect: u16,
    pub stat_points: u16,
    pub hp: u32,
    pub mp: u32,
    /// Slots in the inventory.
    pub inventory_size: u8,
    /// Mastery id and level.
    pub masteries: Vec<(u32, u8)>,
    /// The skills it has learned, by skilldata id.
    pub skills: Vec<u32>,
    pub position: Position,
    /// Where it was before it went into a layer, while it is in one
    /// ([`Character::lasting_place`]). It is not stored: no layer outlives the
    /// server.
    pub outside: Option<Position>,
    /// The gate building it returns to, by its ref, as the original keeps it
    /// (0x7059, decision 0028).
    pub return_point: u32,
    /// Where it last returned from with a return scroll and where it last
    /// died: the saved points kind 5 of 0x705A takes it back to (decision
    /// 0028). The original keeps them without a heading [V original server],
    /// and in a layer it takes the [`Character::lasting_place`] for them
    /// [F OpenVSRO, e404152d5].
    /// It also keeps the first on a guild recall and on a party summon
    /// [V original server], and in its siege and quest scripts [U]; this
    /// server has none of these.
    pub returned_from: Option<Position>,
    pub died_at: Option<Position>,
    /// The items the character wears, in the inventory slots 0 to 12, and the
    /// avatar items it wears, in the avatar slots.
    pub equipment: Vec<Item>,
    pub avatar: Vec<Item>,
    /// What the bag holds.
    pub bag: Vec<Item>,
}

/// The first inventory slot of the bag: the thirteen before it are worn, as
/// the original numbers a bag index plus 13 on the wire [V original builder].
pub const BAG_START: u8 = 13;

/// An item in the inventory or in the storage: its slot there (the bag's from
/// [`BAG_START`] on, the storage's from 0), its itemdata ref and how many the
/// stack holds (1 for an item that does not stack).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// The number that tells it from every other item there ever was. It keeps
    /// it wherever it goes: `Item { slot, ..item }`. A new item has 0, until
    /// the action that made it ends or the store takes it in.
    pub serial: u64,
    pub slot: u8,
    pub ref_id: u32,
    pub count: u16,
    /// How much of its durability is gone, nothing of a new item's.
    pub wear: u32,
    /// What elixirs strengthened it to, the +3 behind its name. That of a stone is how
    /// often, in percent, it changes another value of its item too.
    pub plus: u8,
    /// How many percent of the durability of its kind it lost for good to elixirs
    /// that failed, 99 at most.
    pub max_durability_cut: u8,
    /// The rolls of its white values ([`ItemDataRow::white_values`]). Without any,
    /// each of them is at its lower bound.
    ///
    /// [`ItemDataRow::white_values`]: sro_textdata::itemdata::ItemDataRow::white_values
    pub variance: u64,
    pub blue: BlueValues,
    /// The id of the character that bought it, if it is a good that goes from town to
    /// town: whose it is decides who may pick it up and sell it. 0 for nobody.
    pub bought_by: u32,
    /// When the time of an item that is awakened is over, in seconds since 1970
    /// ([`crate::spirit`]). 0 for one that never was.
    pub awake_until: u64,
    /// The monster that who uses it goes about as, 0 for one that turns nobody into any
    /// ([`Buff::captures`](crate::refdata::Buff::captures)).
    pub mask: u32,
}

/// The storage of an account: its gold and its items. The vSRO database keeps
/// it per account, not per character (decision 0023 E5) [U].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Storage {
    pub gold: u64,
    pub items: Vec<Item>,
}

/// The slots of a storage to which none were added, as the vSRO server announced them in
/// both captured openings (0x3049 starting `96`) [V capture, peer vSRO].
pub const STORAGE_SIZE: u8 = 150;

impl Item {
    /// A new item.
    pub fn new(slot: u8, ref_id: u32, count: u16) -> Item {
        Item {
            serial: 0,
            slot,
            ref_id,
            count,
            wear: 0,
            plus: 0,
            max_durability_cut: 0,
            variance: 0,
            blue: BlueValues::NONE,
            bought_by: 0,
            awake_until: 0,
            mask: 0,
        }
    }

    /// A single piece of `ref_id` in `slot`.
    pub fn one(slot: u8, ref_id: u32) -> Item {
        Item::new(slot, ref_id, 1)
    }

    /// Takes `count` off the stack. They are a new item, in `slot`.
    pub fn split(&mut self, slot: u8, count: u16) -> Item {
        self.count -= count;
        Item {
            serial: 0,
            slot,
            count,
            ..*self
        }
    }

    /// Whether one stack may hold both: not what different characters bought
    /// [F OpenVSRO, e404152d5].
    pub fn stacks_with(&self, other: &Item) -> bool {
        (self.ref_id, self.bought_by) == (other.ref_id, other.bought_by)
    }
}

/// The return point of a character that has designated none: Jangan's gate
/// building, in the start town of the Chinese characters (decision 0028 E5)
/// [U].
const FIRST_RETURN_POINT: u32 = 2094;

impl Character {
    /// A new character of level 1. STR, INT, HP and MP are those of all 355
    /// entries of level 1 in the vSRO server's lobby lists, the gold and the
    /// slots those of the 10 records of a first entry [V capture, peer vSRO].
    /// These also had 100,000 skill points, likely a setting of that server
    /// [U], which are not given here. Masteries and items are the caller's to
    /// give.
    pub fn new(name: &str, ref_id: u32, scale: u8, position: Position) -> Character {
        Character {
            id: 0,
            name: name.to_owned(),
            ref_id,
            scale,
            level: 1,
            max_level: 1,
            exp: 0,
            skill_exp: 0,
            gold: 0,
            skill_points: 0,
            strength: 20,
            intellect: 20,
            stat_points: 0,
            hp: 200,
            mp: 200,
            inventory_size: 109,
            masteries: Vec::new(),
            skills: Vec::new(),
            position,
            outside: None,
            return_point: FIRST_RETURN_POINT,
            returned_from: None,
            died_at: None,
            equipment: Vec::new(),
            avatar: Vec::new(),
            bag: Vec::new(),
        }
    }

    /// It is at `place` at once, in whatever layer that is.
    pub(crate) fn go_to(&mut self, place: Position) {
        let from = self.lasting_place();
        self.outside = (place.layer != Layer::SHARED).then_some(from);
        self.position = place;
    }

    /// Its place in the world that all share: where it is, or from where it went
    /// into its layer. There it comes back after its session, and what remembers
    /// a place of it takes this one [F OpenVSRO, e404152d5].
    pub(crate) fn lasting_place(&self) -> Position {
        self.outside.unwrap_or(self.position)
    }

    /// The empty slots of the bag, the first one first.
    pub fn free_slots(&self) -> impl Iterator<Item = u8> + '_ {
        let bag = BAG_START..self.inventory_size;
        bag.filter(|slot| self.bag.iter().all(|item| item.slot != *slot))
    }

    /// Whatever it wears and carries.
    pub(crate) fn items(&self) -> impl Iterator<Item = &Item> {
        let worn = self.equipment.iter().chain(&self.avatar);
        worn.chain(&self.bag)
    }

    /// [`Character::items`]
    pub(crate) fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let worn = self.equipment.iter_mut().chain(&mut self.avatar);
        worn.chain(&mut self.bag)
    }

    /// All of it but its place, HP and MP, which change all the time: what is
    /// written as soon as it changes ([`crate::persist`]). A new field has to
    /// be put on one of the two sides here.
    pub(crate) fn lasting(&self) -> impl PartialEq + '_ {
        let Character {
            id,
            name,
            ref_id,
            scale,
            level,
            max_level,
            exp,
            skill_exp,
            gold,
            skill_points,
            strength,
            intellect,
            stat_points,
            hp: _,
            mp: _,
            inventory_size,
            masteries,
            skills,
            position: _,
            outside,
            return_point,
            returned_from,
            died_at,
            equipment,
            avatar,
            bag,
        } = self;
        (
            (id, name, ref_id, scale, level, max_level, exp, skill_exp),
            (gold, skill_points, strength, intellect, stat_points),
            (inventory_size, masteries, skills, equipment, avatar, bag),
            (outside, return_point, returned_from, died_at),
        )
    }

    /// The worn items the lobby list (0xB007) and the spawn (0x3015) show, with
    /// their plus: the inventory slots 0 to 8 in slot order, the last that of the
    /// suit of a job [F OpenVSRO, e404152d5]. The captured 323 lobby characters and
    /// 117 player spawns have 6 to 8 items each, and nobody wears a suit
    /// [V capture, peer vSRO].
    pub fn shown_equipment(&self) -> Vec<(u32, u8)> {
        let mut worn = self.equipment.clone();
        worn.retain(|item| item.slot < 9);
        shown(worn)
    }

    /// The worn avatar items, in slot order, with their plus.
    pub fn shown_avatar(&self) -> Vec<(u32, u8)> {
        shown(self.avatar.clone())
    }
}

fn shown(mut worn: Vec<Item>) -> Vec<(u32, u8)> {
    worn.sort_unstable_by_key(|item| item.slot);
    let worn = worn.into_iter();
    worn.map(|item| (item.ref_id, item.plus)).collect()
}

/// Where a character stands: region, coordinates within it, heading, and layer.
/// A place that follows from another is written `Position { x, ..other }`, one
/// from the user's data [`Position::at`], so that only who puts something into a
/// layer names one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: u16,
    pub layer: Layer,
}

impl Position {
    /// A place in the world that all share, facing 0.
    pub const fn at(region: u16, x: f32, y: f32, z: f32) -> Position {
        Position {
            region,
            x,
            y,
            z,
            heading: 0,
            layer: Layer::SHARED,
        }
    }

    /// The same place, facing `heading`.
    pub const fn facing(self, heading: u16) -> Position {
        Position { heading, ..self }
    }

    /// The same place in `layer`.
    pub const fn in_layer(self, layer: Layer) -> Position {
        Position { layer, ..self }
    }
}

impl From<Position> for SpawnPosition {
    fn from(p: Position) -> Self {
        SpawnPosition {
            region: p.region,
            x: p.x,
            y: p.y,
            z: p.z,
            heading: p.heading,
        }
    }
}

/// What keeps the rows. An error is final: a server whose store failed ends
/// ([`crate::persist::stop`]).
pub trait Store {
    /// The rows of `table` that hold these values in these columns, in the
    /// order of their keys.
    fn read(
        &self,
        table: &'static Table,
        only: &[(&'static str, Value)],
    ) -> Result<Vec<Row>, String>;

    /// Makes `changes` in one go. Each must find its row as it was before, or
    /// no row where one is new, and what a table wants to be unique has to be
    /// so once all are made. On an error nothing of it was written.
    fn write(&self, changes: &[Change]) -> Result<(), String>;

    /// The account `username` names, with its password hash (PHC string).
    fn account(&self, username: &str) -> Result<Option<(AccountId, String)>, String> {
        tables::read_account(self, username)
    }

    /// The characters of `account`, in the order the lobby lists them.
    fn characters(&self, account: AccountId) -> Result<Vec<Character>, String> {
        tables::read_characters(self, account)
    }

    /// The storage of `account`.
    fn storage(&self, account: AccountId) -> Result<Storage, String> {
        tables::read_storage(self, account)
    }
}

/// The admin seed: the account `username` with `password`, its characters and
/// its storage. Each character gets the next id and each item the next serial
/// number. `None` if an account of that name exists already, which stays as it
/// is.
pub fn seed_account(
    store: &dyn Store,
    username: &str,
    password: &str,
    characters: &[Character],
    mut storage: Storage,
) -> Result<Option<AccountId>, String> {
    if store.account(username)?.is_some() {
        return Ok(None);
    }
    let mut counters = Counters::read(store)?;
    let (mut before, mut after) = (Rows::default(), Rows::default());
    counters.add_rows(&mut before);
    counters.next(CHANGE_SET);
    let account = counters.next_account();
    tables::add_account(&mut after, account, username, &hash_password(password));
    for character in characters {
        let mut character = Character {
            id: counters.next_character(),
            ..character.clone()
        };
        character.items_mut().for_each(|item| item.serial = 0);
        counters.number(character.items_mut());
        tables::add_character(&mut after, account, &character);
    }
    storage.items.iter_mut().for_each(|item| item.serial = 0);
    counters.number(&mut storage.items);
    tables::add_storage(&mut after, account, &storage);
    counters.add_rows(&mut after);
    store.write(&before.changes_to(after))?;
    Ok(Some(account))
}

/// The account `username` names, if `password` is its password.
pub fn login(store: &dyn Store, username: &str, password: &str) -> Option<AccountId> {
    verify(store.account(username).ok()?, password)
}

/// The account found, if there is one and `password` is its password.
pub fn verify(found: Option<(AccountId, String)>, password: &str) -> Option<AccountId> {
    let (account, hash) = found?;
    let hash = PasswordHash::new(&hash).ok()?;
    let checked = Argon2::default().verify_password(password.as_bytes(), &hash);
    checked.is_ok().then_some(account)
}

/// `password` as an argon2id hash with a fresh salt.
fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .expect("argon2id with its default parameters hashes any password")
        .to_string()
}

/// The store in memory, for tests and the bench: the same rows, gone with the
/// process.
#[derive(Default)]
pub struct MemoryStore {
    tables: Mutex<Tables>,
}

/// The rows of each table by their keys.
type Tables = BTreeMap<&'static str, BTreeMap<Row, Row>>;

impl MemoryStore {
    /// [`seed_account`], for a store that has no account of that name.
    pub fn add_account(
        &mut self,
        username: &str,
        password: &str,
        characters: Vec<Character>,
    ) -> AccountId {
        let account = seed_account(self, username, password, &characters, Storage::default());
        account.expect("the store takes it").expect("a new name")
    }

    fn tables(&self) -> MutexGuard<'_, Tables> {
        self.tables.lock().expect("no store user panicked")
    }
}

impl Store for MemoryStore {
    fn read(
        &self,
        table: &'static Table,
        only: &[(&'static str, Value)],
    ) -> Result<Vec<Row>, String> {
        let at = only.iter().map(|(column, _)| table.position(column));
        let at: Vec<usize> = at.collect::<Result<_, _>>()?;
        let tables = self.tables();
        let rows = tables
            .get(table.name)
            .into_iter()
            .flat_map(BTreeMap::values);
        let wanted = |row: &&Row| at.iter().zip(only).all(|(at, (_, v))| row[*at] == *v);
        Ok(rows.filter(wanted).cloned().collect())
    }

    fn write(&self, changes: &[Change]) -> Result<(), String> {
        let mut tables = self.tables();
        let mut written = tables.clone();
        for Change {
            table,
            before,
            after,
        } in changes
        {
            let rows = written.entry(table.name).or_default();
            if let Some(before) = before {
                let found = rows.remove(&before[..table.key]);
                if found.as_ref() != Some(before) {
                    return Err(format!("{}: {found:?} is not {before:?}", table.name));
                }
            }
            if let Some(after) = after {
                if let Some(other) = rows.insert(after[..table.key].to_vec(), after.clone()) {
                    return Err(format!("{}: {other:?} is there already", table.name));
                }
            }
        }
        for change in changes {
            check_unique(change.table, &written[change.table.name])?;
        }
        *tables = written;
        Ok(())
    }
}

/// An error if two of `rows` agree in what `table` wants to be unique.
fn check_unique(table: &Table, rows: &BTreeMap<Row, Row>) -> Result<(), String> {
    if table.unique.is_empty() {
        return Ok(());
    }
    let at = table.unique.iter().map(|column| table.position(column));
    let at: Vec<usize> = at.collect::<Result<_, _>>()?;
    let mut seen = BTreeSet::new();
    for row in rows.values() {
        let values: Vec<&Value> = at.iter().map(|at| &row[*at]).collect();
        if !seen.insert(values) {
            let (name, unique) = (table.name, table.unique);
            return Err(format!(
                "{name}: {row:?} shares its {unique:?} with another"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::testing::character;

    #[test]
    fn only_the_password_logs_in() {
        let mut store = MemoryStore::default();
        let admin = store.add_account("admin", "secret", Vec::new());
        assert_eq!(login(&store, "admin", "secret"), Some(admin));
        assert_eq!(login(&store, "admin", "Secret"), None);
        assert_eq!(login(&store, "nobody", "secret"), None);
        let (_, hash) = store.account("admin").unwrap().expect("the account exists");
        assert!(hash.starts_with("$argon2id$"), "stored as {hash}");
    }

    /// The store gives each character it takes in the next id, across
    /// accounts.
    #[test]
    fn each_character_gets_the_next_id() {
        let hero = |name| character(name, 969.0, 1419.0);
        let mut store = MemoryStore::default();
        let a = store.add_account("a", "a", vec![hero("A1"), hero("A2")]);
        let b = store.add_account("b", "b", vec![hero("B1")]);
        let ids = |account| -> Vec<u32> {
            let characters = store.characters(account).unwrap();
            characters.iter().map(|c| c.id).collect()
        };
        assert_eq!((ids(a), ids(b)), (vec![1, 2], vec![3]));
    }
}
