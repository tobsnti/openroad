//! The table of the careers, and how it is read when the server starts.

use packets::agent::job::{Job, JobProgress};

use super::{Career, Careers};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static CAREERS: Table = Table {
    name: "careers",
    key: 1,
    columns: &[
        "character_id",
        "job",
        "alias",
        "barred_until",
        "trader_level",
        "trader_experience",
        "thief_level",
        "thief_experience",
        "hunter_level",
        "hunter_experience",
    ],
    unique: &[], // not the alias, for many have none
};

impl Record for Career {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        let mut row = vec![
            character.into(),
            self.job.map_or(0, |job| job as u8).into(),
            self.alias.as_str().into(),
            self.barred_until.into(),
        ];
        for JobProgress { level, experience } in self.progress {
            row.extend([level.into(), experience.into()]);
        }
        rows.add(&CAREERS, row);
    }
}

impl Persist for Careers {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let career = |row: &Row| -> Result<(u32, Career), String> {
            let mut row = Reader::new(&CAREERS, row);
            let character = row.take()?;
            let mut career = Career {
                job: Job::from_wire(row.take()?),
                alias: row.take()?,
                barred_until: row.take()?,
                ..Career::default()
            };
            for progress in &mut career.progress {
                (progress.level, progress.experience) = (row.take()?, row.take()?);
            }
            Ok((character, career))
        };
        let rows = store.read(&CAREERS, &[])?;
        let careers: Result<Kept<Career>, String> = rows.iter().map(career).collect();
        Ok(Self(careers?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
