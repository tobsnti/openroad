//! Which client was shown which entity. It is asked from both sides: what a
//! client knows when its character moves on, and who knows an entity whenever
//! something happens to it. Both are kept, so that neither question looks
//! through every session.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::world::SessionId;

#[derive(Default)]
pub(crate) struct Shown {
    known: BTreeMap<SessionId, BTreeSet<u32>>,
    observers: HashMap<u32, BTreeSet<SessionId>>,
}

impl Shown {
    /// `session`'s client is shown `uid`; false if it knew it.
    pub fn show(&mut self, session: SessionId, uid: u32) -> bool {
        self.observers.entry(uid).or_default().insert(session);
        self.known.entry(session).or_default().insert(uid)
    }

    /// `uid` is taken back from `session`'s client; false if it did not know
    /// it.
    pub fn hide(&mut self, session: SessionId, uid: u32) -> bool {
        if let Some(observers) = self.observers.get_mut(&uid) {
            observers.remove(&session);
            if observers.is_empty() {
                self.observers.remove(&uid);
            }
        }
        let known = self.known.get_mut(&session);
        known.is_some_and(|known| known.remove(&uid))
    }

    /// `session` has ended.
    pub fn forget(&mut self, session: SessionId) {
        for uid in self.known(session).collect::<Vec<_>>() {
            self.hide(session, uid);
        }
        self.known.remove(&session);
    }

    pub fn knows(&self, session: SessionId, uid: u32) -> bool {
        let known = self.known.get(&session);
        known.is_some_and(|known| known.contains(&uid))
    }

    /// What `session`'s client was shown and still knows.
    pub fn known(&self, session: SessionId) -> impl Iterator<Item = u32> + '_ {
        self.known.get(&session).into_iter().flatten().copied()
    }

    /// The sessions whose clients know `uid`.
    pub fn observers(&self, uid: u32) -> impl Iterator<Item = SessionId> + '_ {
        self.observers.get(&uid).into_iter().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_say_the_same() {
        let (a, b) = (SessionId(1), SessionId(2));
        let mut shown = Shown::default();
        assert!(shown.show(a, 70) && shown.show(a, 71) && shown.show(b, 70));
        assert!(!shown.show(a, 70), "it knew it");
        assert!(shown.hide(a, 71) && !shown.hide(a, 71));
        assert_eq!(shown.known(a).collect::<Vec<_>>(), [70]);
        assert_eq!(shown.observers(70).collect::<Vec<_>>(), [a, b]);
        shown.forget(a);
        assert_eq!(shown.known(a).count(), 0);
        assert_eq!(shown.observers(70).collect::<Vec<_>>(), [b]);
        assert!(shown.observers(71).next().is_none());
    }
}
