//! The tables of the goods and of the tickets, and how they are read when the server
//! starts. The items of the goods lie in the table that all items lie in.

use packets::agent::consignment::consignment_state;

use super::goods::{Good, Goods};
use super::ticket::{Ticket, Tickets};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::tables::{add_items, read_items, CONSIGNMENT};
use crate::persist::{Persist, Record};
use crate::store::Store;

static GOODS: Table = Table {
    name: "consignment_goods",
    key: 1,
    columns: &[
        "number",
        "account_id",
        "seller",
        "ref_id",
        "pieces",
        "price",
        "deposit",
        "selling_fee",
        "state",
        "ends",
    ],
    unique: &[],
};

static TICKETS: Table = Table {
    name: "consignment_tickets",
    key: 1,
    columns: &["character_id", "ref_id", "ends"],
    unique: &[],
};

impl Record for Good {
    fn add_rows(&self, number: u32, rows: &mut Rows) {
        let row = vec![
            number.into(),
            self.account.into(),
            self.seller.as_str().into(),
            self.ref_id.into(),
            self.pieces.into(),
            self.price.into(),
            self.deposit.into(),
            self.selling_fee.into(),
            self.state.into(),
            self.ends.into(),
        ];
        rows.add(&GOODS, row);
        add_items(rows, (CONSIGNMENT, number), self.item.as_slice());
    }
}

impl Persist for Goods {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut goods = Vec::new();
        for row in store.read(&GOODS, &[])? {
            let mut row = Reader::new(&GOODS, &row);
            let number = row.take()?;
            let good = Good {
                account: row.take()?,
                seller: row.take()?,
                ref_id: row.take()?,
                pieces: row.take()?,
                price: row.take()?,
                deposit: row.take()?,
                selling_fee: row.take()?,
                state: row.take()?,
                ends: row.take()?,
                item: read_items(store, (CONSIGNMENT, number))?.pop(),
            };
            if good.item.is_none() && good.state != consignment_state::SOLD {
                return Err(format!("good {number} of the consignment has no item"));
            }
            goods.push((number, good));
        }
        Ok(Self(goods.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

impl Record for Ticket {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        let row = vec![character.into(), self.ref_id.into(), self.ends.into()];
        rows.add(&TICKETS, row);
    }
}

impl Persist for Tickets {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut tickets = Vec::new();
        for row in store.read(&TICKETS, &[])? {
            let mut row = Reader::new(&TICKETS, &row);
            let character = row.take()?;
            let (ref_id, ends) = (row.take()?, row.take()?);
            tickets.push((character, Ticket { ref_id, ends }));
        }
        Ok(Self(tickets.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
