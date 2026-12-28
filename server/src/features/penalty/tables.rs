//! The table of the sentences, and how it is read when the server starts.

use super::{Penalty, Sentence, Sentences};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static SENTENCES: Table = Table {
    name: "sentences",
    key: 2,
    columns: &["account_id", "penalty", "ends", "reason"],
    unique: &[],
};

impl Penalty {
    /// Its number in the original's table [F OpenVSRO, e404152d5].
    fn number(self) -> u8 {
        match self {
            Penalty::Login => 1,
            Penalty::Trade => 3,
            Penalty::Speech => 4,
        }
    }
}

impl Record<(u32, Penalty)> for Sentence {
    fn add_rows(&self, (account, penalty): (u32, Penalty), rows: &mut Rows) {
        let row = vec![
            account.into(),
            penalty.number().into(),
            self.ends.into(),
            self.reason.as_str().into(),
        ];
        rows.add(&SENTENCES, row);
    }
}

impl Persist for Sentences {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let sentence = |row: &Row| -> Result<((u32, Penalty), Sentence), String> {
            let mut row = Reader::new(&SENTENCES, row);
            let (account, number): (u32, u8) = (row.take()?, row.take()?);
            let kinds = [Penalty::Login, Penalty::Trade, Penalty::Speech];
            let penalty = kinds.into_iter().find(|kind| kind.number() == number);
            let penalty = penalty.ok_or(format!("sentences has a penalty {number}"))?;
            let (ends, reason) = (row.take()?, row.take()?);
            Ok(((account, penalty), Sentence { ends, reason }))
        };
        let rows = store.read(&SENTENCES, &[])?;
        let sentences: Result<Kept<Sentence, (u32, Penalty)>, String> =
            rows.iter().map(sentence).collect();
        Ok(Self(sentences?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
