//! The core's tables, and the rows that stand for an account, a character and a
//! storage. Each kind of row is written and read here and nowhere else, its
//! values in the order of its table's columns.

use super::rows::{Reader, Row, Rows, Table, Value};
use crate::store::{AccountId, Character, Item, Position, Storage, Store, BAG_START};

pub static ACCOUNTS: Table = Table {
    name: "accounts",
    key: 1,
    columns: &["id", "username", "password_hash"],
};

pub static CHARACTERS: Table = Table {
    name: "characters",
    key: 1,
    columns: &[
        "id",
        "account_id",
        "name",
        "ref_id",
        "scale",
        "level",
        "max_level",
        "exp",
        "skill_exp",
        "gold",
        "skill_points",
        "strength",
        "intellect",
        "stat_points",
        "hp",
        "mp",
        "inventory_size",
        "region",
        "x",
        "y",
        "z",
        "heading",
        "return_point",
        "returned_region",
        "returned_x",
        "returned_y",
        "returned_z",
        "died_region",
        "died_x",
        "died_y",
        "died_z",
    ],
};

pub static MASTERIES: Table = Table {
    name: "masteries",
    key: 2,
    columns: &["character_id", "mastery_id", "level"],
};

pub static SKILLS: Table = Table {
    name: "skills",
    key: 2,
    columns: &["character_id", "skill_id"],
};

pub static CHARACTER_ITEMS: Table = Table {
    name: "character_items",
    key: 3,
    columns: &["character_id", "avatar", "slot", "ref_id", "count"],
};

pub static STORAGES: Table = Table {
    name: "storages",
    key: 1,
    columns: &["account_id", "gold"],
};

pub static STORAGE_ITEMS: Table = Table {
    name: "storage_items",
    key: 2,
    columns: &["account_id", "slot", "ref_id", "count"],
};

pub static COUNTERS: Table = Table {
    name: "counters",
    key: 1,
    columns: &["change_set", "account", "character"],
};

/// What has been given out so far, one row. Every change set moves the first
/// on by one, so a set that is missing or a second server on the same store
/// is found out by the next set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// The number of the last change set.
    pub change_set: u64,
    /// The last account's id and the last character's.
    pub account: u32,
    pub character: u32,
}

impl Counters {
    pub fn row(&self) -> Row {
        vec![
            self.change_set.into(),
            self.account.into(),
            self.character.into(),
        ]
    }

    pub fn read(store: &(impl Store + ?Sized)) -> Result<Counters, String> {
        let rows = store.read(&COUNTERS, None)?;
        let [row] = &rows[..] else {
            return Err(format!("counters has {} rows, not one", rows.len()));
        };
        let mut row = Reader::new(&COUNTERS, row);
        Ok(Counters {
            change_set: row.take()?,
            account: row.take()?,
            character: row.take()?,
        })
    }
}

pub fn add_account(rows: &mut Rows, id: AccountId, username: &str, password_hash: &str) {
    let row = vec![id.0.into(), username.into(), password_hash.into()];
    rows.add(&ACCOUNTS, row);
}

/// The account `username` names, with its password hash.
pub fn read_account(
    store: &(impl Store + ?Sized),
    username: &str,
) -> Result<Option<(AccountId, String)>, String> {
    let named = store.read(&ACCOUNTS, Some(("username", &username.into())))?;
    let Some(row) = named.first() else {
        return Ok(None);
    };
    let mut row = Reader::new(&ACCOUNTS, row);
    let id = AccountId(row.take()?);
    let _username: String = row.take()?;
    Ok(Some((id, row.take()?)))
}

/// The lists of a character, with a row for each entry.
struct Lists<'a> {
    masteries: &'a [(u32, u8)],
    skills: &'a [u32],
    equipment: &'a [(u8, u32)],
    avatar: &'a [(u8, u32)],
    bag: &'a [Item],
}

/// The rows of character `c` of `account`: its own, its masteries, its skills
/// and its items.
pub fn add_character(rows: &mut Rows, account: AccountId, c: &Character) {
    rows.add(&CHARACTERS, character_row(account, c));
    let lists = Lists {
        masteries: &c.masteries,
        skills: &c.skills,
        equipment: &c.equipment,
        avatar: &c.avatar,
        bag: &c.bag,
    };
    add_lists(rows, c.id, lists);
}

