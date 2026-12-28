//! The table of the hints that the characters have seen.

use super::{Hints, Seen};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static SEEN_HINTS: Table = Table {
    name: "seen_hints",
    key: 1,
    columns: &["character_id", "hints"],
    unique: &[],
};

impl Record for Seen {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        rows.add(&SEEN_HINTS, vec![character.into(), self.0.into()]);
    }
}

impl Persist for Hints {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let seen = |row: &Row| -> Result<(u32, Seen), String> {
            let mut row = Reader::new(&SEEN_HINTS, row);
            Ok((row.take()?, Seen(row.take()?)))
        };
        let rows = store.read(&SEEN_HINTS, &[])?;
        let hints: Result<Kept<Seen>, String> = rows.iter().map(seen).collect();
        Ok(Self(hints?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
