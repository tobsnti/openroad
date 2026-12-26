use std::collections::btree_map::{BTreeMap, Entry};

use super::rows::Rows;

/// A record of a module, with the rows that stand for it.
pub trait Record<K = u32>: Clone {
    fn add_rows(&self, id: K, rows: &mut Rows);
}

/// Records by their numbers, for a state that outlives the process
/// ([`super::Persist`]). It notes what the running action touches, as it was
/// before. A record of an item has its serial number, a [`u64`].
pub struct Kept<T, K = u32> {
    records: BTreeMap<K, T>,
    /// `None` for one that was not there.
    before: BTreeMap<K, Option<T>>,
}

impl<K: Ord + Copy, T: Record<K>> Kept<T, K> {
    pub fn get(&self, id: K) -> Option<&T> {
        self.records.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (K, &T)> {
        self.records.iter().map(|(id, record)| (*id, record))
    }

    pub fn get_mut(&mut self, id: K) -> Option<&mut T> {
        let record = self.records.get_mut(&id)?;
        if let Entry::Vacant(first) = self.before.entry(id) {
            first.insert(Some(record.clone()));
        }
        Some(record)
    }

    pub fn insert(&mut self, id: K, record: T) {
        let was = self.records.insert(id, record);
        self.before.entry(id).or_insert(was);
    }

    pub fn remove(&mut self, id: K) -> Option<T> {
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
impl<K: Ord, T> FromIterator<(K, T)> for Kept<T, K> {
    fn from_iter<I: IntoIterator<Item = (K, T)>>(records: I) -> Kept<T, K> {
        Kept {
            records: records.into_iter().collect(),
            before: BTreeMap::new(),
        }
    }
}
