//! The table of the friends, and how it is read when the server starts.

use std::collections::BTreeMap;

use super::list::{Friend, Friends, List};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::tables::read_known;
use crate::persist::{Persist, Record};
use crate::store::Store;

static FRIENDS: Table = Table {
    name: "friends",
    key: 2,
    columns: &["character_id", "friend_id"],
    unique: &[],
};

impl Record for List {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for friend in self.0.keys() {
            rows.add(&FRIENDS, vec![character.into(), (*friend).into()]);
        }
    }
}

impl Persist for Friends {
    /// Nobody is in the game yet.
    fn load(store: &dyn Store) -> Result<Self, String> {
        let known = read_known(store)?;
        let mut lists: BTreeMap<u32, List> = BTreeMap::new();
        for row in store.read(&FRIENDS, &[])? {
            let mut row = Reader::new(&FRIENDS, &row);
            let (character, friend): (u32, u32) = (row.take()?, row.take()?);
            let who = known.get(&friend).ok_or("a friend is no character")?;
            let shown = Friend {
                name: who.name.clone(),
                ref_id: who.ref_id,
            };
            lists.entry(character).or_default().0.insert(friend, shown);
        }
        Ok(Self {
            lists: lists.into_iter().collect(),
            present: BTreeMap::new(),
        })
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.lists.changed(before, after);
    }
}
