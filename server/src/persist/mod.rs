//! What outlives the process: every action's changes as one transaction, in the
//! order the actions happened (ADR 0018).
//!
//! Idea: a module changes the characters in the world and has nothing else to
//! do. When an action ends, a request's handler or a step, the world compares
//! each character it touched with what the store has of it. The rows that
//! differ, of all these characters together, are the action's change set
//! ([`rows`]). Change sets and questions to the store wait in one queue, which
//! one thread works off in order ([`serve`]). So the store always holds the
//! world as it was at the end of some action, whenever the process dies, and a
//! login reads everything that was written before it.
//!
//! The world does not wait for the store. When the store fails, the process
//! ends ([`stop`]): later change sets build on the one that is missing.
//!
//! In-process, as in tests, the world still has the store and does its orders
//! itself when an action ends. A server hands the store to its storage thread
//! ([`World::take_store`]), and nothing in the world can reach it any more.

mod kept;
pub mod rows;
pub mod tables;
#[cfg(test)]
mod tests;
pub(crate) mod waits;

pub use kept::{Kept, Record};

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::players::Players;
use crate::store::{AccountId, Character, Item, Storage, Store};
use crate::tick::{fires, STEPS_PER_SECOND};
use crate::world::{SessionId, World};
use rows::{Change, Rows};
use tables::{Counters, Passed, CHANGE_SET};

/// What changes all the time, a character's place, HP and MP, is written along
/// with any other change of the character, when it leaves, and at the latest
/// after this many steps, 60 s [S]. The original's interval is unknown [U].
const SNAPSHOT_STEPS: u64 = 60 * STEPS_PER_SECOND;

/// How many orders may wait for the store: what a store that does 2,000 a
/// second gets done in [`PATIENCE`] [S]. Logins do not fill it, since a
/// connection has one question in it at most.
pub const QUEUE: usize = 10_000;

/// How long the world stands still for a full queue before the process ends
/// [S].
pub const PATIENCE: Duration = Duration::from_secs(5);

/// The exit code of a server whose store failed.
pub const STORE_FAILED: i32 = 3;

/// The state of a module that outlives the process
/// ([`Registrar::persist`](crate::registrar::Registrar::persist)).
pub trait Persist: Sized {
    /// All of it, when the server starts.
    fn load(store: &dyn Store) -> Result<Self, String>;

    /// The rows of what the action that ends here touched, as they were before
    /// it and as they are now. Usually [`Kept::changed`].
    fn changed(&mut self, before: &mut Rows, after: &mut Rows);
}

/// What makes a module's tables, step by step. A step that was applied to a
/// database is never edited; a change is a new one at the end.
#[derive(Clone, Copy, Debug)]
pub struct Migrations {
    /// The name the database knows them by.
    pub owner: &'static str,
    pub steps: &'static [&'static str],
}

/// Something for the store to do. The orders are done in the order they were
/// given.
pub enum Order {
    /// A change set: its number and its changes, one transaction.
    Write(u64, Vec<Change>),
    /// A question. What it brings the world, if anything, is applied there.
    Ask(Question),
}

pub type Question = Box<dyn FnOnce(&dyn Store) -> Result<Option<Answer>, String> + Send>;
pub type Answer = Box<dyn FnOnce(&mut World) + Send>;

impl Order {
    pub fn run(self, store: &dyn Store) -> Result<Option<Answer>, String> {
        match self {
            Order::Write(number, changes) => {
                let written = store.write(&changes).map(|()| None);
                written.map_err(|why| format!("change set {number} was not written: {why}"))
            }
            Order::Ask(question) => question(store),
        }
    }
}

/// The question for the account `username` names, with its password hash, and
/// where the answer arrives.
pub fn ask_account(username: &str) -> (Question, Receiver<Option<(AccountId, String)>>) {
    let (reply, answer) = mpsc::channel();
    let username = username.to_owned();
    let question = move |store: &dyn Store| {
        // Whoever asked may have left meanwhile.
        let _ = reply.send(store.account(&username)?);
        Ok(None)
    };
    (Box::new(question), answer)
}

/// The question for what `account` has, which `loaded` takes into the world.
pub(crate) fn ask_content(
    account: AccountId,
    loaded: impl FnOnce(&mut World, Vec<Character>, Storage) + Send + 'static,
) -> Question {
    Box::new(move |store| {
        let (characters, storage) = (store.characters(account)?, store.storage(account)?);
        let answer = move |world: &mut World| loaded(world, characters, storage);
        Ok(Some(Box::new(answer)))
    })
}

/// The storage thread: does the orders one after the other and hands the
/// answers on, until the queue's other end is gone or an order fails.
pub fn serve(
    store: &dyn Store,
    queue: Receiver<Order>,
    mut answer: impl FnMut(Answer),
) -> Result<(), String> {
    for order in queue {
        if let Some(brought) = order.run(store)? {
            answer(brought);
        }
    }
    Ok(())
}

