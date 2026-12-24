//! What outlives a session, behind one seam (ADR 0013 §7).
//!
//! Accounts and characters are read through [`Store`]: [`MemoryStore`] for
//! tests, a Postgres store later. The simulation step never reads the store:
//! the gateway reads an account's characters where it checks the password,
//! and they travel with the ticket (`World::admit`). Passwords exist only as
//! argon2id hashes. Checking one costs tens of milliseconds by design, so
//! [`login`] belongs where the gateway checks a password, never in a step.

use std::sync::{Mutex, MutexGuard};

use argon2::password_hash::{PasswordHash, SaltString};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use packets::agent::character_data::SpawnPosition;
use rand_core::OsRng;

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
    /// The gate building it returns to, by its ref, as the original keeps it
    /// (0x7059, decision 0028).
    pub return_point: u32,
    /// Where it last returned from with a return scroll and where it last
    /// died: the saved points kind 5 of 0x705A takes it back to (decision
    /// 0028). The original keeps them without a heading [V original server],
    /// and likely only in its normal world [U], the one world this server has.
    /// It also keeps the first on a guild recall and on a party summon
    /// [V original server], and in its siege and quest scripts [U]; this
    /// server has none of these.
    pub returned_from: Option<Position>,
    pub died_at: Option<Position>,
    /// The items the character wears, in the inventory slots 0 to 12. The
    /// avatar items it wears: avatar slot and ref; nothing moves them yet.
    pub equipment: Vec<Item>,
    pub avatar: Vec<(u8, u32)>,
    /// What the bag holds. The PostgreSQL store does not keep it yet.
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
    pub slot: u8,
    pub ref_id: u32,
    pub count: u16,
}

/// The storage of an account: its gold and its items. The vSRO database keeps
/// it per account, not per character (decision 0023 E5) [U].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Storage {
    pub gold: u64,
    pub items: Vec<Item>,
}

/// The storage's slots, as the vSRO server announced them in both captured
/// openings (0x3049 starting `96`) [V capture, peer vSRO].
pub const STORAGE_SIZE: u8 = 150;

impl Item {
    /// A single piece of `ref_id` in `slot`.
    pub fn one(slot: u8, ref_id: u32) -> Item {
        Item {
            slot,
            ref_id,
            count: 1,
        }
    }
}

impl Character {
    /// The empty slots of the bag, the first one first.
    pub fn free_slots(&self) -> impl Iterator<Item = u8> + '_ {
        let bag = BAG_START..self.inventory_size;
        bag.filter(|slot| self.bag.iter().all(|item| item.slot != *slot))
    }

    /// The worn items the lobby list (0xB007) and the spawn (0x3015) show, with
    /// their plus: the inventory slots 0 to 7 in slot order, as the vSRO server
    /// lists them (323 lobby characters and 117 player spawns, 6 to 8 items
    /// each, none from slot 8 or above) [V capture, peer vSRO]. A static item
    /// has plus 0.
    pub fn shown_equipment(&self) -> Vec<(u32, u8)> {
        let mut worn = self.equipment.clone();
        worn.retain(|item| item.slot < 8);
        worn.sort_unstable_by_key(|item| item.slot);
        worn.into_iter().map(|item| (item.ref_id, 0)).collect()
    }

    /// The worn avatar items, in slot order, each with plus 0.
    pub fn shown_avatar(&self) -> Vec<(u32, u8)> {
        let mut worn = self.avatar.clone();
        worn.sort_unstable();
        worn.into_iter().map(|(_, ref_id)| (ref_id, 0)).collect()
    }
}

/// Where a character stands: region, coordinates within it, and heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: u16,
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

/// What one accepted action changed, written as a whole or not at all
/// (ADR 0013 §7): a trade changes two characters at once. A character is
/// named by its name, which is unique.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub characters: Vec<Character>,
}

pub trait Store {
    /// The account `username` names, with its password hash (PHC string).
    fn account(&self, username: &str) -> Option<(AccountId, String)>;
    /// The characters of `account`, in the order the lobby lists them.
    fn characters(&self, account: AccountId) -> Vec<Character>;
    /// The storage of `account`.
    fn storage(&self, account: AccountId) -> Storage;
    /// Writes `changes` in one go; on an error nothing of it was written.
    fn commit(&self, changes: &Changes) -> Result<(), String>;
}

/// The account `username` names, if `password` is its password.
pub fn login(store: &dyn Store, username: &str, password: &str) -> Option<AccountId> {
    let (account, hash) = store.account(username)?;
    let hash = PasswordHash::new(&hash).ok()?;
    let checked = Argon2::default().verify_password(password.as_bytes(), &hash);
    checked.is_ok().then_some(account)
}

/// `password` as an argon2id hash with a fresh salt.
pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .expect("argon2id with its default parameters hashes any password")
        .to_string()
}

#[derive(Default)]
pub struct MemoryStore {
    accounts: Mutex<Vec<Account>>,
}

struct Account {
    username: String,
    password_hash: String,
    characters: Vec<Character>,
    storage: Storage,
}

