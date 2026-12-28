//! The table of the talismans in the collection books.

use std::collections::BTreeMap;

use super::{Book, Books};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static TALISMANS: Table = Table {
    name: "collected_talismans",
    key: 3,
    columns: &["character_id", "theme", "slot"],
    unique: &[],
};

impl Record for Book {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (theme, slot) in &self.0 {
            let row = vec![character.into(), (*theme).into(), (*slot).into()];
            rows.add(&TALISMANS, row);
        }
    }
}

impl Persist for Books {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut books: BTreeMap<u32, Book> = BTreeMap::new();
        for row in store.read(&TALISMANS, &[])? {
            let mut row = Reader::new(&TALISMANS, &row);
            let book = books.entry(row.take()?).or_default();
            book.0.insert((row.take()?, row.take()?));
        }
        Ok(Self(books.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