/// Puts `order` in the queue. A full one is waited for, for `patience` at most.
pub fn enqueue(
    queue: &SyncSender<Order>,
    mut order: Order,
    patience: Duration,
) -> Result<(), String> {
    let started = Instant::now();
    loop {
        order = match queue.try_send(order) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Full(_)) if started.elapsed() >= patience => {
                return Err(format!("the queue has been full for {patience:?}"));
            }
            Err(TrySendError::Full(order)) => order,
            Err(TrySendError::Disconnected(_)) => {
                return Err("the storage thread has ended".to_owned())
            }
        };
        thread::sleep(Duration::from_millis(1));
    }
}

/// Ends the process because the store failed. What the world has done since is
/// lost, for every character alike; the next start reads the store as the last
/// change set left it.
pub fn stop(why: &str) -> ! {
    eprintln!("store: {why}; the server ends");
    std::process::exit(STORE_FAILED)
}

/// The world's side of the store.
pub(crate) struct Saving {
    /// The store, until a storage thread takes it.
    store: Option<Arc<dyn Store + Send + Sync>>,
    /// The orders given and not yet handed on.
    orders: Vec<Order>,
    /// The numbers given out so far, and those the store has, or will have
    /// once the orders are done.
    counters: Counters,
    counted: Counters,
    /// Every character there is, by its name in small letters.
    names: BTreeMap<String, u32>,
    /// The accounts that are logged in, by their session.
    held: BTreeMap<SessionId, Held>,
    /// Their sessions, by the account.
    holders: BTreeMap<AccountId, SessionId>,
    /// The characters the running action may have changed, by uid, and whether
    /// place, HP and MP are reason enough to write them.
    touched: Vec<(u32, bool)>,
    /// The sessions whose account's storage it may have changed.
    storages: Vec<SessionId>,
    /// What it adds to the item log.
    passed: Vec<Passed>,
    /// The rows of what it changed otherwise, before and after it: of the
    /// modules' states, and of characters that come and go for good.
    rows: (Rows, Rows),
}

/// An account that is logged in.
struct Held {
    account: AccountId,
    /// The characters and the storage as the store has them, or will have them
    /// once the orders are done.
    characters: BTreeMap<u32, Character>,
    stored: Storage,
    /// The storage as it is now.
    storage: Storage,
}

impl Saving {
    pub fn new(store: Arc<dyn Store + Send + Sync>) -> Result<Saving, String> {
        let counters = Counters::read(&*store)?;
        let known = tables::read_known(&*store)?.into_iter();
        let names = known.map(|(id, known)| (known.name.to_ascii_lowercase(), id));
        Ok(Saving {
            counted: counters.clone(),
            counters,
            names: names.collect(),
            store: Some(store),
            orders: Vec::new(),
            held: BTreeMap::new(),
            holders: BTreeMap::new(),
            touched: Vec::new(),
            storages: Vec::new(),
            passed: Vec::new(),
            rows: Default::default(),
        })
    }

    /// The character `uid` may change in this action.
    pub fn touch(&mut self, uid: u32) {
        self.touched.push((uid, false));
    }

    /// The character `uid` is to be written as it is when this action ends.
    pub fn touch_whole(&mut self, uid: u32) {
        self.touched.push((uid, true));
    }

    /// Has the characters written whose turn it is in `step`. Every step has
    /// other ones, so that they do not all come at once.
    pub fn snapshot(&mut self, step: u64, players: &Players) {
        let due = |uid: &u32| fires(step + u64::from(*uid), SNAPSHOT_STEPS);
        let uids = players.iter().map(|(uid, _)| *uid);
        self.touched.extend(uids.filter(due).map(|uid| (uid, true)));
    }

    /// For the rows that the running action changed, as they were before it and
    /// as they are now.
    pub fn rows(&mut self) -> (&mut Rows, &mut Rows) {
        (&mut self.rows.0, &mut self.rows.1)
    }

    /// Gives the store the change set of the action that ends here, if it
    /// changed anything. The items the action made get their serial numbers.
    pub fn settle(&mut self, players: &mut Players) {
        let (mut before, mut after) = std::mem::take(&mut self.rows);
        self.touched.sort_unstable();
        self.touched.dedup_by(|later, first| {
            let same = later.0 == first.0;
            first.1 |= same && later.1;
            same
        });
        for (uid, whole) in self.touched.drain(..) {
            // A teleport may have given the character another uid.
            let Some(player) = players.get(&uid) else {
                continue;
            };
            if player.character.items().any(|item| item.serial == 0) {
                let player = players.get_mut(&uid).expect("just seen");
                self.counters.number(player.character.items_mut());
            }
            let player = players.get(&uid).expect("just seen");
            let held = self.held.get_mut(&player.session);
            let held = held.expect("the account of a character in the world is held");
            let now = &player.character;
            let was = held.characters.get_mut(&now.id);
            let was = was.expect("an account is held with all its characters");
            if was.lasting() == now.lasting() && !(whole && was != now) {
                continue;
            }
            tables::add_change((&mut before, &mut after), held.account, was, now);
            was.clone_from(now);
        }
        for session in self.storages.drain(..) {
            let held = self.held.get_mut(&session);
            let held = held.expect("a session ends after its last action");
            self.counters.number(&mut held.storage.items);
            if held.stored != held.storage {
                let (was, now) = (&held.stored, &held.storage);
                tables::add_storage_change((&mut before, &mut after), held.account, was, now);
                held.stored.clone_from(&held.storage);
            }
        }
        let changes = before.changes_to(after);
        if !changes.is_empty() || !self.passed.is_empty() {
            self.write(changes);
        }
    }