impl MemoryStore {
    /// Add an account, as the admin seed of a fresh store does. Each of its
    /// characters gets the next id, as a new database row does.
    pub fn add_account(
        &mut self,
        username: &str,
        password: &str,
        characters: Vec<Character>,
    ) -> AccountId {
        let accounts = self.accounts.get_mut().expect("no store user panicked");
        let mut id: u32 = accounts.iter().map(|a| a.characters.len() as u32).sum();
        let characters = characters
            .into_iter()
            .map(|c| {
                id += 1;
                Character { id, ..c }
            })
            .collect();
        accounts.push(Account {
            username: username.to_owned(),
            password_hash: hash_password(password),
            characters,
            storage: Storage::default(),
        });
        AccountId(accounts.len() as u32)
    }

    /// Fill the storage of `account`, as the bench does from its fixture.
    pub fn set_storage(&mut self, account: AccountId, storage: Storage) {
        let accounts = self.accounts.get_mut().expect("no store user panicked");
        let index = account.0.checked_sub(1).map(|i| i as usize);
        if let Some(a) = index.and_then(|i| accounts.get_mut(i)) {
            a.storage = storage;
        }
    }

    fn accounts(&self) -> MutexGuard<'_, Vec<Account>> {
        self.accounts.lock().expect("no store user panicked")
    }
}

impl Store for MemoryStore {
    fn account(&self, username: &str) -> Option<(AccountId, String)> {
        let accounts = self.accounts();
        let index = accounts.iter().position(|a| a.username == username)?;
        let account = AccountId(index as u32 + 1);
        Some((account, accounts[index].password_hash.clone()))
    }

    fn characters(&self, account: AccountId) -> Vec<Character> {
        let index = account.0.checked_sub(1).map(|i| i as usize);
        let accounts = self.accounts();
        index
            .and_then(|i| accounts.get(i))
            .map(|a| a.characters.clone())
            .unwrap_or_default()
    }

    fn storage(&self, account: AccountId) -> Storage {
        let index = account.0.checked_sub(1).map(|i| i as usize);
        let accounts = self.accounts();
        index
            .and_then(|i| accounts.get(i))
            .map(|a| a.storage.clone())
            .unwrap_or_default()
    }

    fn commit(&self, changes: &Changes) -> Result<(), String> {
        let mut accounts = self.accounts();
        let mut slots = Vec::with_capacity(changes.characters.len());
        for changed in &changes.characters {
            let slot = accounts.iter().enumerate().find_map(|(a, account)| {
                let c = account
                    .characters
                    .iter()
                    .position(|c| c.name == changed.name)?;
                Some((a, c))
            });
            slots.push(slot.ok_or_else(|| format!("no character {}", changed.name))?);
        }
        for ((a, c), changed) in slots.into_iter().zip(&changes.characters) {
            accounts[a].characters[c] = changed.clone();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_password_logs_in() {
        let mut store = MemoryStore::default();
        let admin = store.add_account("admin", "secret", Vec::new());
        assert_eq!(login(&store, "admin", "secret"), Some(admin));
        assert_eq!(login(&store, "admin", "Secret"), None);
        assert_eq!(login(&store, "nobody", "secret"), None);
        let (_, hash) = store.account("admin").expect("the account exists");
        assert!(hash.starts_with("$argon2id$"), "stored as {hash}");
    }

    fn named(name: &str) -> Character {
        Character {
            id: 0,
            name: name.to_owned(),
            ref_id: 1907,
            scale: 34,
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
            inventory_size: 45,
            masteries: Vec::new(),
            skills: Vec::new(),
            position: Position {
                region: 25000,
                x: 969.0,
                y: 0.0,
                z: 1419.0,
                heading: 0,
            },
            return_point: 2094,
            returned_from: None,
            died_at: None,
            equipment: Vec::new(),
            avatar: Vec::new(),
            bag: Vec::new(),
        }
    }

    /// The store gives each character it takes in the next id, across
    /// accounts.
    #[test]
    fn each_character_gets_the_next_id() {
        let mut store = MemoryStore::default();
        let a = store.add_account("a", "a", vec![named("A1"), named("A2")]);
        let b = store.add_account("b", "b", vec![named("B1")]);
        let ids =
            |account| -> Vec<u32> { store.characters(account).iter().map(|c| c.id).collect() };
        assert_eq!((ids(a), ids(b)), (vec![1, 2], vec![3]));
    }

    /// A commit is all or nothing: one character the store does not know
    /// keeps the other's change out too.
    #[test]
    fn a_commit_writes_all_of_it_or_nothing() {
        let mut store = MemoryStore::default();
        let admin = store.add_account("admin", "secret", vec![named("Hero")]);
        let hero = Character {
            id: 1,
            ..named("Hero")
        };
        let mut moved = hero.clone();
        moved.position.x = 1119.0;
        let both = Changes {
            characters: vec![moved.clone(), named("Nobody")],
        };
        assert_eq!(store.commit(&both), Err("no character Nobody".to_owned()));
        assert_eq!(store.characters(admin), [hero]);
        let one = Changes {
            characters: vec![moved.clone()],
        };
        assert_eq!(store.commit(&one), Ok(()));
        assert_eq!(store.characters(admin), [moved]);
    }
}
