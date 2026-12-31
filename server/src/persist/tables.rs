//! The core's tables, and the rows that stand for an account, a character and a
//! storage. Each kind of row is written and read here and nowhere else, its
//! values in the order of its table's columns.

use std::collections::BTreeMap;

use super::rows::{FromValue, Reader, Row, Rows, Table, Value};
use crate::blue::{BlueValue, BlueValues};
use crate::store::{AccountId, Character, Item, Position, Storage, Store, BAG_START};

pub static ACCOUNTS: Table = Table {
    name: "accounts",
    key: 1,
    columns: &["id", "username", "password_hash"],
    unique: &["username"],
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
    unique: &["name"],
};

pub static MASTERIES: Table = Table {
    name: "masteries",
    key: 2,
    columns: &["character_id", "mastery_id", "level"],
    unique: &[],
};

pub static SKILLS: Table = Table {
    name: "skills",
    key: 2,
    columns: &["character_id", "skill_id"],
    unique: &[],
};

pub static STORAGES: Table = Table {
    name: "storages",
    key: 1,
    columns: &["account_id", "gold"],
    unique: &[],
};

pub static ITEMS: Table = Table {
    name: "items",
    key: 1,
    columns: &[
        "serial",
        "place",
        "owner",
        "slot",
        "ref_id",
        "count",
        "wear",
        "plus",
        "max_durability_cut",
        "variance",
        "blue",
        "bought_by",
        "awake_until",
        "mask",
    ],
    unique: &["place", "owner", "slot"],
};

/// The places an item can be in: a character's inventory and avatar slots, an
/// account's storage, a guild's, the bag of a pet, the merchant of the consignment and
/// the bag of a character's transport.
const INVENTORY: u8 = 0;
const AVATAR: u8 = 1;
const STORAGE: u8 = 2;
pub const GUILD_STORAGE: u8 = 3;
pub const PET_BAG: u8 = 4;
pub const CONSIGNMENT: u8 = 5;
pub const TRANSPORT_BAG: u8 = 6;

pub static ITEM_LOG: Table = Table {
    name: "item_log",
    key: 2,
    columns: &[
        "change_set",
        "line",
        "operation",
        "character_id",
        "other_id",
        "serial",
        "ref_id",
        "amount",
        "guild_id",
    ],
    unique: &[],
};

pub static COUNTERS: Table = Table {
    name: "counters",
    key: 1,
    columns: &["name", "last"],
    unique: &[],
};

/// The last number given out of each kind, by its name. Every change set moves
/// that of the change sets on by one, so a set that is missing or a second
/// server on the same store is found out by the next set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counters(BTreeMap<String, u64>);

pub const CHANGE_SET: &str = "change_set";
const ACCOUNT: &str = "account";
const CHARACTER: &str = "character";
const ITEM: &str = "item";

impl Counters {
    pub fn read(store: &(impl Store + ?Sized)) -> Result<Counters, String> {
        let mut counters = Counters::default();
        for row in store.read(&COUNTERS, &[])? {
            let mut row = Reader::new(&COUNTERS, &row);
            counters.0.insert(row.take()?, row.take()?);
        }
        Ok(counters)
    }

    pub fn add_rows(&self, rows: &mut Rows) {
        for (name, last) in &self.0 {
            rows.add(&COUNTERS, vec![name.as_str().into(), (*last).into()]);
        }
    }

    /// 0 if none was given out yet.
    pub fn last(&self, name: &str) -> u64 {
        self.0.get(name).copied().unwrap_or(0)
    }

    pub fn next(&mut self, name: &str) -> u64 {
        let next = self.last(name) + 1;
        self.0.insert(name.to_owned(), next);
        next
    }

    pub fn next_account(&mut self) -> AccountId {
        AccountId(self.next_id(ACCOUNT))
    }

    pub fn next_character(&mut self) -> u32 {
        self.next_id(CHARACTER)
    }

    pub fn next_id(&mut self, name: &str) -> u32 {
        let id = u32::try_from(self.next(name));
        id.expect("the game stays far below 2^32")
    }

