//! The table of the scrolls' buffs, and how it is read when the server starts.

use std::collections::BTreeMap;

use super::scroll::{Lasting, Times};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static BUFFS: Table = Table {
    name: "lasting_buffs",
    key: 2,
    columns: &["character_id", "skill_id", "left_ms"],
    unique: &[],
};

impl Record for Times {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (skill, left_ms) in &self.0 {
            let row = vec![character.into(), (*skill).into(), (*left_ms).into()];
            rows.add(&BUFFS, row);
        }
    }
}

impl Persist for Lasting {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut lasting: BTreeMap<u32, Times> = BTreeMap::new();
        for row in store.read(&BUFFS, &[])? {
            let mut row = Reader::new(&BUFFS, &row);
            let times = lasting.entry(row.take()?).or_default();
            times.0.insert(row.take()?, row.take()?);
        }
        Ok(Self(lasting.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
