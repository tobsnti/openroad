//! The tables of who holds the fortresses and of who applied for the next war, and how they are
//! read when the server starts.

use super::applications::{Application, Applications};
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

static APPLICATIONS: Table = Table {
    name: "siege_applications",
    key: 1,
    columns: &["guild_id", "fortress_id", "side"],
    unique: &[],
};

impl Record for Application {
    fn add_rows(&self, guild: u32, rows: &mut Rows) {
        let row = vec![guild.into(), self.fortress.into(), self.side.into()];
        rows.add(&APPLICATIONS, row);
    }
}

impl Persist for Applications {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let application = |row: &Row| -> Result<(u32, Application), String> {
            let mut row = Reader::new(&APPLICATIONS, row);
            let (guild, fortress, side) = (row.take()?, row.take()?, row.take()?);
            Ok((guild, Application { fortress, side }))
        };
        let rows = store.read(&APPLICATIONS, &[])?;
        let applications: Result<Kept<Application>, String> =
            rows.iter().map(application).collect();
        Ok(Self(applications?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
