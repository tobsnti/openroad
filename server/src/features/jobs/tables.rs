//! The tables of the careers and of the pots, and how they are read when the server starts.

use packets::agent::job::{Job, JobProgress};

use super::earnings::Earnings;
use super::log::Log;
use super::reward::{Pot, Pots};
use super::safe_trade::SafeTrade;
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
        "safe_trade",
        "safe_trades_begun",
        "safe_trades_day",
        "earnings_week",
        "earned_this_week",
        "earned_last_week",
        "reward",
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
        let SafeTrade { on, begun, day } = self.safe_trade;
        row.extend([on.into(), begun.into(), day.into()]);
        let Earnings {
            week,
            this_week,
            last_week,
        } = self.earnings;
        row.extend([week.into(), this_week.into(), last_week.into()]);
        row.push(self.reward.into());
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
            career.safe_trade = SafeTrade {
                on: row.take()?,
                begun: row.take()?,
                day: row.take()?,
            };
            career.earnings = Earnings {
                week: row.take()?,
                this_week: row.take()?,
                last_week: row.take()?,
            };
            career.reward = row.take()?;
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

static POTS: Table = Table {
    name: "job_pots",
    key: 1,
    columns: &["job", "week", "gold"],
    unique: &[],
};

impl Record for Pot {
    fn add_rows(&self, job: u32, rows: &mut Rows) {
        let row = vec![job.into(), self.week.into(), self.gold.into()];
        rows.add(&POTS, row);
    }
}

impl Persist for Pots {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let pot = |row: &Row| -> Result<(u32, Pot), String> {
            let mut row = Reader::new(&POTS, row);
            let job = row.take()?;
            let (week, gold) = (row.take()?, row.take()?);
            Ok((job, Pot { week, gold }))
        };
        let rows = store.read(&POTS, &[])?;
        let pots: Result<Kept<Pot>, String> = rows.iter().map(pot).collect();
        Ok(Self(pots?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

pub(super) static LOG: Table = Table {
    name: "job_log",
    key: 1,
    columns: &[
        "line",
        "event",
        "more",
        "character_id",
        "job",
        "alias",
        "level",
        "experience",
        "earned",
    ],
    unique: &[],
};

impl Persist for Log {
    /// Nothing in the game goes by the lines that are written.
    fn load(_: &dyn Store) -> Result<Self, String> {
        Ok(Self::default())
    }

    fn changed(&mut self, _: &mut Rows, after: &mut Rows) {
        for line in self.0.drain(..) {
            after.add(&LOG, line);
        }
    }
}
