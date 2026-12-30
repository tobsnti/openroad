//! The tables of what the traders have in stock and of the slots that were added to the
//! storages, and how they are read when the server starts.

use super::market::{Market, Stock};
use super::room::{Added, Room};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static STOCKS: Table = Table {
    name: "trade_stocks",
    key: 1,
    columns: &["quotation", "pieces"],
    unique: &[],
};

impl Record for Stock {
    fn add_rows(&self, quotation: u32, rows: &mut Rows) {
        rows.add(&STOCKS, vec![quotation.into(), self.0.into()]);
    }
}

impl Persist for Market {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let stock = |row: &Row| -> Result<(u32, Stock), String> {
            let mut row = Reader::new(&STOCKS, row);
            let quotation = row.take()?;
            Ok((quotation, Stock(row.take()?)))
        };
        let rows = store.read(&STOCKS, &[])?;
        let stocks: Result<Kept<Stock>, String> = rows.iter().map(stock).collect();
        Ok(Self(stocks?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static ROOM: Table = Table {
    name: "storage_room",
    key: 1,
    columns: &["account_id", "added"],
    unique: &[],
};

impl Record for Added {
    fn add_rows(&self, account: u32, rows: &mut Rows) {
        rows.add(&ROOM, vec![account.into(), self.0.into()]);
    }
}

impl Persist for Room {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let added = |row: &Row| -> Result<(u32, Added), String> {
            let mut row = Reader::new(&ROOM, row);
            let account = row.take()?;
            Ok((account, Added(row.take()?)))
        };
        let rows = store.read(&ROOM, &[])?;
        let room: Result<Kept<Added>, String> = rows.iter().map(added).collect();
        Ok(Self(room?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
