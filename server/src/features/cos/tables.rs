//! The table of the pets, and how it is read when the server starts.

use super::pets::{Pet, Pets};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static PETS: Table = Table {
    name: "pets",
    key: 1,
    columns: &["serial", "ref_id", "name", "is_out", "ends"],
    unique: &[],
};

impl Record<u64> for Pet {
    fn add_rows(&self, serial: u64, rows: &mut Rows) {
        let row = vec![
            serial.into(),
            self.ref_id.into(),
            self.name.as_str().into(),
            self.is_out.into(),
            self.ends.unwrap_or(0).into(),
        ];
        rows.add(&PETS, row);
    }
}

impl Persist for Pets {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let rows = store.read(&PETS, &[])?;
        let pets = rows.iter().map(|row| {
            let mut row = Reader::new(&PETS, row);
            let serial: u64 = row.take()?;
            let pet = Pet {
                ref_id: row.take()?,
                name: row.take()?,
                is_out: row.take()?,
                ends: Some(row.take()?).filter(|ends| *ends > 0),
            };
            Ok((serial, pet))
        });
        pets.collect::<Result<_, String>>().map(Pets)
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
