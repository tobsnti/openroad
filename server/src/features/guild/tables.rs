//! The tables of the guilds, their wars, the penalties and the recalls, the rows that
//! stand for one, and how all are read when the server starts. The items of a guild lie in the
//! table that all items lie in.

use std::collections::BTreeMap;

use super::history::Spending;
use super::penalty::{Penalties, Penalty};
use super::recall::{Recall, Recalls};
use super::roster::{member, Guild, Guilds};
use super::war::War;
use crate::persist::rows::{Reader, Row, Rows, Table};
use crate::persist::tables::{add_items, read_items, read_known, GUILD_STORAGE};
use crate::persist::{Kept, Persist, Record};
use crate::store::{Storage, Store};

static GUILDS: Table = Table {
    name: "guilds",
    key: 1,
    columns: &[
        "id", "name", "level", "points", "notice", "message", "gold", "union_id", "prize",
    ],
    unique: &["name"],
};

static MEMBERS: Table = Table {
    name: "guild_members",
    key: 1,
    columns: &[
        "character_id",
        "guild_id",
        "class",
        "permissions",
        "points",
        "nickname",
        "contribution",
        "war_kills",
        "war_deaths",
        "last_seen",
        "siege_post",
    ],
    unique: &[],
};

static SPENDINGS: Table = Table {
    name: "guild_spendings",
    key: 1,
    columns: &["id", "guild_id", "spent_at", "name", "points", "reason"],
    unique: &[],
};

static WARS: Table = Table {
    name: "guild_wars",
    key: 1,
    columns: &[
        "id",
        "declarer",
        "defender",
        "declarer_points",
        "defender_points",
        "goal",
        "prize",
        "ends",
    ],
    unique: &[],
};

static PENALTIES: Table = Table {
    name: "guild_penalties",
    key: 1,
    columns: &["character_id", "ends"],
    unique: &[],
};

static RECALLS: Table = Table {
    name: "guild_recalls",
    key: 1,
    columns: &["character_id", "again"],
    unique: &[],
};

impl Record for Guild {
    fn add_rows(&self, id: u32, rows: &mut Rows) {
        let guild = vec![
            id.into(),
            self.name.as_str().into(),
            self.level.into(),
            self.points.into(),
            self.notice.as_str().into(),
            self.message.as_str().into(),
            self.storage.gold.into(),
            self.union.unwrap_or(0).into(),
            self.prize.into(),
        ];
        rows.add(&GUILDS, guild);
        add_items(rows, (GUILD_STORAGE, id), &self.storage.items);
        for m in &self.members {
            let member = vec![
                m.member_id.into(),
                id.into(),
                m.class.into(),
                m.permissions.into(),
                m.guild_points.into(),
                m.nickname.as_str().into(),
                m.contribution.into(),
                m.war_kills.into(),
                m.war_deaths.into(),
                self.seen.get(&m.member_id).copied().unwrap_or(0).into(),
                m.fortress_position.into(),
            ];
            rows.add(&MEMBERS, member);
        }
        for s in &self.spent {
            let spending = vec![
                s.id.into(),
                id.into(),
                s.at.into(),
                s.by.as_str().into(),
                s.points.into(),
                s.reason.into(),
            ];
            rows.add(&SPENDINGS, spending);
        }
    }
}

impl Record for War {
    fn add_rows(&self, id: u32, rows: &mut Rows) {
        let ([declarer, defender], [of_declarer, of_defender]) = (self.guilds, self.points);
        let war = vec![
            id.into(),
            declarer.into(),
            defender.into(),
            of_declarer.into(),
            of_defender.into(),
            self.goal.into(),
            self.prize.into(),
            self.ends.unwrap_or(0).into(),
        ];
        rows.add(&WARS, war);
    }
}

