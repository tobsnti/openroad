//! The table of what the traders have in stock, and how it is read when the
//! server starts.

use super::market::{Market, Stock};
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
