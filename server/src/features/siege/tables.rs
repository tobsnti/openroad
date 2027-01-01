//! The tables of who holds the fortresses, of who applied for the next war, of the taxes, of what
//! stands in the fortresses and is written on them, of who works there and what is made, and how
//! they are read when the server starts.

use super::applications::{Application, Applications};
use super::cave::{Cave, Caves};
use super::forge::{Maker, Order, Orders};
use super::greeting::{Greeting, Greetings};
use super::guards::{Guards, Posted};
use super::helpers::{Helpers, Hired};
use super::structures::{Built, Works};
use super::taxes::{Tax, Taxes};
use super::{Holder, Holders};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::{Position, Store};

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

static TAXES: Table = Table {
    name: "siege_taxes",
    key: 1,
    columns: &["fortress_id", "percent", "chest"],
    unique: &[],
};

impl Record for Tax {
    fn add_rows(&self, fortress: u32, rows: &mut Rows) {
        let percent = i32::from(self.percent);
        let row = vec![fortress.into(), percent.into(), self.chest.into()];
        rows.add(&TAXES, row);
    }
}

impl Persist for Taxes {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let tax = |row: &Row| -> Result<(u32, Tax), String> {
            let mut row = Reader::new(&TAXES, row);
            let (fortress, percent, chest): (u32, i32, u64) =
                (row.take()?, row.take()?, row.take()?);
            // The column is a SMALLINT.
            let percent = percent as i16;
            Ok((fortress, Tax { percent, chest }))
        };
        let rows = store.read(&TAXES, &[])?;
        let taxes: Result<Kept<Tax>, String> = rows.iter().map(tax).collect();
        Ok(Self(taxes?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static STRUCTURES: Table = Table {
    name: "siege_structures",
    key: 1,
    columns: &["place_id", "ref_id", "guild_id", "hp", "state", "built_at"],
    unique: &[],
};

impl Record for Built {
    fn add_rows(&self, place: u32, rows: &mut Rows) {
        let row = vec![
            place.into(),
            self.model.into(),
            self.guild.into(),
            self.hp.into(),
            self.state.into(),
            self.since.into(),
        ];
        rows.add(&STRUCTURES, row);
    }
}

impl Persist for Works {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let built = |row: &Row| -> Result<(u32, Built), String> {
            let mut row = Reader::new(&STRUCTURES, row);
            let place = row.take()?;
            let built = Built {
                model: row.take()?,
                guild: row.take()?,
                hp: row.take()?,
                state: row.take()?,
                since: row.take()?,
            };
            Ok((place, built))
        };
        let rows = store.read(&STRUCTURES, &[])?;
        let built: Result<Kept<Built>, String> = rows.iter().map(built).collect();
        Ok(Self(built?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static ORDERS: Table = Table {
    name: "siege_orders",
    key: 2,
    columns: &["fortress_id", "training", "ref_id", "count", "done_at"],
    unique: &[],
};

impl Record<(u32, Maker)> for Order {
    fn add_rows(&self, (fortress, maker): (u32, Maker), rows: &mut Rows) {
        let row = vec![
            fortress.into(),
            (maker == Maker::Trainer).into(),
            self.item.into(),
            self.count.into(),
            self.done_at.into(),
        ];
        rows.add(&ORDERS, row);
    }
}

impl Persist for Orders {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let order = |row: &Row| -> Result<((u32, Maker), Order), String> {
            let mut row = Reader::new(&ORDERS, row);
            let fortress = row.take()?;
            let maker = match row.take()? {
                true => Maker::Trainer,
                false => Maker::Smith,
            };
            let order = Order {
                item: row.take()?,
                count: row.take()?,
                done_at: row.take()?,
            };
            Ok(((fortress, maker), order))
        };
        let rows = store.read(&ORDERS, &[])?;
        let orders: Result<Kept<Order, (u32, Maker)>, String> = rows.iter().map(order).collect();
        Ok(Self(orders?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static HELPERS: Table = Table {
    name: "siege_helpers",
    key: 1,
    columns: &["fortress_id", "hired"],
    unique: &[],
};

impl Record for Hired {
    fn add_rows(&self, fortress: u32, rows: &mut Rows) {
        rows.add(&HELPERS, vec![fortress.into(), self.0.into()]);
    }
}

impl Persist for Helpers {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let hired = |row: &Row| -> Result<(u32, Hired), String> {
            let mut row = Reader::new(&HELPERS, row);
            Ok((row.take()?, Hired(row.take()?)))
        };
        let rows = store.read(&HELPERS, &[])?;
        let helpers: Result<Kept<Hired>, String> = rows.iter().map(hired).collect();
        Ok(Self(helpers?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static GREETINGS: Table = Table {
    name: "siege_greetings",
    key: 1,
    columns: &["fortress_id", "text", "is_forbidden"],
    unique: &[],
};

impl Record for Greeting {
    fn add_rows(&self, fortress: u32, rows: &mut Rows) {
        let text = self.text.as_str().into();
        rows.add(
            &GREETINGS,
            vec![fortress.into(), text, self.is_forbidden.into()],
        );
    }
}

impl Persist for Greetings {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let greeting = |row: &Row| -> Result<(u32, Greeting), String> {
            let mut row = Reader::new(&GREETINGS, row);
            let (fortress, text, is_forbidden) = (row.take()?, row.take()?, row.take()?);
            Ok((fortress, Greeting { text, is_forbidden }))
        };
        let rows = store.read(&GREETINGS, &[])?;
        let greetings: Result<Kept<Greeting>, String> = rows.iter().map(greeting).collect();
        Ok(Self(greetings?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static CAVES: Table = Table {
    name: "siege_caves",
    key: 1,
    columns: &["fortress_id", "day", "openings"],
    unique: &[],
};

impl Record for Cave {
    fn add_rows(&self, fortress: u32, rows: &mut Rows) {
        let row = vec![fortress.into(), self.day.into(), self.openings.into()];
        rows.add(&CAVES, row);
    }
}

impl Persist for Caves {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let cave = |row: &Row| -> Result<(u32, Cave), String> {
            let mut row = Reader::new(&CAVES, row);
            let fortress = row.take()?;
            let (day, openings) = (row.take()?, row.take()?);
            let open = None;
            Ok((
                fortress,
                Cave {
                    day,
                    openings,
                    open,
                },
            ))
        };
        let rows = store.read(&CAVES, &[])?;
        let caves: Result<Kept<Cave>, String> = rows.iter().map(cave).collect();
        Ok(Self(caves?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static GUARDS: Table = Table {
    name: "siege_guards",
    key: 1,
    columns: &[
        "guard_id",
        "fortress_id",
        "guild_id",
        "ref_id",
        "hp",
        "region",
        "x",
        "y",
        "z",
        "heading",
    ],
    unique: &[],
};

impl Record for Posted {
    fn add_rows(&self, number: u32, rows: &mut Rows) {
        let at = self.position;
        let row = vec![
            number.into(),
            self.fortress.into(),
            self.guild.into(),
            self.model.into(),
            self.hp.into(),
            at.region.into(),
            at.x.into(),
            at.y.into(),
            at.z.into(),
            at.heading.into(),
        ];
        rows.add(&GUARDS, row);
    }
}

impl Persist for Guards {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let posted = |row: &Row| -> Result<(u32, Posted), String> {
            let mut row = Reader::new(&GUARDS, row);
            let number = row.take()?;
            let [fortress, guild, model, hp] = [row.take()?, row.take()?, row.take()?, row.take()?];
            let at = Position::at(row.take()?, row.take()?, row.take()?, row.take()?);
            let position = at.facing(row.take()?);
            let posted = Posted {
                fortress,
                guild,
                model,
                hp,
                position,
            };
            Ok((number, posted))
        };
        let rows = store.read(&GUARDS, &[])?;
        let guards: Result<Kept<Posted>, String> = rows.iter().map(posted).collect();
        Ok(Self(guards?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
