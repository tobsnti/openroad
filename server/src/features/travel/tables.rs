//! The table of who was in a copy of a world, and how it is read when the server starts.

use super::entry::{Visit, Visits};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static VISITS: Table = Table {
    name: "world_visits",
    key: 2,
    columns: &["character_id", "world_group", "ends"],
    unique: &[],
};

impl Record<(u32, u16)> for Visit {
    fn add_rows(&self, (character, group): (u32, u16), rows: &mut Rows) {
        let row = vec![character.into(), group.into(), self.ends.into()];
        rows.add(&VISITS, row);
    }
}

impl Persist for Visits {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let visit = |row: &Row| -> Result<((u32, u16), Visit), String> {
            let mut row = Reader::new(&VISITS, row);
            let id = (row.take()?, row.take()?);
            let ends = row.take()?;
            Ok((id, Visit { ends, copy: None }))
        };
        let rows = store.read(&VISITS, &[])?;
        let visits: Result<Kept<Visit, (u32, u16)>, String> = rows.iter().map(visit).collect();
        Ok(Self(visits?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
