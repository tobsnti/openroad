//! The table of the shrines, and how it is read when the server starts.

use packets::agent::shrine::ShrinePoints;

use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static SHRINES: Table = Table {
    name: "shrines",
    key: 1,
    columns: &["shrine", "opened", "side", "traders_and_hunters", "thieves"],
    unique: &[],
};

/// By the numbers of the shrines ([`super::Shrine`]).
pub(super) struct Standings(pub(super) Kept<Standing>);

/// How both sides stand for a shrine.
#[derive(Clone, Default)]
pub(super) struct Standing {
    /// The start of its last opening that was decided, in seconds since 1970.
    pub(super) opened: u64,
    /// Whom it is open for: 0 nobody, 1 the traders and the hunters, 2 the thieves, 3 all.
    pub(super) side: u8,
    /// Since that opening.
    pub(super) points: ShrinePoints,
}

impl Record for Standing {
    fn add_rows(&self, shrine: u32, rows: &mut Rows) {
        let ShrinePoints {
            traders_and_hunters,
            thieves,
        } = self.points;
        let row = vec![
            shrine.into(),
            self.opened.into(),
            self.side.into(),
            traders_and_hunters.into(),
            thieves.into(),
        ];
        rows.add(&SHRINES, row);
    }
}

impl Persist for Standings {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let standing = |row: &Row| -> Result<(u32, Standing), String> {
            let mut row = Reader::new(&SHRINES, row);
            let shrine = row.take()?;
            let standing = Standing {
                opened: row.take()?,
                side: row.take()?,
                points: ShrinePoints {
                    traders_and_hunters: row.take()?,
                    thieves: row.take()?,
                },
            };
            Ok((shrine, standing))
        };
        let rows = store.read(&SHRINES, &[])?;
        let standings: Result<Kept<Standing>, String> = rows.iter().map(standing).collect();
        Ok(Self(standings?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
