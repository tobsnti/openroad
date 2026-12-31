//! Who there is: the characters with their things, their guilds, and the store they come from.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use server::blue::{BlueValue, BlueValues};
use server::persist::rows::{Change, Row, Rows, Table, Value};
use server::persist::tables::{self, Counters};
use server::refdata::RefData;
use server::store::{AccountId, Character, Item, Position, Storage, Store, BAG_START};
use server::tick::STEPS_PER_SECOND;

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

/// The blue values of each of its things, as far as the thing can have them.
const BLUE: [&str; 3] = ["MATTR_STR", "MATTR_INT", "MATTR_DUR"];

/// All that a character wears and has learned goes by its level and by whether its party has it
/// for the force.
pub type Kind = (u8, bool);

/// The sword, cold, and lightning or the force. The buffs of all three run together.
fn masteries((_, force): Kind) -> [u32; 3] {
    [257, 273, if force { 276 } else { 274 }]
}

/// No skill of the user's data has a higher number.
const LAST_SKILL: u32 = 40_000;

/// One skill of each of the rows of blows it casts in turn.
const BLOWS: [u32; 3] = [3, 30, 38];

/// The slots of the potions, how many stacks of each kind there are, and how many potions a
/// stack has.
pub const HP_POTIONS: u8 = BAG_START;
pub const MP_POTIONS: u8 = HP_POTIONS + STACKS;
pub const STACKS: u8 = 20;
const STACK: u16 = 50;
/// And of the scroll that calls the mercenaries of a guild.
pub const SCROLL: u8 = MP_POTIONS + STACKS;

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
pub fn leads(id: u32) -> bool {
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

/// A Chinese swordsman of `kind` with the best things that fit it, whole and full of life.
pub fn swordsman(refdata: &RefData, kind: Kind) -> Character {
    let (level, _) = kind;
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
    let equipment = worn.filter_map(|(slot, kind)| blue(refdata, Item::one(slot, best(kind)?)));

    let potions = |kind: &str, first: u8| {
        let code = format!("ITEM_ETC_{kind}_POTION_{:02}", 1 + (level / 20).min(4));
        let potion = refdata.item_named(&code).expect("the data has the potions");
        (first..first + STACKS).map(move |slot| Item::new(slot, potion, STACK))
    };
    let scroll = refdata.item_named("ITEM_ETC_GUILD_CH_SOLDIER1_SCROLL");
    let scroll = scroll.map(|scroll| Item::one(SCROLL, scroll));
    let bag = potions("HP", HP_POTIONS).chain(potions("MP", MP_POTIONS));

    let up = u16::from(level - 1);
    Character {
        level,
        max_level: level,
        strength: 20 + 4 * up,
        intellect: 20 + up,
        hp: 1_000_000,
        mp: 1_000_000,
        masteries: masteries(kind).map(|id| (id, level)).to_vec(),
        skills: learned(refdata, kind),
        equipment: equipment.collect(),
        bag: bag.chain(scroll).collect(),
        ..Character::new("", 1907, 0x22, Position::at(25000, 969.0, 0.0, 1419.0))
    }
}

/// `item` with the blue values that it can have at its degree.
fn blue(refdata: &RefData, item: Item) -> Option<Item> {
    let row = refdata.items().get(&i32::try_from(item.ref_id).ok()?)?;
    let degree = usize::try_from(row.degree()?).ok()?;
    let values = BLUE.iter().filter_map(|name| {
        let options = refdata.magic_options().degrees(name);
        let option = options.get(degree - 1).filter(|option| option.fits(row))?;
        let (option, amount) = (option.id, *option.amounts().last()?);
        Some(BlueValue { option, amount })
    });
    let blue = BlueValues::of(&values.collect::<Vec<_>>())?;
    Some(Item { blue, ..item })
}

/// All that a swordsman of `kind` can have learned, each skill as high as it gets.
fn learned(refdata: &RefData, kind: Kind) -> Vec<u32> {
    let mut known = BTreeMap::new();
    for row in (1..=LAST_SKILL).filter_map(|id| refdata.skill(id)) {
        let (mastery, other) = row.masteries();
        let needs = row.mastery_req().map_or(0, |(_, needs)| needs);
        if masteries(kind).contains(&mastery) && other == 0 && needs <= u32::from(kind.0) {
            let best = known.entry(row.group_id()).or_insert(row);
            if row.basic_level() > best.basic_level() {
                *best = row;
            }
        }
    }
    known.values().map(|row| row.id()).collect()
}

/// A skill that somebody casts whenever it can.
#[derive(Clone, Copy)]
pub struct Cast {
    pub skill: u32,
    pub mp: u32,
    /// How many steps it runs, `None` for a blow.
    pub runs: Option<u64>,
    /// How many steps later it is cast again.
    pub every: u64,
}

/// What a swordsman that has `learned` these skills casts: its blows, its buffs, and the circle
/// that heals who stands in it. Of the buffs that take each other's place that is the one that
/// needs most of its mastery.
pub fn casts(refdata: &RefData, learned: &[u32]) -> Vec<Cast> {
    let steps = |ms: u32| u64::from(ms) * STEPS_PER_SECOND / 1000 + 1;
    let group = |id: &u32| refdata.skill(*id).map(|row| row.group_id());
    let rows_of_blows: Vec<_> = BLOWS.iter().filter_map(group).collect();
    let (mut casts, mut buffs) = (Vec::new(), BTreeMap::new());
    for row in learned.iter().filter_map(|id| refdata.skill(*id)) {
        let cast = |runs: Option<u32>| Cast {
            skill: row.id(),
            mp: row.mp_cost(),
            runs: runs.map(steps),
            every: steps(row.reuse_delay_ms().max(runs.unwrap_or(0))),
        };
        if rows_of_blows.contains(&row.group_id()) {
            casts.push(cast(None));
            continue;
        }
        let buff = refdata.buff(row.id());
        let own = buff.filter(|buff| !buff.targeted && (buff.lies || buff.area.is_none()));
        if let Some(runs) = own.and_then(|buff| buff.dura_ms) {
            let needs = row.mastery_req();
            let best = buffs.entry(row.action_overlap());
            let best = best.or_insert((needs, cast(Some(runs))));
            if needs.map(|(_, level)| level) > best.0.map(|(_, level)| level) {
                *best = (needs, cast(Some(runs)));
            }
        }
    }
    casts.extend(buffs.into_values().map(|(_, cast)| cast));
    casts
}
