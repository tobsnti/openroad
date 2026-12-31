//! The table of the long waits, and how it is read when the server starts ([`crate::waits`]).

use std::collections::BTreeMap;

use super::rows::{Reader, Rows, Table};
use super::{Kept, Persist, Record};
use crate::store::Store;

/// The long waits, by the characters' ids in the store.
pub(crate) struct Long(pub(crate) Kept<Ends>);

/// The second each of them ends at, in Unix time, by what began it.
#[derive(Clone, Default)]
pub(crate) struct Ends(pub(crate) BTreeMap<Used, u64>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Used {
    Item(u32),
    Skill(u32),
}

static WAITS: Table = Table {
    name: "waits",
    key: 3,
    columns: &["character_id", "is_skill", "used_id", "ends_at"],
    unique: &[],
};

impl Record for Ends {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (used, end) in &self.0 {
            let (is_skill, id) = match *used {
                Used::Item(id) => (false, id),
                Used::Skill(id) => (true, id),
            };
            let row = vec![character.into(), is_skill.into(), id.into(), (*end).into()];
            rows.add(&WAITS, row);
        }
    }
}

impl Persist for Long {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut waits: BTreeMap<u32, Ends> = BTreeMap::new();
        for row in store.read(&WAITS, &[])? {
            let mut row = Reader::new(&WAITS, &row);
            let ends = waits.entry(row.take()?).or_default();
            let used = match row.take()? {
                true => Used::Skill(row.take()?),
                false => Used::Item(row.take()?),
            };
            ends.0.insert(used, row.take()?);
        }
        Ok(Self(waits.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