fn war(row: &Row) -> Result<(u32, War), String> {
    let mut row = Reader::new(&WARS, row);
    let id = row.take()?;
    let war = War {
        guilds: [row.take()?, row.take()?],
        points: [row.take()?, row.take()?],
        goal: row.take()?,
        prize: row.take()?,
        ends: Some(row.take()?).filter(|ends| *ends != 0),
        given_up: None,
    };
    Ok((id, war))
}

impl Persist for Guilds {
    /// No member is in the game yet, so none has the storage open.
    fn load(store: &dyn Store) -> Result<Self, String> {
        let mut guilds = BTreeMap::new();
        for row in store.read(&GUILDS, &[])? {
            let mut row = Reader::new(&GUILDS, &row);
            let number: u32 = row.take()?;
            let guild = Guild {
                name: row.take()?,
                level: row.take()?,
                points: row.take()?,
                notice: row.take()?,
                message: row.take()?,
                storage: Storage {
                    gold: row.take()?,
                    items: read_items(store, (GUILD_STORAGE, number))?,
                },
                spent: Vec::new(),
                open_to: None,
                union: Some(row.take()?).filter(|union| *union != 0),
                prize: row.take()?,
                members: Vec::new(),
                seen: BTreeMap::new(),
                election: None,
            };
            guilds.insert(number, guild);
        }
        let mut of = BTreeMap::new();
        let mut known = read_known(store)?;
        for row in store.read(&MEMBERS, &[])? {
            let mut row = Reader::new(&MEMBERS, &row);
            let (character, number): (u32, u32) = (row.take()?, row.take()?);
            let who = known.remove(&character).ok_or("a member is no character")?;
            let guild = guilds.get_mut(&number).ok_or("a member has no guild")?;
            let mut member = member(character, who, row.take()?, row.take()?);
            member.guild_points = row.take()?;
            member.nickname = row.take()?;
            member.contribution = row.take()?;
            member.war_kills = row.take()?;
            member.war_deaths = row.take()?;
            guild.seen.insert(character, row.take()?);
            member.fortress_position = row.take()?;
            guild.members.push(member);
            of.insert(character, number);
        }
        for row in store.read(&SPENDINGS, &[])? {
            let mut row = Reader::new(&SPENDINGS, &row);
            let (id, number): (u32, u32) = (row.take()?, row.take()?);
            let guild = guilds.get_mut(&number).ok_or("points went for no guild")?;
            guild.spent.push(Spending {
                id,
                at: row.take()?,
                by: row.take()?,
                points: row.take()?,
                reason: row.take()?,
            });
        }
        for guild in guilds.values_mut() {
            guild.spent.sort_by_key(|spending| spending.id);
        }
        let wars: Result<Kept<War>, String> = store.read(&WARS, &[])?.iter().map(war).collect();
        Ok(Self {
            open: guilds.into_iter().collect(),
            wars: wars?,
            of,
            missed: BTreeMap::new(),
        })
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.open.changed(before, after);
        self.wars.changed(before, after);
    }
}

impl Record for Penalty {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        rows.add(&PENALTIES, vec![character.into(), self.ends.into()]);
    }
}

impl Persist for Penalties {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let penalty = |row: &Row| -> Result<(u32, Penalty), String> {
            let mut row = Reader::new(&PENALTIES, row);
            Ok((row.take()?, Penalty { ends: row.take()? }))
        };
        let rows = store.read(&PENALTIES, &[])?;
        let penalties: Result<Kept<Penalty>, String> = rows.iter().map(penalty).collect();
        Ok(Self(penalties?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

impl Record for Recall {
    fn add_rows(&self, character: u32, rows: &mut Rows) {
        rows.add(&RECALLS, vec![character.into(), self.again.into()]);
    }
}

impl Persist for Recalls {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let recall = |row: &Row| -> Result<(u32, Recall), String> {
            let mut row = Reader::new(&RECALLS, row);
            Ok((row.take()?, Recall { again: row.take()? }))
        };
        let rows = store.read(&RECALLS, &[])?;
        let recalls: Result<Kept<Recall>, String> = rows.iter().map(recall).collect();
        Ok(Self(recalls?))
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
