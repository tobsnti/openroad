//! The tables of the academies and the penalties, the rows that stand for one, and how both
//! are read when the server starts.

use std::collections::BTreeMap;

use super::penalty::{Penalties, Penalty};
use super::roster::{Academies, Academy, Member};
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::tables::read_known;
use crate::persist::{Kept, Persist, Record};
use crate::store::Store;

static ACADEMIES: Table = Table {
    name: "academies",
    key: 1,
    columns: &["id", "founded", "title", "notice", "graduates", "rating"],
    unique: &[],
};

static MEMBERS: Table = Table {
    name: "academy_members",
    key: 1,
    columns: &[
        "character_id",
        "academy_id",
        "role",
        "joined_at_level",
        "joined",
        "honor_points",
    ],
    unique: &[],
};

static PENALTIES: Table = Table {
    name: "academy_penalties",
    key: 1,
    columns: &["character_id", "founds", "invites", "joins"],
    unique: &[],
};

impl Record for Academy {
    fn add_rows(&self, id: u32, rows: &mut Rows) {
        let academy = vec![
            id.into(),
            self.founded.into(),
            self.title.as_str().into(),
            self.notice.as_str().into(),
            self.graduates.into(),
            self.rating.into(),
        ];
        rows.add(&ACADEMIES, academy);
        for m in &self.members {
            let member = vec![
                m.character.into(),
                id.into(),
                m.role.into(),
                m.joined_at_level.into(),
                m.joined.into(),
                m.honor_points.into(),
            ];
            rows.add(&MEMBERS, member);
        }
    }
}

impl Persist for Academies {
    /// No member is in the game yet.
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut academies = BTreeMap::new();
        for row in store.read(&ACADEMIES, &[])? {
            let mut row = Reader::new(&ACADEMIES, &row);
            let number: u32 = row.take()?;
            let academy = Academy {
                founded: row.take()?,
                title: row.take()?,
                notice: row.take()?,
                graduates: row.take()?,
                rating: row.take()?,
                members: Vec::new(),
            };
            academies.insert(number, academy);
        }
        let mut of = BTreeMap::new();
        let mut known = read_known(store)?;
        for row in store.read(&MEMBERS, &[])? {
            let mut row = Reader::new(&MEMBERS, &row);
            let (character, number): (u32, u32) = (row.take()?, row.take()?);
            let member = Member {
                character,
                who: known.remove(&character).ok_or("a member is no character")?,
                role: row.take()?,
                joined_at_level: row.take()?,
                joined: row.take()?,
                honor_points: row.take()?,
                is_offline: true,
                position: None,
            };
            let academy = academies
                .get_mut(&number)
                .ok_or("a member has no academy")?;
            academy.members.push(member);
            of.insert(character, number);
        }
        Ok(Self {
            open: academies.into_iter().collect(),
            of,
            missed: BTreeMap::new(),
        })
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.open.changed(before, after);
    }
}

impl Record for Penalty {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        let [founds, invites, joins] = self.ends;
        let penalty = vec![
            character.into(),
            founds.into(),
            invites.into(),
            joins.into(),
        ];
        rows.add(&PENALTIES, penalty);
    }
}

impl Persist for Penalties {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let penalty = |row: &Row| -> Result<(u32, Penalty), String> {
            let mut row = Reader::new(&PENALTIES, row);
            let character = row.take()?;
            let ends = [row.take()?, row.take()?, row.take()?];
            Ok((character, Penalty { ends }))
        };
        let rows = store.read(&PENALTIES, &[])?;
        let penalties: Result<Kept<Penalty>, String> = rows.iter().map(penalty).collect();
        Ok(Self(penalties?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
