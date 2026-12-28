//! The table of who holds the fortresses, and how it is read when the server starts.

use super::{Holder, Holders};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static HOLDERS: Table = Table {
    name: "siege_holders",
    key: 1,
    columns: &["fortress_id", "guild_id"],
    unique: &[],
};

impl Record for Holder {
    fn add_rows(&self, fortress: u32, rows: &mut Rows) {
        rows.add(&HOLDERS, vec![fortress.into(), self.0.into()]);
    }
}

impl Persist for Holders {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let holder = |row: &Row| -> Result<(u32, Holder), String> {
            let mut row = Reader::new(&HOLDERS, row);
            let fortress = row.take()?;
            Ok((fortress, Holder(row.take()?)))
        };
        let rows = store.read(&HOLDERS, &[])?;
        let holders: Result<Kept<Holder>, String> = rows.iter().map(holder).collect();
        Ok(Self(holders?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
