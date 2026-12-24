//! The table of the points, and how it is read when the server starts.

use super::points::{Gauge, Points};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static POINTS: Table = Table {
    name: "berserk_points",
    key: 1,
    columns: &["character_id", "points"],
    unique: &[],
};

impl Record for Gauge {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        rows.add(&POINTS, vec![character.into(), self.points.into()]);
    }
}

impl Persist for Points {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let gauge = |row: &Row| -> Result<(u32, Gauge), String> {
            let mut row = Reader::new(&POINTS, row);
            let character = row.take()?;
            let points = row.take()?;
            Ok((character, Gauge { points }))
        };
        let rows = store.read(&POINTS, &[])?;
        let gauges: Result<Kept<Gauge>, String> = rows.iter().map(gauge).collect();
        Ok(Self(gauges?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