/// The rows of character `was`, and those of `now`, which it has become. A
/// character has a hundred rows and more, of which an action changes one or
/// two, so what a list begins and ends with on both sides is left out.
pub fn add_change(
    (before, after): (&mut Rows, &mut Rows),
    account: AccountId,
    was: &Character,
    now: &Character,
) {
    before.add(&CHARACTERS, character_row(account, was));
    after.add(&CHARACTERS, character_row(account, now));
    let masteries = differing(&was.masteries, &now.masteries);
    let skills = differing(&was.skills, &now.skills);
    let equipment = differing(&was.equipment, &now.equipment);
    let avatar = differing(&was.avatar, &now.avatar);
    let bag = differing(&was.bag, &now.bag);
    let had = Lists {
        masteries: masteries.0,
        skills: skills.0,
        equipment: equipment.0,
        avatar: avatar.0,
        bag: bag.0,
    };
    let has = Lists {
        masteries: masteries.1,
        skills: skills.1,
        equipment: equipment.1,
        avatar: avatar.1,
        bag: bag.1,
    };
    add_lists(before, was.id, had);
    add_lists(after, now.id, has);
}

/// Both lists without what they begin with alike and end with alike.
fn differing<'a, T: PartialEq>(was: &'a [T], now: &'a [T]) -> (&'a [T], &'a [T]) {
    let same = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let (was, now) = (&was[same..], &now[same..]);
    let ends = was.iter().rev().zip(now.iter().rev());
    let same = ends.take_while(|(a, b)| a == b).count();
    (&was[..was.len() - same], &now[..now.len() - same])
}

fn character_row(account: AccountId, c: &Character) -> Row {
    let at = c.position;
    let mut row: Row = vec![
        c.id.into(),
        account.0.into(),
        c.name.as_str().into(),
        c.ref_id.into(),
        c.scale.into(),
        c.level.into(),
        c.max_level.into(),
        c.exp.into(),
        c.skill_exp.into(),
        c.gold.into(),
        c.skill_points.into(),
        c.strength.into(),
        c.intellect.into(),
        c.stat_points.into(),
        c.hp.into(),
        c.mp.into(),
        c.inventory_size.into(),
        at.region.into(),
        at.x.into(),
        at.y.into(),
        at.z.into(),
        at.heading.into(),
        c.return_point.into(),
    ];
    row.extend(saved_point(c.returned_from));
    row.extend(saved_point(c.died_at));
    row
}

/// The rows of the lists of character `id`, each worn item with a count of one.
fn add_lists(rows: &mut Rows, id: u32, lists: Lists) {
    for (mastery, level) in lists.masteries {
        let row = vec![id.into(), (*mastery).into(), (*level).into()];
        rows.add(&MASTERIES, row);
    }
    for skill in lists.skills {
        rows.add(&SKILLS, vec![id.into(), (*skill).into()]);
    }
    let worn = |&(slot, ref_id): &(u8, u32)| Item {
        slot,
        ref_id,
        count: 1,
    };
    let equipment = lists.equipment.iter().map(|item| (false, worn(item)));
    let bag = lists.bag.iter().map(|item| (false, *item));
    let avatar = lists.avatar.iter().map(|item| (true, worn(item)));
    for (avatar, item) in equipment.chain(bag).chain(avatar) {
        let row = vec![
            id.into(),
            avatar.into(),
            item.slot.into(),
            item.ref_id.into(),
            item.count.into(),
        ];
        rows.add(&CHARACTER_ITEMS, row);
    }
}

/// The characters of `account`, in the order they were made.
pub fn read_characters(
    store: &(impl Store + ?Sized),
    account: AccountId,
) -> Result<Vec<Character>, String> {
    let rows = store.read(&CHARACTERS, Some(("account_id", &account.0.into())))?;
    rows.iter().map(|row| read_character(store, row)).collect()
}

