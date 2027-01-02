//! The tables of the journals, and how they are read when the server starts.

use std::collections::BTreeMap;

use super::journal::{Finished, Journal, Journals};
use crate::persist::rows::{Reader, Rows, Table};
use crate::persist::{Persist, Record};
use crate::store::Store;

static GOALS: Table = Table {
    name: "quest_goals",
    key: 3,
    columns: &["character_id", "quest_id", "goal", "kills"],
    unique: &[],
};

static FINISHED: Table = Table {
    name: "finished_quests",
    key: 2,
    columns: &["character_id", "quest_id", "times", "day"],
    unique: &[],
};

static LOST: Table = Table {
    name: "lost_quests",
    key: 2,
    columns: &["character_id", "quest_id"],
    unique: &[],
};

static LEFT: Table = Table {
    name: "quest_minutes",
    key: 2,
    columns: &["character_id", "quest_id", "minutes"],
    unique: &[],
};

static REFILLED: Table = Table {
    name: "quest_refills",
    key: 2,
    columns: &["character_id", "quest_id", "day"],
    unique: &[],
};

impl Record for Journal {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        for (quest, goals) in &self.taken {
            for (goal, kills) in goals {
                let row = vec![
                    character.into(),
                    (*quest).into(),
                    (*goal).into(),
                    (*kills).into(),
                ];
                rows.add(&GOALS, row);
            }
        }
        for (quest, Finished { times, day }) in &self.finished {
            let row = vec![
                character.into(),
                (*quest).into(),
                (*times).into(),
                (*day).into(),
            ];
            rows.add(&FINISHED, row);
        }
        for quest in &self.lost {
            rows.add(&LOST, vec![character.into(), (*quest).into()]);
        }
        for (quest, minutes) in &self.left {
            let row = vec![character.into(), (*quest).into(), (*minutes).into()];
            rows.add(&LEFT, row);
        }
        for (quest, day) in &self.refilled {
            let row = vec![character.into(), (*quest).into(), (*day).into()];
            rows.add(&REFILLED, row);
        }
    }
}

impl Persist for Journals {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut journals: BTreeMap<u32, Journal> = BTreeMap::new();
        for row in store.read(&GOALS, &[])? {
            let mut row = Reader::new(&GOALS, &row);
            let (character, quest, goal) = (row.take()?, row.take()?, row.take()?);
            let journal = journals.entry(character).or_default();
            let goals = journal.taken.entry(quest).or_default();
            goals.insert(goal, row.take()?);
        }
        for row in store.read(&FINISHED, &[])? {
            let mut row = Reader::new(&FINISHED, &row);
            let journal = journals.entry(row.take()?).or_default();
            let quest = row.take()?;
            let (times, day) = (row.take()?, row.take()?);
            journal.finished.insert(quest, Finished { times, day });
        }
        for row in store.read(&LOST, &[])? {
            let mut row = Reader::new(&LOST, &row);
            let journal = journals.entry(row.take()?).or_default();
            journal.lost.insert(row.take()?);
        }
        for row in store.read(&LEFT, &[])? {
            let mut row = Reader::new(&LEFT, &row);
            let journal = journals.entry(row.take()?).or_default();
            journal.left.insert(row.take()?, row.take()?);
        }
        for row in store.read(&REFILLED, &[])? {
            let mut row = Reader::new(&REFILLED, &row);
            let journal = journals.entry(row.take()?).or_default();
            journal.refilled.insert(row.take()?, row.take()?);
        }
        Ok(Self(journals.into_iter().collect()))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
