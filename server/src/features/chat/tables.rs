//! The table of the names whose whispers a character does not hear.

use std::collections::BTreeMap;

use super::blocked::{Blocked, Names};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static BLOCKED: Table = Table {
    name: "blocked_whispers",
    key: 2,
    columns: &["character_id", "name"],
    unique: &[],
};

impl Record for Names {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for name in &self.0 {
            rows.add(&BLOCKED, vec![character.into(), name.as_str().into()]);
        }
    }
}

impl Persist for Blocked {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut lists: BTreeMap<u32, Names> = BTreeMap::new();
        for row in store.read(&BLOCKED, &[])? {
            let mut row = Reader::new(&BLOCKED, &row);
            let (character, name): (u32, String) = (row.take()?, row.take()?);
            lists.entry(character).or_default().0.insert(name);
        }
        Ok(Self(lists.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
