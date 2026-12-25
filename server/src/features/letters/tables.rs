//! The table of the letters, and how it is read when the server starts.

use std::collections::BTreeMap;

use super::mailbox::{Letter, Letters, Mailbox};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static LETTERS: Table = Table {
    name: "letters",
    key: 2,
    columns: &[
        "character_id",
        "number",
        "sender",
        "ref_id",
        "sent_at",
        "body",
        "is_read",
    ],
    unique: &[],
};

impl Record for Mailbox {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (number, letter) in &self.0 {
            let row = vec![
                character.into(),
                (*number).into(),
                letter.sender.as_str().into(),
                letter.ref_id.into(),
                letter.sent.into(),
                letter.text.as_str().into(),
                letter.is_read.into(),
            ];
            rows.add(&LETTERS, row);
        }
    }
}

impl Persist for Letters {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut mailboxes: BTreeMap<u32, Mailbox> = BTreeMap::new();
        for row in store.read(&LETTERS, &[])? {
            let mut row = Reader::new(&LETTERS, &row);
            let (character, number) = (row.take()?, row.take()?);
            let letter = Letter {
                sender: row.take()?,
                ref_id: row.take()?,
                sent: row.take()?,
                text: row.take()?,
                is_read: row.take()?,
            };
            let mailbox = mailboxes.entry(character).or_default();
            mailbox.0.insert(number, letter);
        }
        Ok(Self {
            mailboxes: mailboxes.into_iter().collect(),
            away: BTreeMap::new(),
        })
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.mailboxes.changed(before, after);
    }
}