fn read_character(store: &(impl Store + ?Sized), row: &[Value]) -> Result<Character, String> {
    let mut row = Reader::new(&CHARACTERS, row);
    let id: u32 = row.take()?;
    let _account: u32 = row.take()?;
    let of_this = |table| store.read(table, Some(("character_id", &id.into())));
    let mut masteries = Vec::new();
    for row in of_this(&MASTERIES)? {
        let mut row = Reader::new(&MASTERIES, &row);
        let _character: u32 = row.take()?;
        masteries.push((row.take()?, row.take()?));
    }
    let mut skills = Vec::new();
    for row in of_this(&SKILLS)? {
        let mut row = Reader::new(&SKILLS, &row);
        let _character: u32 = row.take()?;
        skills.push(row.take()?);
    }
    let (mut equipment, mut avatar, mut bag) = (Vec::new(), Vec::new(), Vec::new());
    for row in of_this(&CHARACTER_ITEMS)? {
        let mut row = Reader::new(&CHARACTER_ITEMS, &row);
        let _character: u32 = row.take()?;
        let of_avatar: bool = row.take()?;
        let item = read_item(&mut row)?;
        match of_avatar {
            true => avatar.push((item.slot, item.ref_id)),
            false if item.slot < BAG_START => equipment.push((item.slot, item.ref_id)),
            false => bag.push(item),
        }
    }
    Ok(Character {
        id,
        name: row.take()?,
        ref_id: row.take()?,
        scale: row.take()?,
        level: row.take()?,
        max_level: row.take()?,
        exp: row.take()?,
        skill_exp: row.take()?,
        gold: row.take()?,
        skill_points: row.take()?,
        strength: row.take()?,
        intellect: row.take()?,
        stat_points: row.take()?,
        hp: row.take()?,
        mp: row.take()?,
        inventory_size: row.take()?,
        position: Position {
            region: row.take()?,
            x: row.take()?,
            y: row.take()?,
            z: row.take()?,
            heading: row.take()?,
        },
        return_point: row.take()?,
        returned_from: read_saved_point(&mut row)?,
        died_at: read_saved_point(&mut row)?,
        masteries,
        skills,
        equipment,
        avatar,
        bag,
    })
}

fn read_item(row: &mut Reader) -> Result<Item, String> {
    Ok(Item {
        slot: row.take()?,
        ref_id: row.take()?,
        count: row.take()?,
    })
}

/// The rows of `account`'s storage: its gold, and its items from slot 0 on.
pub fn add_storage(rows: &mut Rows, account: AccountId, storage: &Storage) {
    rows.add(&STORAGES, vec![account.0.into(), storage.gold.into()]);
    for item in &storage.items {
        let row = vec![
            account.0.into(),
            item.slot.into(),
            item.ref_id.into(),
            item.count.into(),
        ];
        rows.add(&STORAGE_ITEMS, row);
    }
}

/// The storage of `account`, which every account has from its beginning.
pub fn read_storage(store: &(impl Store + ?Sized), account: AccountId) -> Result<Storage, String> {
    let of_this = |table| store.read(table, Some(("account_id", &account.0.into())));
    let rows = of_this(&STORAGES)?;
    let row = rows
        .first()
        .ok_or_else(|| format!("account {} has no storage", account.0))?;
    let mut row = Reader::new(&STORAGES, row);
    let _account: u32 = row.take()?;
    let gold = row.take()?;
    let mut items = Vec::new();
    for row in of_this(&STORAGE_ITEMS)? {
        let mut row = Reader::new(&STORAGE_ITEMS, &row);
        let _account: u32 = row.take()?;
        items.push(read_item(&mut row)?);
    }
    Ok(Storage { gold, items })
}

/// A saved point's columns: its region and coordinates, region 0 for none, as
/// the original keeps it. It has no heading.
fn saved_point(point: Option<Position>) -> [Value; 4] {
    let (region, x, y, z) = point.map_or((0, 0.0, 0.0, 0.0), |p| (p.region, p.x, p.y, p.z));
    [region.into(), x.into(), y.into(), z.into()]
}

fn read_saved_point(row: &mut Reader) -> Result<Option<Position>, String> {
    let point = Position {
        region: row.take()?,
        x: row.take()?,
        y: row.take()?,
        z: row.take()?,
        heading: 0,
    };
    Ok((point.region != 0).then_some(point))
}