    /// Gives those of `items` that are new their serial numbers.
    pub fn number<'a>(&mut self, items: impl IntoIterator<Item = &'a mut Item>) {
        for item in items.into_iter().filter(|item| item.serial == 0) {
            item.serial = self.next(ITEM);
        }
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
    let named = store.read(&ACCOUNTS, &[("username", username.into())])?;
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
    equipment: &'a [Item],
    avatar: &'a [Item],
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
    let at = c.lasting_place();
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

/// The rows of the lists of character `id`.
fn add_lists(rows: &mut Rows, id: u32, lists: Lists) {
    for (mastery, level) in lists.masteries {
        let row = vec![id.into(), (*mastery).into(), (*level).into()];
        rows.add(&MASTERIES, row);
    }
    for skill in lists.skills {
        rows.add(&SKILLS, vec![id.into(), (*skill).into()]);
    }
    add_items(rows, (INVENTORY, id), lists.equipment);
    add_items(rows, (INVENTORY, id), lists.bag);
    add_items(rows, (AVATAR, id), lists.avatar);
}

/// A line of the item log: what a character gave to another or to a guild or got
/// from it, or threw away or picked up.
pub struct Passed {
    /// The original's number of the deed, or one that it does not have.
    pub operation: u8,
    /// The ids of the character whose line it is and of the other one, 0 for the
    /// ground and for a guild.
    pub character: u32,
    pub other: u32,
    /// The item's serial number and ref, 0 and 0 for gold.
    pub serial: u64,
    pub ref_id: u32,
    pub amount: u64,
    /// The id of the guild on the other side, or 0.
    pub guild: u32,
}

/// The rows of what passed in a change set, in the order it did.
pub fn add_passed(rows: &mut Rows, change_set: u64, passed: &[Passed]) {
    for (line, passed) in (1_u32..).zip(passed) {
        let row = vec![
            change_set.into(),
            line.into(),
            passed.operation.into(),
            passed.character.into(),
            passed.other.into(),
            passed.serial.into(),
            passed.ref_id.into(),
            passed.amount.into(),
            passed.guild.into(),
        ];
        rows.add(&ITEM_LOG, row);
    }
}

/// The rows of the items in a place, which is its kind and its owner's id.
pub fn add_items(rows: &mut Rows, (place, owner): (u8, u32), items: &[Item]) {
    for item in items {
        let row = vec![
            item.serial.into(),
            place.into(),
            owner.into(),
            item.slot.into(),
            item.ref_id.into(),
            item.count.into(),
            item.wear.into(),
            item.plus.into(),
            item.max_durability_cut.into(),
            item.variance.into(),
            item.blue.into(),
            item.bought_by.into(),
            item.awake_until.into(),
            item.mask.into(),
        ];
        rows.add(&ITEMS, row);
    }
}

impl From<BlueValues> for Value {
    fn from(values: BlueValues) -> Value {
        let values = values.iter();
        Value::Ints(
            values
                .flat_map(|value| [value.option.into(), value.amount.into()])
                .collect(),
        )
    }
}

impl FromValue for BlueValues {
    fn from_value(value: &Value) -> Option<BlueValues> {
        let Value::Ints(value) = value else {
            return None;
        };
        let pairs = value.chunks(2).map(|pair| {
            Some(BlueValue {
                option: pair[0].try_into().ok()?,
                amount: (*pair.get(1)?).try_into().ok()?,
            })
        });
        BlueValues::of(&pairs.collect::<Option<Vec<_>>>()?)
    }
}

/// The items in a place, by their slots.
pub fn read_items(
    store: &(impl Store + ?Sized),
    (place, owner): (u8, u32),
) -> Result<Vec<Item>, String> {
    let there = [("place", place.into()), ("owner", owner.into())];
    let mut items = Vec::new();
    for row in store.read(&ITEMS, &there)? {
        let mut row = Reader::new(&ITEMS, &row);
        let serial = row.take()?;
        let _place: u8 = row.take()?;
        let _owner: u32 = row.take()?;
        items.push(Item {
            serial,
            slot: row.take()?,
            ref_id: row.take()?,
            count: row.take()?,
            wear: row.take()?,
            plus: row.take()?,
            max_durability_cut: row.take()?,
            variance: row.take()?,
            blue: row.take()?,
            bought_by: row.take()?,
            awake_until: row.take()?,
            mask: row.take()?,
        });
    }
    items.sort_unstable_by_key(|item| item.slot);
    Ok(items)
}

/// The characters of `account`, in the order they were made.
pub fn read_characters(
    store: &(impl Store + ?Sized),
    account: AccountId,
) -> Result<Vec<Character>, String> {
    let rows = store.read(&CHARACTERS, &[("account_id", account.0.into())])?;
    rows.iter().map(|row| read_character(store, row)).collect()
}

/// What is shown of a character that is not in the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub ref_id: u32,
    pub level: u8,
    pub max_level: u8,
}

