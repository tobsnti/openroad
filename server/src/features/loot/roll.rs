//! What falls when a monster dies: the original's rule over its tables
//! ([`crate::drops`]) [F OpenVSRO, e404152d5]. Nothing else decides it.
//!
//! The original draws a monster's loot when it spawns, and at its death only
//! which of it falls. Here both happen at its death, which comes to the same.

use fastrand::Rng;
use sro_textdata::itemdata::{with_roll, ItemDataRow, HIGHEST_ROLL};
use sro_textdata::magicoption::NOT_REPARABLE;

use crate::blue::BlueValue;
use crate::drops::Kind;
use crate::durability::keep_left;
use crate::placed::Dropped;
use crate::refdata::{MonsterRef, RefData};
use crate::store::Item;
use crate::world::World;

/// The last class of equipment that falls with a plus.
const LAST_WITH_PLUS: u32 = 23;

/// How much a monster drops. Of a pair of numbers one between them is drawn.
struct Share {
    rounds: u32,
    /// How many finds there are at most.
    most: usize,
    /// How many times the gold of its level a pile holds.
    gold: u32,
    /// How often a round tries for each kind of item until it has one.
    tries: u32,
    /// What falls before the rounds: equipment that nobody can repair, other
    /// equipment, what adds a plus, and return scrolls.
    unrepairable: [u32; 2],
    equipment: [u32; 2],
    elixirs: [u32; 2],
    scrolls: [u32; 2],
}

impl Share {
    /// A monster that drops nothing before the rounds.
    fn rounds(rounds: u32, most: usize, gold: u32, tries: u32) -> Share {
        Share {
            rounds,
            most,
            gold,
            tries,
            unrepairable: [0, 0],
            equipment: [0, 0],
            elixirs: [0, 0],
            scrolls: [0, 0],
        }
    }

    /// The numbers of `monster`, called `name`, by its class, or those that the
    /// tables have for it alone. They have more kinds for MOB_RM_ROC, but
    /// nothing places it. A party monster has 9 times the gold and the tries.
    fn of(data: &RefData, ref_id: u32, name: &str, monster: &MonsterRef) -> Share {
        let class = monster.rarity & 0xf;
        let unique = Share {
            unrepairable: [5, 8],
            equipment: [0, 2],
            elixirs: [0, 2],
            scrolls: [10, 20],
            ..Share::rounds(10, 60, 30, 30)
        };
        let mut share = match (class, name) {
            (3, "MOB_TK_BONELORD") => Share {
                equipment: [0, 1],
                ..unique
            },
            (3, "MOB_TQ_WHITESNAKE") => Share {
                tries: 60,
                equipment: [1, 3],
                elixirs: [1, 3],
                ..unique
            },
            (3, _) => unique,
            (8, _) => Share {
                unrepairable: [1, 2],
                elixirs: [1, 2],
                ..Share::rounds(10, 60, 30, 30)
            },
            (1, _) => Share::rounds(2, 9, 1, 1),
            (4, _) => Share::rounds(5, 30, 4, 4),
            (5, _) => Share::rounds(60, 60, 1, 1),
            (6, _) => Share::rounds(4, 20, 1, 1),
            (7, _) => Share::rounds(8, 30, 4, 1),
            _ => Share::rounds(1, 8, 1, 1),
        };
        let own = data.drops().own(ref_id);
        if !own.is_empty() {
            share = Share::rounds(1, share.most, 1, 1);
        }
        // The one blue value that a row gives to equipment is that nobody can repair it.
        let unrepairable = own.iter().any(|row| (row.command, row.group) == (4, 0));
        for row in own {
            match (row.command, row.group) {
                (1, 11) => [share.gold, share.rounds] = row.values,
                (1, 12) => share.tries = row.values[0],
                (2, 0) if unrepairable => share.unrepairable = row.values,
                (2, 0) => share.equipment = row.values,
                (2, 6) => share.elixirs = row.values,
                (2, 14) if class != 8 => share.scrolls = row.values,
                _ => {}
            }
        }
        if monster.is_party_monster() {
            share.gold *= 9;
            share.tries *= 9;
        }
        share
    }
}

