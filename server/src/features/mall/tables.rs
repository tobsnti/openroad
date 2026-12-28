//! The tables of the silk, and how they are read when the server starts.

use super::silk::{Grant, Purse, Silk};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static PURSES: Table = Table {
    name: "mall_silk",
    key: 1,
    columns: &["account_id", "own", "gift", "points"],
    unique: &[],
};

static GRANTS: Table = Table {
    name: "mall_silk_grants",
    key: 1,
    columns: &["id", "account_id", "kind", "amount", "granted_at"],
    unique: &[],
};

impl Record for Purse {
    fn add_rows(&self, account: u32, rows: &mut Rows) {
        let Purse([own, gift, points]) = *self;
        let row = vec![account.into(), own.into(), gift.into(), points.into()];
        rows.add(&PURSES, row);
    }
}

impl Record for Grant {
    fn add_rows(&self, number: u32, rows: &mut Rows) {
        let row = vec![
            number.into(),
            self.account.into(),
            self.kind.into(),
            self.amount.into(),
            self.at.into(),
        ];
        rows.add(&GRANTS, row);
    }
}

impl Persist for Silk {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let purse = |row: &Row| -> Result<(u32, Purse), String> {
            let mut row = Reader::new(&PURSES, row);
            let account = row.take()?;
            Ok((account, Purse([row.take()?, row.take()?, row.take()?])))
        };
        let grant = |row: &Row| -> Result<(u32, Grant), String> {
            let mut row = Reader::new(&GRANTS, row);
            let number = row.take()?;
            let grant = Grant {
                account: row.take()?,
                kind: row.take()?,
                amount: row.take()?,
                at: row.take()?,
            };
            Ok((number, grant))
        };
        let (purses, grants) = (store.read(&PURSES, &[])?, store.read(&GRANTS, &[])?);
        let purses: Result<Kept<Purse>, String> = purses.iter().map(purse).collect();
        let grants: Result<Kept<Grant>, String> = grants.iter().map(grant).collect();
        Ok(Self {
            purses: purses?,
            grants: grants?,
        })
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.purses.changed(before, after);
        self.grants.changed(before, after);
    }
}
