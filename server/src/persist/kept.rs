use std::collections::btree_map::{BTreeMap, Entry};

use super::rows::Rows;

/// A record of a module, with the rows that stand for it.
pub trait Record: Clone {
    fn add_rows(&self, id: u32, rows: &mut Rows);
}

/// Records by their numbers, for a state that outlives the process
/// ([`super::Persist`]). It notes what the running action touches, as it was
/// before.
pub struct Kept<T> {
    records: BTreeMap<u32, T>,
    /// `None` for one that was not there.
    before: BTreeMap<u32, Option<T>>,
}

impl<T: Record> Kept<T> {
    pub fn get(&self, id: u32) -> Option<&T> {
        self.records.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        self.records.iter().map(|(id, record)| (*id, record))
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut T> {
        let record = self.records.get_mut(&id)?;
        if let Entry::Vacant(first) = self.before.entry(id) {
            first.insert(Some(record.clone()));
        }
        Some(record)
    }

    pub fn insert(&mut self, id: u32, record: T) {
        let was = self.records.insert(id, record);
        self.before.entry(id).or_insert(was);
    }

    pub fn remove(&mut self, id: u32) -> Option<T> {
        let was = self.records.remove(&id)?;
        self.before.entry(id).or_insert_with(|| Some(was.clone()));
        Some(was)
    }

    /// The rows of the records the action touched, for
    /// [`super::Persist::changed`].
    pub fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        for (id, was) in std::mem::take(&mut self.before) {
            if let Some(was) = was {
                was.add_rows(id, before);
            }
            if let Some(now) = self.records.get(&id) {
                now.add_rows(id, after);
            }
        }
    }
}

/// The records as the store has them.
impl<T> FromIterator<(u32, T)> for Kept<T> {
    fn from_iter<I: IntoIterator<Item = (u32, T)>>(records: I) -> Kept<T> {
        Kept {
            records: records.into_iter().collect(),
            before: BTreeMap::new(),
        }
    }
}