/// What `monster`, one of `ref_id`, drops for a character whose highest level
/// was `killer`. The bench may fix the chance of gold
/// (`BENCH_GOLD_DROP_PERMILLE`, bench contract); then one pile at that chance
/// is all, so that a test kill drops at most one (lead, 2026-11-21).
pub(super) fn roll(
    world: &mut World,
    ref_id: u32,
    monster: &MonsterRef,
    killer: u8,
) -> Vec<Dropped> {
    let mut chance = world.chance().fork();
    let fixed = world.gold_drop();
    let data = world.refdata();
    match fixed {
        None => loot(data, chance, ref_id, monster, killer),
        Some(permille) if chance.u16(0..1000) < permille => {
            let pile = pile(data, &mut chance, monster.level, 1);
            pile.into_iter().collect()
        }
        Some(_) => Vec::new(),
    }
}

pub(super) fn loot(
    data: &RefData,
    chance: Rng,
    ref_id: u32,
    monster: &MonsterRef,
    killer: u8,
) -> Vec<Dropped> {
    // A quest's own monsters drop nothing.
    if data.is_quest_monster(ref_id) {
        return Vec::new();
    }
    let name = data.code_name(ref_id).unwrap_or_default();
    let share = Share::of(data, ref_id, name, monster);
    let mut draw = Draw {
        data,
        chance,
        level: monster.level,
        country: data.country(ref_id).unwrap_or(0),
        found: Vec::new(),
    };
    draw.fixed(&share);
    draw.given(ref_id);
    for _ in 0..share.rounds {
        draw.round(share.gold, share.tries);
    }
    let Draw {
        mut chance,
        mut found,
        ..
    } = draw;
    found.truncate(share.most);
    // Up to 6 levels above the monster cost the killer nothing.
    let above = killer.saturating_sub(monster.level);
    if above > 6 {
        found.retain(|_| chance.f32() < 1.0 - 0.04 * f32::from(above));
    }
    found
}

/// A pile of `times` the gold that a monster of `level` drops.
fn pile(data: &RefData, chance: &mut Rng, level: u8, times: u32) -> Option<Dropped> {
    let amount = chance.u32(data.gold_at(level)?) * times;
    let ref_id = data.gold_pile(amount)?;
    Some(Dropped::Gold { ref_id, amount })
}

/// The loot of one monster while it is drawn.
struct Draw<'a> {
    data: &'a RefData,
    chance: Rng,
    level: u8,
    country: u8,
    found: Vec<Dropped>,
}

