//! The table of the levels, and how it is read when the server starts.

use super::level::{Level, Levels};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static LEVELS: Table = Table {
    name: "gm_levels",
    key: 1,
    columns: &["account_id", "level"],
    unique: &[],
};

impl Record for Level {
    fn add_rows(&self, account: u32, rows: &mut Rows) {
        rows.add(&LEVELS, vec![account.into(), self.0.into()]);
    }
}

impl Persist for Levels {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let level = |row: &Row| -> Result<(u32, Level), String> {
            let mut row = Reader::new(&LEVELS, row);
            let account = row.take()?;
            Ok((account, Level(row.take()?)))
        };
        let rows = store.read(&LEVELS, &[])?;
        let levels: Result<Kept<Level>, String> = rows.iter().map(level).collect();
        Ok(Self(levels?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
