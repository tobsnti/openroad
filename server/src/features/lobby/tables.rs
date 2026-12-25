//! What the lobby keeps in the store: the deletions that can be taken back.

use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::{AccountId, Store};

pub(super) struct Lobby {
    /// By the characters' ids.
    pub deletions: Kept<Deletion>,
}

/// Of a character that can still be taken back.
#[derive(Clone)]
pub(super) struct Deletion {
    pub account: AccountId,
    /// In seconds since 1970.
    pub at: u64,
}

static DELETIONS: Table = Table {
    name: "deletions",
    key: 1,
    columns: &["character_id", "account_id", "deleted_at"],
    unique: &[],
};

impl Persist for Lobby {
    fn load(store: &dyn Store) -> Result<Lobby, String> {
        let rows = store.read(&DELETIONS, &[])?;
        let deletions = rows.iter().map(read_deletion).collect::<Result<_, _>>()?;
        Ok(Lobby { deletions })
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.deletions.changed(before, after);
    }
}

fn read_deletion(row: &Row) -> Result<(u32, Deletion), String> {
    let mut row = Reader::new(&DELETIONS, row);
    let (id, account, at) = (row.take()?, AccountId(row.take()?), row.take()?);
    Ok((id, Deletion { account, at }))
}

impl Record for Deletion {
    fn add_rows(&self, id: u32, rows: &mut Rows) {
        let row = vec![id.into(), self.account.0.into(), self.at.into()];
        rows.add(&DELETIONS, row);
    }
}