impl Draw<'_> {
    /// What falls before the rounds, one by one.
    fn fixed(&mut self, share: &Share) {
        // The tables have one class of equipment for each level.
        let chances = self.data.drops().chances(Kind::Equip, self.level);
        let mut classes = (1..).zip(chances).filter(|(_, chance)| **chance > 0.0);
        let class = classes.next().map_or(0, |(class, _)| class);
        for (counts, unrepairable) in [(share.unrepairable, true), (share.equipment, false)] {
            for _ in 0..self.between(counts) {
                let piece = self.piece(class, unrepairable);
                self.found.extend(piece.map(Dropped::Item));
            }
        }
        for _ in 0..self.between(share.elixirs) {
            let of = ["WEAPON", "SHIELD", "ARMOR", "ACCESSARY"][self.chance.usize(..4)];
            let elixir = format!("ITEM_ETC_ARCHEMY_REINFORCE_RECIPE_{of}_B");
            self.give(self.data.item_named(&elixir));
        }
        let scroll = self.data.item_named("ITEM_ETC_SCROLL_RETURN_02");
        for _ in 0..self.between(share.scrolls) {
            self.give(scroll);
        }
    }

    /// A piece of equipment of `class` that falls before the rounds: no jewellery, and
    /// only one with blue values.
    fn piece(&mut self, class: u32, unrepairable: bool) -> Option<Item> {
        let no_jewellery = |item: &ItemDataRow| !matches!(item.type_ids(), Some((3, 1, 5 | 12, _)));
        let mut item = self.item(Kind::Equip, class, no_jewellery)?;
        item.plus = self.chance.u8(1..=5).min(self.chance.u8(1..=5));
        let mut item = self.with_blue_values(item)?;
        let options = self.data.magic_options().degrees(NOT_REPARABLE);
        if let Some(row) = options.first().filter(|_| unrepairable) {
            let (option, amount) = (row.id, 0);
            item.blue = item.blue.and(BlueValue { option, amount })?;
        }
        Some(item)
    }

    /// `item` with the blue values it falls with, `None` if it falls without. A rare
    /// piece always has some, and 31 of 101 others. How many is the lowest of four draws
    /// of 1 to 6, or fewer if one comes twice or has no chance.
    fn with_blue_values(&mut self, mut item: Item) -> Option<Item> {
        let row = self.data.item(item.ref_id)?;
        let names = self.data.options_of_loot(row)?;
        if row.rarity() != 2 && self.chance.u32(0..101) > 30 {
            return None;
        }
        let most = (0..4).fold(row.most_magic_options, |most, _| {
            most.min(self.chance.u8(1..=6))
        });
        let (mut drawn, mut blue) = (Vec::new(), item.blue);
        for _ in 0..most {
            let name = self.chance.choice(names)?;
            let degrees = self.data.magic_options().degrees(name);
            let at = hit(self.chance.f32(), degrees.iter().map(|row| row.chance));
            let row = at.map(|at| degrees[at]).filter(|_| !drawn.contains(&name));
            let Some(row) = row else {
                continue;
            };
            let option = row.id;
            let amount = self.chance.choice(row.amounts())?;
            blue = blue.and(BlueValue { option, amount })?;
            drawn.push(name);
        }
        // It falls with the durability of its kind, although it can have more
        // [V capture, peer vSRO].
        keep_left(&mut item, self.data, |item| item.blue = blue);
        Some(item)
    }

    /// One of the item `ref_id`, if there is one.
    fn give(&mut self, ref_id: Option<u32>) {
        let item = ref_id.map(|ref_id| self.rolled(Item::one(0, ref_id)));
        self.found.extend(item.map(Dropped::Item));
    }

    /// `item` with a roll for each white value it has. The lowest of three draws
    /// makes it, so that good ones are rare.
    fn rolled(&mut self, mut item: Item) -> Item {
        let row = self.data.item(item.ref_id);
        for place in 0..row.map_or(0, |row| row.white_values().len()) {
            let lowest = (0..3).map(|_| self.chance.f32()).fold(1.0, f32::min);
            let roll = (lowest * f32::from(HIGHEST_ROLL)) as u8;
            item.variance = with_roll(item.variance, place, roll);
        }
        item
    }

    /// A number from the first to the second, or the first if a row has them the
    /// wrong way round.
    fn between(&mut self, [least, most]: [u32; 2]) -> u32 {
        self.chance.u32(least..=most.max(least))
    }

    /// What only monsters of this `ref_id` drop: items of a group, any of them
    /// each time, and single ones, which fall as their row has them.
    fn given(&mut self, ref_id: u32) {
        let drops = self.data.drops();
        for row in drops.given_groups(ref_id) {
            if self.chance.f32() < row.chance {
                for _ in 0..self.between([row.min.into(), row.max.into()]) {
                    let item = self.chance.choice(drops.group(row.group));
                    let item = item.filter(|item| self.chance.f32() < item.chance);
                    self.give(item.map(|item| item.item));
                }
            }
        }
        for row in drops.given(ref_id) {
            for _ in 0..self.between([row.draws_min.into(), row.draws_max.into()]) {
                let mut item = Item::one(0, row.item);
                item.plus = row.plus;
                let falls = self.chance.f32() < row.chance;
                self.found.extend(falls.then_some(Dropped::Item(item)));
            }
        }
    }

    /// One round: gold, and one item of each kind but for what is drawn in
    /// place of another. One piece of equipment in 1,000 is a rare one.
    fn round(&mut self, gold: u32, tries: u32) {
        let falls = if self.level < 40 { 0.7 } else { 0.9 };
        if self.chance.f32() < falls {
            let pile = pile(self.data, &mut self.chance, self.level, gold);
            self.found.extend(pile);
        }
        let mut either = |one, other, of| match self.chance.u32(0..of) {
            0 => one,
            _ => other,
        };
        let kinds = [
            either(Kind::RareEquip, Kind::Equip, 1000),
            Kind::Recover,
            Kind::Cure,
            Kind::Reinforce,
            Kind::Tablet,
            either(Kind::Ammo, Kind::Scroll, 2),
            either(Kind::MagicStone, Kind::AttrStone, 2),
        ];
        for kind in kinds {
            let item = (0..tries).find_map(|_| {
                let class = self.class(kind)?;
                let item = self.item(kind, class, |_| true)?;
                self.with_plus(item)
            });
            let item = item.map(|item| self.with_blue_values(item).unwrap_or(item));
            self.found.extend(item.map(Dropped::Item));
        }
    }

    /// `item`, with a plus if it is equipment. `None` for a piece that draws one but is
    /// of too high a class for it.
    fn with_plus(&mut self, item: Item) -> Option<Item> {
        let row = self.data.item(item.ref_id)?;
        if !row.is_equipment() {
            return Some(item);
        }
        let plus = self.data.drops().plus(self.chance.f32());
        (plus == 0 || row.class() <= LAST_WITH_PLUS).then_some(Item { plus, ..item })
    }

    /// The class that is drawn for an item of `kind`, `None` for no item.
    fn class(&mut self, kind: Kind) -> Option<u32> {
        let chances = self.data.drops().chances(kind, self.level);
        let at = hit(self.chance.f32(), chances.iter().copied())?;
        u32::try_from(at + 1).ok()
    }

    /// One of the items of `class` that `fits`, by their weights. For one whose
    /// level is above the monster's another of the same type is drawn, from the
    /// next class below; that of rare equipment is the third.
    fn item(
        &mut self,
        kind: Kind,
        mut class: u32,
        fits: impl Fn(&ItemDataRow) -> bool,
    ) -> Option<Item> {
        let below = if kind == Kind::RareEquip { 3 } else { 1 };
        // A monster of country 3 is of both.
        let country = match self.country {
            3 => self.chance.u8(0..=1),
            country => country,
        };
        let mut type_ids = None;
        loop {
            let rows = self.data.drops().items(kind, country, class).iter();
            let rows = rows.filter_map(|row| Some((row, self.data.item(row.item)?)));
            let same = |item: &ItemDataRow| type_ids.is_none_or(|ids| item.type_ids() == ids);
            let rows: Vec<_> = rows.filter(|(_, item)| fits(item) && same(item)).collect();
            let weights = rows.iter().map(|(row, _)| row.weight as f32);
            let at = hit(self.chance.f32() * weights.clone().sum::<f32>(), weights)?;
            let (row, item) = rows[at];
            if item.required_level().unwrap_or(0) <= self.level.into() {
                let falls = self.chance.u32(0..100) < row.percent;
                return falls.then(|| self.rolled(Item::new(0, row.item, row.count)));
            }
            type_ids = Some(item.type_ids());
            class = class.checked_sub(below)?;
        }
    }
}

/// Which of `shares`, laid end to end, `at` lies in; `None` past the last.
fn hit(mut at: f32, mut shares: impl Iterator<Item = f32>) -> Option<usize> {
    shares.position(|share| {
        at -= share;
        at < 0.0
    })
}
