//! The table of what the characters have done, and how it is read when the server starts.

use super::crimes::{Crimes, Records};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static CRIMES: Table = Table {
    name: "crimes",
    key: 1,
    columns: &[
        "character_id",
        "points",
        "murders",
        "forgiven_at",
        "today",
        "day",
    ],
    unique: &[],
};

impl Record for Crimes {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        let row = vec![
            character.into(),
            self.points.into(),
            self.murders.into(),
            self.forgiven_at.into(),
            self.today.into(),
            self.day.into(),
        ];
        rows.add(&CRIMES, row);
    }
}

impl Persist for Records {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let crimes = |row: &Row| -> Result<(u32, Crimes), String> {
            let mut row = Reader::new(&CRIMES, row);
            let character = row.take()?;
            let crimes = Crimes {
                points: row.take()?,
                murders: row.take()?,
                forgiven_at: row.take()?,
                today: row.take()?,
                day: row.take()?,
            };
            Ok((character, crimes))
        };
        let rows = store.read(&CRIMES, &[])?;
        let records: Result<Kept<Crimes>, String> = rows.iter().map(crimes).collect();
        Ok(Self(records?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
