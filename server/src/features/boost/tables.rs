//! The table of the effects that run, and how it is read when the server starts.

use std::collections::BTreeMap;

use super::running::{Ends, Running};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static EFFECTS: Table = Table {
    name: "boost_effects",
    key: 2,
    columns: &["character_id", "item_id", "ends_at"],
    unique: &[],
};

impl Record for Ends {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (item, end) in &self.0 {
            let row = vec![character.into(), (*item).into(), (*end).into()];
            rows.add(&EFFECTS, row);
        }
    }
}

impl Persist for Running {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut running: BTreeMap<u32, Ends> = BTreeMap::new();
        for row in store.read(&EFFECTS, &[])? {
            let mut row = Reader::new(&EFFECTS, &row);
            let ends = running.entry(row.take()?).or_default();
            ends.0.insert(row.take()?, row.take()?);
        }
        Ok(Self(running.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