impl Known {
    pub fn of(c: &Character) -> Self {
        Self {
            name: c.name.clone(),
            ref_id: c.ref_id,
            level: c.level,
            max_level: c.max_level,
        }
    }
}

/// Every character there is, by its id: for a module that shows some that are
/// not in the game, such as the members of a guild, when it is loaded. It keeps
/// them in memory only, so that no second place says what a character is.
pub fn read_known(store: &(impl Store + ?Sized)) -> Result<BTreeMap<u32, Known>, String> {
    let mut known = BTreeMap::new();
    for row in store.read(&CHARACTERS, &[])? {
        let mut row = Reader::new(&CHARACTERS, &row);
        let id = row.take()?;
        let _account: u32 = row.take()?;
        let (name, ref_id) = (row.take()?, row.take()?);
        let _scale: u8 = row.take()?;
        let (level, max_level) = (row.take()?, row.take()?);
        let character = Known {
            name,
            ref_id,
            level,
            max_level,
        };
        known.insert(id, character);
    }
    Ok(known)
}

fn read_character(store: &(impl Store + ?Sized), row: &[Value]) -> Result<Character, String> {
    let mut row = Reader::new(&CHARACTERS, row);
    let id: u32 = row.take()?;
    let _account: u32 = row.take()?;
    let of_this = |table| store.read(table, &[("character_id", id.into())]);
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
    let carried = read_items(store, (INVENTORY, id))?;
    let (equipment, bag) = carried.into_iter().partition(|item| item.slot < BAG_START);
    let avatar = read_items(store, (AVATAR, id))?;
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
        position: read_place(&mut row)?.facing(row.take()?),
        outside: None,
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

/// The rows of `account`'s storage: its gold and its items.
pub fn add_storage(rows: &mut Rows, account: AccountId, storage: &Storage) {
    rows.add(&STORAGES, vec![account.0.into(), storage.gold.into()]);
    add_items(rows, (STORAGE, account.0), &storage.items);
}

/// The rows of `account`'s storage `was`, and those of `now`, which it has
/// become, as [`add_change`] has them of a character.
pub fn add_storage_change(
    (before, after): (&mut Rows, &mut Rows),
    account: AccountId,
    was: &Storage,
    now: &Storage,
) {
    before.add(&STORAGES, vec![account.0.into(), was.gold.into()]);
    after.add(&STORAGES, vec![account.0.into(), now.gold.into()]);
    let (had, has) = differing(&was.items, &now.items);
    add_items(before, (STORAGE, account.0), had);
    add_items(after, (STORAGE, account.0), has);
}

/// The storage of `account`, which every account has from its beginning.
pub fn read_storage(store: &(impl Store + ?Sized), account: AccountId) -> Result<Storage, String> {
    let rows = store.read(&STORAGES, &[("account_id", account.0.into())])?;
    let row = rows
        .first()
        .ok_or_else(|| format!("account {} has no storage", account.0))?;
    let mut row = Reader::new(&STORAGES, row);
    let _account: u32 = row.take()?;
    Ok(Storage {
        gold: row.take()?,
        items: read_items(store, (STORAGE, account.0))?,
    })
}

/// A saved point's columns: its region and coordinates, region 0 for none, as
/// the original keeps it. It has no heading.
fn saved_point(point: Option<Position>) -> [Value; 4] {
    let (region, x, y, z) = point.map_or((0, 0.0, 0.0, 0.0), |p| (p.region, p.x, p.y, p.z));
    [region.into(), x.into(), y.into(), z.into()]
}

fn read_saved_point(row: &mut Reader) -> Result<Option<Position>, String> {
    let point = read_place(row)?;
    Ok((point.region != 0).then_some(point))
}

fn read_place(row: &mut Reader) -> Result<Position, String> {
    let at = Position::at(row.take()?, row.take()?, row.take()?, row.take()?);
    Ok(at)
}
