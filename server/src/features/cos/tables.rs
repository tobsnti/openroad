//! The table of the pets, and how it is read when the server starts. What they carry is
//! in the table of all items.

use super::pets::{Pet, Pets};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::tables::{add_items, read_items, PET_BAG};
use crate::persist::{Persist, Record};
use crate::store::Store;

static PETS: Table = Table {
    name: "pets",
    key: 1,
    columns: &[
        "serial", "number", "ref_id", "name", "is_out", "ends", "settings", "hp", "exp", "hgp",
    ],
    unique: &["number"],
};

impl Record<u64> for Pet {
    fn add_rows(&self, serial: u64, rows: &mut Rows) {
        let row = vec![
            serial.into(),
            self.number.into(),
            self.ref_id.into(),
            self.name.as_str().into(),
            self.is_out.into(),
            self.ends.unwrap_or(0).into(),
            self.settings.into(),
            self.hp.into(),
            self.exp.into(),
            self.hgp.into(),
        ];
        rows.add(&PETS, row);
        add_items(rows, (PET_BAG, self.number), &self.bag);
    }
}

impl Persist for Pets {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let rows = store.read(&PETS, &[])?;
        let pets = rows.iter().map(|row| {
            let mut row = Reader::new(&PETS, row);
            let serial: u64 = row.take()?;
            let number = row.take()?;
            let pet = Pet {
                number,
                ref_id: row.take()?,
                name: row.take()?,
                is_out: row.take()?,
                ends: Some(row.take()?).filter(|ends| *ends > 0),
                settings: row.take()?,
                hp: row.take()?,
                exp: row.take()?,
                hgp: row.take()?,
                bag: read_items(store, (PET_BAG, number))?,
            };
            Ok((serial, pet))
        });
        pets.collect::<Result<_, String>>().map(Pets)
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