    fn write(&mut self, mut changes: Vec<Change>) {
        let number = self.counters.next(CHANGE_SET);
        let (mut before, mut after) = (Rows::default(), Rows::default());
        self.counted.add_rows(&mut before);
        self.counters.add_rows(&mut after);
        self.counted.clone_from(&self.counters);
        tables::add_passed(&mut after, number, &self.passed);
        self.passed.clear();
        changes.append(&mut before.changes_to(after));
        self.orders.push(Order::Write(number, changes));
    }

    /// Adds a line to the item log, in the change set of the running action.
    pub fn log(&mut self, passed: Passed) {
        self.passed.push(passed);
    }

    /// The next number of the kind `name`.
    pub fn next_number(&mut self, name: &str) -> u32 {
        self.counters.next_id(name)
    }

    /// Gives `item` its serial number now, if it is new.
    pub fn number(&mut self, item: &mut Item) {
        self.counters.number([item]);
    }

    pub fn ask(&mut self, question: Question) {
        self.orders.push(Order::Ask(question));
    }

    /// Does the orders, as long as the world has the store; the answers are to
    /// be applied in their order.
    pub fn work_off(&mut self) -> Vec<Answer> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        let run = |order: Order| match order.run(&**store) {
            Ok(answer) => answer,
            Err(why) => panic!("store: {why}"),
        };
        self.orders.drain(..).filter_map(run).collect()
    }

    pub fn take_store(&mut self) -> Arc<dyn Store + Send + Sync> {
        self.store.take().expect("the store is taken once")
    }

    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    /// `session` has logged in to `account`, which the store has like this.
    pub fn hold(
        &mut self,
        session: SessionId,
        account: AccountId,
        characters: Vec<Character>,
        storage: Storage,
    ) {
        let held = Held {
            account,
            characters: characters.into_iter().map(|c| (c.id, c)).collect(),
            stored: storage.clone(),
            storage,
        };
        self.held.insert(session, held);
        self.holders.insert(account, session);
    }

    /// `session` has ended, and its character is written.
    pub fn let_go(&mut self, session: SessionId) {
        if let Some(held) = self.held.remove(&session) {
            self.holders.remove(&held.account);
        }
    }

    /// The session that is logged in to `account`.
    pub fn holder(&self, account: AccountId) -> Option<SessionId> {
        self.holders.get(&account).copied()
    }

    /// Gives `session`'s account a new character, with its id and its items'
    /// serial numbers.
    pub fn add_character(&mut self, session: SessionId, mut character: Character) {
        let held = self.held.get_mut(&session);
        let held = held.expect("the account of a session in the lobby is held");
        character.id = self.counters.next_character();
        let name = character.name.to_ascii_lowercase();
        self.names.insert(name, character.id);
        self.counters.number(character.items_mut());
        tables::add_character(&mut self.rows.1, held.account, &character);
        held.characters.insert(character.id, character);
    }

    /// Takes `character` from `account`, which no session has, for good.
    pub fn erase_character(&mut self, account: AccountId, character: &Character) {
        assert!(self.holder(account).is_none(), "a session has {account:?}");
        self.names.remove(&character.name.to_ascii_lowercase());
        tables::add_character(&mut self.rows.0, account, character);
    }

    pub fn character_named(&self, name: &str) -> Option<u32> {
        self.names.get(&name.to_ascii_lowercase()).copied()
    }

    /// The characters of `session`'s account as the store has them, in the
    /// order they were made.
    pub fn characters(&self, session: SessionId) -> impl Iterator<Item = &Character> {
        let held = self.held.get(&session).into_iter();
        held.flat_map(|held| held.characters.values())
    }

    pub fn storage(&self, session: SessionId) -> Option<&Storage> {
        self.held.get(&session).map(|held| &held.storage)
    }

    /// The storage of `session`'s account, which may change in this action.
    pub fn storage_mut(&mut self, session: SessionId) -> Option<&mut Storage> {
        let held = self.held.get_mut(&session)?;
        self.storages.push(session);
        Some(&mut held.storage)
    }
}
