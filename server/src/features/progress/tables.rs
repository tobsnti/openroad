//! The table of the beginners' marks, and how it is read when the server starts.

use super::beginner::{Mark, Marks};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static MARKS: Table = Table {
    name: "beginner_marks",
    key: 1,
    columns: &["character_id"],
    unique: &[],
};

impl Record for Mark {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        rows.add(&MARKS, vec![character.into()]);
    }
}

impl Persist for Marks {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mark = |row: &Row| -> Result<(u32, Mark), String> {
            Ok((Reader::new(&MARKS, row).take()?, Mark))
        };
        let rows = store.read(&MARKS, &[])?;
        let marks: Result<Kept<Mark>, String> = rows.iter().map(mark).collect();
        Ok(Self(marks?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
