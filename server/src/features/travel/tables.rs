//! The tables of who was in a copy of a world, and how they are read when the server starts.

use super::entry::{Visit, Visits};
use super::party_worlds::{Entered, Entries};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static VISITS: Table = Table {
    name: "world_visits",
    key: 2,
    columns: &["character_id", "world_group", "ends"],
    unique: &[],
};

static ENTRIES: Table = Table {
    name: "world_entries",
    key: 2,
    columns: &["character_id", "world", "day", "times"],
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

impl Record<(u32, u16)> for Entered {
    fn add_rows(&self, (character, world): (u32, u16), rows: &mut Rows) {
        let (day, times) = (self.day.into(), self.times.into());
        rows.add(&ENTRIES, vec![character.into(), world.into(), day, times]);
    }
}

impl Persist for Entries {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let entered = |row: &Row| -> Result<((u32, u16), Entered), String> {
            let mut row = Reader::new(&ENTRIES, row);
            let id = (row.take()?, row.take()?);
            let (day, times) = (row.take()?, row.take()?);
            Ok((id, Entered { day, times }))
        };
        let rows = store.read(&ENTRIES, &[])?;
        let entries: Result<Kept<Entered, (u32, u16)>, String> = rows.iter().map(entered).collect();
        Ok(Self(entries?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
