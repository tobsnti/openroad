//! The tables of what the clients left.

use std::collections::BTreeMap;

use super::{Left, Settings};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static SETTINGS: Table = Table {
    name: "client_settings",
    key: 1,
    columns: &[
        "character_id",
        "mark",
        "auto_hp",
        "auto_mp",
        "auto_universal",
        "auto_delay",
    ],
    unique: &[],
};

static QUICKSLOTS: Table = Table {
    name: "quickslots",
    key: 2,
    columns: &["character_id", "slot", "kind", "data"],
    unique: &[],
};

impl Record for Left {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        let (hp, mp, universal) = self.potions;
        let row = vec![
            character.into(),
            self.mark.into(),
            hp.into(),
            mp.into(),
            universal.into(),
            self.delay.into(),
        ];
        rows.add(&SETTINGS, row);
        for (slot, (kind, data)) in &self.slots {
            let row = vec![
                character.into(),
                (*slot).into(),
                (*kind).into(),
                (*data).into(),
            ];
            rows.add(&QUICKSLOTS, row);
        }
    }
}

impl Persist for Settings {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut settings: BTreeMap<u32, Left> = BTreeMap::new();
        for row in store.read(&SETTINGS, &[])? {
            let mut row = Reader::new(&SETTINGS, &row);
            let character = row.take()?;
            let left = Left {
                mark: row.take()?,
                potions: (row.take()?, row.take()?, row.take()?),
                delay: row.take()?,
                ..Left::default()
            };
            settings.insert(character, left);
        }
        for row in store.read(&QUICKSLOTS, &[])? {
            let mut row = Reader::new(&QUICKSLOTS, &row);
            let (character, slot): (u32, u8) = (row.take()?, row.take()?);
            let left = settings.get_mut(&character);
            let left = left.ok_or("quickslots of nobody's settings")?;
            left.slots.insert(slot, (row.take()?, row.take()?));
        }
        Ok(Self(settings.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
