//! Who there is: the characters with their things, their guilds, and the store they come from.

use std::sync::{Mutex, MutexGuard};

use server::persist::rows::{Change, Row, Rows, Table, Value};
use server::persist::tables::{self, Counters};
use server::refdata::RefData;
use server::store::{AccountId, Character, Item, Position, Storage, Store, BAG_START};

/// How many characters a guild has.
const GUILD: u32 = 40;

/// The slots of a swordsman's things, and what goes into each: TypeID3 and 4.
const WORN: [(u8, (u32, u32)); 8] = [
    (0, (3, 1)),
    (1, (3, 3)),
    (2, (3, 2)),
    (3, (3, 5)),
    (4, (3, 4)),
    (5, (3, 6)),
    (6, (6, 2)),
    (7, (4, 1)),
];

/// One skill of each of the rows of blows a swordsman casts in turn.
const BLOWS: [u32; 3] = [3, 30, 38];

/// The slots of the potions, how many stacks of each kind there are, and how many potions a
/// stack has.
pub const HP_POTIONS: u8 = BAG_START;
pub const MP_POTIONS: u8 = HP_POTIONS + STACKS;
pub const STACKS: u8 = 20;
const STACK: u16 = 50;

/// The characters, each the only one of the account that has its id. What the world writes is
/// dropped, and nobody's password is hashed, which alone takes tens of milliseconds.
pub struct People {
    characters: Mutex<Vec<Character>>,
    /// The last serial number of a thing of theirs, after which the world goes on.
    counters: Counters,
}

impl People {
    pub fn new(mut characters: Vec<Character>) -> People {
        let mut counters = Counters::default();
        for c in &mut characters {
            counters.number(c.equipment.iter_mut().chain(&mut c.bag));
        }
        People {
            characters: Mutex::new(characters),
            counters,
        }
    }

    pub fn all(&self) -> MutexGuard<'_, Vec<Character>> {
        self.characters.lock().expect("one thread")
    }
}

impl Store for People {
    fn read(&self, table: &'static Table, _: &[(&'static str, Value)]) -> Result<Vec<Row>, String> {
        let people = self.all();
        let ids = people.iter().map(|c| c.id);
        let mut rows = Rows::default();
        match table.name {
            "guilds" => return Ok(ids.filter(|id| leads(*id)).map(guild).collect()),
            "guild_members" => return Ok(ids.map(member).collect()),
            "counters" => self.counters.add_rows(&mut rows),
            "characters" => {
                for c in people.iter() {
                    tables::add_character(&mut rows, AccountId(c.id), c);
                }
            }
            _ => {}
        }
        let rows = Rows::default().changes_to(rows).into_iter();
        let rows = rows.filter(|change| change.table.name == table.name);
        Ok(rows.filter_map(|change| change.after).collect())
    }

    fn write(&self, _: &[Change]) -> Result<(), String> {
        Ok(())
    }

    fn characters(&self, account: AccountId) -> Result<Vec<Character>, String> {
        let people = self.all();
        let of = people.iter().filter(|c| c.id == account.0);
        Ok(of.cloned().collect())
    }

    fn storage(&self, _: AccountId) -> Result<Storage, String> {
        Ok(Storage::default())
    }
}

/// Whether the character `id` is the master of its guild.
fn leads(id: u32) -> bool {
    id % GUILD == 1
}

/// The number of the guild of the character `id`.
fn number(id: u32) -> u32 {
    (id - 1) / GUILD + 1
}

/// The row of the guild whose master `id` is, in the order of the table's columns.
fn guild(id: u32) -> Row {
    let name = format!("Guild{}", number(id));
    let (level, points, gold, union, prize, mercenaries) = (5u8, 0u32, 0u64, 0u32, 0u64, 0u8);
    vec![
        number(id).into(),
        name.as_str().into(),
        level.into(),
        points.into(),
        "".into(),
        "".into(),
        gold.into(),
        union.into(),
        prize.into(),
        mercenaries.into(),
    ]
}

/// The row of the member `id`, in the order of the table's columns.
fn member(id: u32) -> Row {
    let class = if leads(id) { 0u8 } else { 10 };
    let mut row: Row = vec![id.into(), number(id).into(), class.into()];
    let (permissions, points) = (0u32, 0u32);
    row.extend([permissions.into(), points.into(), "".into()]);
    let (contribution, kills, deaths, seen, post) = (0u32, 0u32, 0u32, 0u64, 0u8);
    row.extend([contribution.into(), kills.into(), deaths.into()]);
    row.extend([seen.into(), post.into()]);
    row
}

/// A Chinese swordsman of `level` with the best things that fit it, whole and full of life.
pub fn swordsman(refdata: &RefData, level: u8) -> Character {
    let best = |kind: (u32, u32)| {
        let rows = refdata.items().iter().filter(|(_, row)| {
            row.type_ids() == Some((3, 1, kind.0, kind.1))
                && row.country() == Some(0)
                && row.gender() != Some("Woman")
                && !row.is_rare()
                && !row.is_cash()
                && row.required_level().unwrap_or(0) <= u32::from(level)
        });
        let best = rows.max_by_key(|(id, row)| (row.required_level(), **id));
        u32::try_from(*best?.0).ok()
    };
    let worn = WORN.into_iter();
    let equipment = worn.filter_map(|(slot, kind)| Some(Item::one(slot, best(kind)?)));

    let potions = |kind: &str, first: u8| {
        let code = format!("ITEM_ETC_{kind}_POTION_{:02}", 1 + (level / 20).min(4));
        let potion = refdata.item_named(&code).expect("the data has the potions");
        (first..first + STACKS).map(move |slot| Item::new(slot, potion, STACK))
    };
    let bag = potions("HP", HP_POTIONS).chain(potions("MP", MP_POTIONS));

    let blows = BLOWS.into_iter().filter_map(|id| {
        let of = refdata.skill_levels(refdata.skill(id)?.group_id());
        let known = of.values().filter(|row| {
            let needs = row.mastery_req();
            needs.is_none_or(|(_, needs)| needs <= u32::from(level))
        });
        known.last().copied()
    });
    let blows: Vec<_> = blows.collect();
    let mastery = blows.iter().find_map(|row| row.mastery_req());

    let up = u16::from(level - 1);
    Character {
        level,
        max_level: level,
        strength: 20 + 4 * up,
        intellect: 20 + up,
        hp: 1_000_000,
        mp: 1_000_000,
        masteries: mastery.map(|(id, _)| (id, level)).into_iter().collect(),
        skills: blows.iter().map(|row| row.id()).collect(),
        equipment: equipment.collect(),
        bag: bag.collect(),
        ..Character::new("", 1907, 0x22, Position::at(25000, 969.0, 0.0, 1419.0))
    }
}
