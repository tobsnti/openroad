//! The table of the decorations, and how it is read when the server starts.

use super::decoration::{Decoration, Decorations};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static DECORATIONS: Table = Table {
    name: "stall_decorations",
    key: 1,
    columns: &["character_id", "ref_id"],
    unique: &[],
};

impl Record for Decoration {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        rows.add(&DECORATIONS, vec![character.into(), self.0.into()]);
    }
}

impl Persist for Decorations {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut decorations = Vec::new();
        for row in store.read(&DECORATIONS, &[])? {
            let mut row = Reader::new(&DECORATIONS, &row);
            let character = row.take()?;
            decorations.push((character, Decoration(row.take()?)));
        }
        Ok(Self(decorations.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
