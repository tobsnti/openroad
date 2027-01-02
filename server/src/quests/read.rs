//! How the quests are read from the user's files and from our own lists.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::repeat;
use std::str::FromStr;

use packets::agent::job::Job;
use sro_textdata::characterdata::{CharacterData, CharacterDataRow};
use sro_textdata::collectionbook::CollectionTheme;
use sro_textdata::itemdata::{ItemData, ItemDataRow};
use sro_textdata::magicoption::MagicOptionData;
use sro_textdata::names::TextdataNames;
use sro_textdata::quest::{QuestRow, QuestTable};
use sro_textdata::questreward::{QuestRewardItems, QuestRewardRow};
use sro_textdata::{LoadError, Table};

use super::{
    Answer, Bad, Bet, Captive, Drink, Drops, Escort, Foe, Goal, Hours, Key, Limit, Lists, Party,
    Pay, Places, Price, Quest, Refill, Share, Speech, Stack, Step, Suit, Supply, Task, Text, Then,
    Tool, Trap, Trial, Visit, Wants, HEARTS,
};
use crate::blue::{BlueValue, BlueValues};
use crate::gameworld::{Shrine, SHRINES};
use crate::nest::Nest;
use crate::store::Position;
use crate::tsv;

/// How many levels below that of a quest a character can take it, if neither the user's files nor
/// the list says something else. The original has a number for each quest, and this one for most of
/// those that have none in the files [F OpenVSRO, e404152d5].
const EARLY: u8 = 10;

/// The quests of the `lists` that the tables have, and [`HEARTS`], by their numbers. A quest whose
/// texts leave something open is an error, like a row that does not read.
pub(crate) fn read(
    lists: Lists,
    tables: [&str; 8],
    characters: &CharacterData,
    items: &ItemData,
    nests: &[Nest],
    themes: &[CollectionTheme],
    options: &MagicOptionData,
) -> Result<Vec<Quest>, String> {
    let failed = |error: LoadError| error.to_string();
    let [quests, lines, rewards, reward_items, texts @ ..] = tables;
    let mut tables = Tables {
        quests: QuestTable::parse(quests, lines).map_err(failed)?,
        rewards: Table::parse(rewards).map_err(failed)?,
        reward_items: QuestRewardItems::parse(reward_items).map_err(failed)?,
        texts: TextdataNames::default(),
        characters,
        items,
        nests,
        themes,
        options,
        visits: BTreeMap::new(),
        trials: BTreeMap::new(),
        takers: BTreeMap::new(),
        tools: BTreeMap::new(),
        catches: BTreeMap::new(),
        drops: BTreeMap::new(),
        answers: BTreeMap::new(),
        times: BTreeMap::new(),
        refills: BTreeMap::new(),
        parties: BTreeMap::new(),
        escorts: BTreeMap::new(),
        bets: BTreeMap::new(),
        gifts: BTreeMap::new(),
        steps: BTreeMap::new(),
        shares: BTreeMap::new(),
    };
    for table in texts {
        let texts = TextdataNames::parse(table).map_err(failed)?;
        tables.texts.0.extend(texts.0);
    }
    for line in tsv::lines(lists.visits) {
        let [quest, visit @ ..] = tsv::columns::<9>(line);
        tables.visits.entry(quest).or_default().push(visit);
    }
    for line in tsv::lines(lists.trials) {
        let [quest, trial @ ..] = tsv::columns::<20>(line);
        tables.trials.entry(quest).or_default().push(trial);
    }
    for line in tsv::lines(lists.takers) {
        let [quest, taker @ ..] = tsv::columns::<5>(line);
        tables.takers.insert(quest, taker);
    }
    for line in tsv::lines(lists.tools) {
        let [quest, tool @ ..] = tsv::columns::<15>(line);
        tables.tools.entry(quest).or_default().push(tool);
    }
    for line in tsv::lines(lists.catches) {
        let [quest, catch @ ..] = tsv::columns::<10>(line);
        tables.catches.entry(quest).or_default().push(catch);
    }
    for line in tsv::lines(lists.drops) {
        let [quest, drops @ ..] = tsv::columns::<3>(line);
        tables.drops.insert(quest, drops);
    }
    for line in tsv::lines(lists.answers) {
        let [quest, answer @ ..] = tsv::columns::<4>(line);
        tables.answers.entry(quest).or_default().push(answer);
    }
    for line in tsv::lines(lists.times) {
        let [quest, times @ ..] = tsv::columns::<7>(line);
        tables.times.insert(quest, times);
    }
    for line in tsv::lines(lists.refills) {
        let [quest, refill @ ..] = tsv::columns::<7>(line);
        tables.refills.insert(quest, refill);
    }
    for line in tsv::lines(lists.parties) {
        let [quest, party @ ..] = tsv::columns::<12>(line);
        tables.parties.entry(quest).or_default().push(party);
    }
    for line in tsv::lines(lists.gifts) {
        let [quest, gifts @ ..] = tsv::columns::<3>(line);
        tables.gifts.insert(quest, gifts);
    }
    for line in tsv::lines(lists.escorts) {
        let [quest, escort @ ..] = tsv::columns::<10>(line);
        tables.escorts.insert(quest, escort);
    }
    for line in tsv::lines(lists.bets) {
        let [quest, bet @ ..] = tsv::columns::<5>(line);
        tables.bets.insert(quest, bet);
    }
    for line in tsv::lines(lists.steps) {
        let [quest, step @ ..] = tsv::columns::<10>(line);
        tables.steps.entry(quest).or_default().push(step);
    }
    for line in tsv::lines(lists.shares) {
        let [quest, share] = tsv::columns::<2>(line);
        tables.shares.insert(quest, share);
    }
    let entries: BTreeMap<&str, Entry> = tsv::lines(lists.quests).map(entry).collect();
    let mut given = Vec::new();
    for (id, row) in &tables.quests.by_id {
        if let Some(entry) = entries.get(row.codename.as_str()) {
            let quest = tables.quest(*id, row, entry);
            given.push(quest.map_err(|why| format!("quest {}: {why}", row.codename))?);
        }
    }
    given.extend(tables.hearts());
    given.sort_by_key(|quest| quest.id);
    Ok(given)
}

/// Who can take a quest, by the fields of [`Quest`].
struct Taker {
    from: u8,
    country: Option<u8>,
    suit: Option<Suit>,
    after: Vec<BTreeMap<u32, u32>>,
    instead: BTreeSet<u32>,
    during: Option<u32>,
    until: BTreeSet<u32>,
    holds: Vec<Vec<u32>>,
    reopens: BTreeSet<u32>,
    starts_over: BTreeSet<u32>,
}

/// What the list has for a quest where its texts are wrong or say nothing: its
/// NPCs, its monsters, and [`Quest::texts`].
struct Entry<'a> {
    /// `0` where no NPC gives it.
    npc: Option<&'a str>,
    /// Those that pay, with a `/` between them.
    payers: &'a str,
    monsters: Option<&'a str>,
    texts: Option<&'a str>,
}

/// The quest in the `line` of the list, and what the list has for it.
fn entry(line: &str) -> (&str, Entry<'_>) {
    let [quest, npcs, monsters, texts] = tsv::columns::<4>(line);
    let (npc, payers) = npcs.split_once('>').unwrap_or((npcs, "-"));
    let entry = Entry {
        npc: listed(npc),
        payers,
        monsters: listed(monsters),
        texts: listed(texts),
    };
    (quest, entry)
}

/// What is in a `column` of a list, `-` for nothing.
fn listed(column: &str) -> Option<&str> {
    Some(column).filter(|column| *column != "-")
}

/// The parts of a `column` of a list, which `between` stands between.
fn parts(column: &str, between: char) -> impl Iterator<Item = &str> {
    listed(column)
        .into_iter()
        .flat_map(move |parts| parts.split(between))
}

/// The code name of an `item` of a list, without how many there are.
fn name_of(item: &str) -> &str {
    item.split_once('=').map_or(item, |(name, _)| name)
}

/// The number that a `column` of a list is.
fn whole<T: FromStr>(column: &str) -> Result<T, String> {
    let number = column.parse();
    number.map_err(|_| format!("{column} is no number"))
}

/// The place in a `column` of a list, which has its region, where in it that is, and `N`
/// numbers more, with a space between them.
fn place<const N: usize>(column: &str) -> Option<(Position, [f32; N])> {
    let (region, numbers) = column.split_once(' ')?;
    let numbers: Result<Vec<f32>, _> = numbers.split(' ').map(str::parse).collect();
    let numbers = numbers.ok()?;
    let (&[x, y, z], more) = numbers.split_first_chunk()?;
    let place = Position::at(region.parse().ok()?, x, y, z);
    Some((place, more.try_into().ok()?))
}

struct Tables<'a> {
    quests: QuestTable,
    rewards: Table<QuestRewardRow>,
    reward_items: QuestRewardItems,
    texts: TextdataNames,
    characters: &'a CharacterData,
    items: &'a ItemData,
    nests: &'a [Nest],
    themes: &'a [CollectionTheme],
    options: &'a MagicOptionData,
    /// The rows of the lists of visits, trials, takers, tools and catches, by the code
    /// names of the quests.
    visits: BTreeMap<&'a str, Vec<[&'a str; 8]>>,
    trials: BTreeMap<&'a str, Vec<[&'a str; 19]>>,
    takers: BTreeMap<&'a str, [&'a str; 4]>,
    tools: BTreeMap<&'a str, Vec<[&'a str; 14]>>,
    catches: BTreeMap<&'a str, Vec<[&'a str; 9]>>,
    drops: BTreeMap<&'a str, [&'a str; 2]>,
    answers: BTreeMap<&'a str, Vec<[&'a str; 3]>>,
    times: BTreeMap<&'a str, [&'a str; 6]>,
    refills: BTreeMap<&'a str, [&'a str; 6]>,
    parties: BTreeMap<&'a str, Vec<[&'a str; 11]>>,
    escorts: BTreeMap<&'a str, [&'a str; 9]>,
    bets: BTreeMap<&'a str, [&'a str; 4]>,
    gifts: BTreeMap<&'a str, [&'a str; 2]>,
    steps: BTreeMap<&'a str, Vec<[&'a str; 9]>>,
    shares: BTreeMap<&'a str, &'a str>,
}

/// The goals of a quest that leads the character step by step, what goes with each of them, and
/// what the quest gives in the end.
type Stepped = (Vec<Goal>, Vec<Step>, Pay);

impl Tables<'_> {
    fn quest(&self, id: u32, row: &QuestRow, entry: &Entry) -> Result<Quest, String> {
        let code = row.codename.as_str();
        let often = self.text(row.times_key.as_deref())?;
        // Where the two texts differ, the description agrees with the original server.
        let described = self.text(row.description_key.as_deref())?;
        let times = described.split("<br>").find_map(times);
        let times = times.or_else(|| self::times(often));
        let exp = |amount| u32::try_from(amount).map_err(|_| "it gives too much experience");
        let contents = self.quests.contents(code).ok_or("it has no lines")?;
        let before = self.before(code);
        let (stepped, steps, pays) = self.stepped(row, &before, entry.monsters)?;
        let listed = QuestRewardRow {
            gold: pays.gold,
            exp: pays.exp.into(),
            ..QuestRewardRow::default()
        };
        let known = self.rewards.get(id);
        let reward = known.or((!steps.is_empty()).then_some(&listed));
        let reward = reward.ok_or("it has no reward")?;
        let mut gifts = self.gifts(id)?;
        gifts.extend(pays.items.iter().filter_map(|one| Some((*one.first()?, 1))));
        let (items, choice) = if reward.choose_one {
            (Vec::new(), gifts)
        } else {
            (gifts, Vec::new())
        };
        let [own, blue] = self.gifts.get(code).copied().unwrap_or(["-"; 2]);

        let npc = match entry.npc {
            Some("0") => None,
            listed => Some(self.giver(row, listed)?),
        };
        let payers = parts(entry.payers, '/').map(|code| self.model(code));
        let mut payers: Vec<u32> = payers.collect::<Result<_, String>>()?;
        let mut visits = self.visits(code)?;
        let trial = self.trial(code)?;
        let trial = trial.map(|(line, trial)| (line, Task::Trial(trial)));
        let tools = self.tools(code)?.into_iter();
        let (proof, tools): (Vec<_>, Vec<_>) = tools.partition(|(line, _)| *line == 0);
        let proof = proof.first();
        let proof = proof.map(|(_, tool)| [(tool.item, 1), (tool.piece, 1)]);
        let tools = tools.into_iter();
        let (first, tools): (Vec<_>, Vec<_>) = tools.partition(|(_, tool)| tool.most.is_some());
        let tools = tools
            .into_iter()
            .map(|(line, tool)| (line, Task::Tool(tool)));
        let traps = self.traps(code)?.into_iter();
        let traps = traps.map(|(line, trap)| (line, Task::Catch(trap)));
        let kills = self.kills(row)?.map(|task| (1, task));
        let collection = self.collection(&contents.objective_keys)?;
        let collection = collection.map(|task| (1, task));
        let listed = trial.into_iter().chain(tools).chain(traps);
        let mut tasks: BTreeMap<u8, Task> = listed.chain(kills).chain(collection).collect();
        // Without a monster it asks for the way to another NPC, who pays for it.
        let hunted = entry.monsters.or(self.hunted(row)?);
        let sent = hunted.is_none() && visits.is_empty() && tasks.is_empty();
        if let (true, Some(npc)) = (payers.is_empty(), npc) {
            payers.push(if sent { self.other(row, npc)? } else { npc });
        }
        let payer = *payers.first().ok_or("nobody pays for it")?;
        if sent {
            let own = self.items(code).into_iter().map(|(_, item)| (item, 1));
            let visit = Visit {
                npc: payer,
                takes: own.collect(),
                ..Default::default()
            };
            visits.insert(1, visit);
        }
        let way = visits.values().find(|visit| payers.contains(&visit.npc));
        let mut texts = self.talk(code, entry.texts, way)?;
        if described.contains("(Restricted to once per day)") {
            // The fifth of the seven is not for the full bag.
            texts.swap(Text::NoRoom as usize, Text::Today as usize);
        }
        let visits = visits.into_iter();
        tasks.extend(visits.map(|(line, visit)| (line, Task::Visit(visit))));
        let from = contents.least_level;
        let early = npc.map_or(0, |_| EARLY);
        let from = from.unwrap_or(row.required_level.saturating_sub(early));
        let taker = self.taker(code, from, &before)?;
        let mut goals = match steps.is_empty() {
            true => self.goals(row, &before, entry.monsters, tasks)?,
            false => stepped,
        };
        for (line, tool) in first {
            let goal = usize::from(line).checked_sub(1);
            let goal = goal.and_then(|goal| goals.get_mut(goal));
            let goal = goal.ok_or_else(|| format!("it has no line {line}"))?;
            goal.first.push(tool);
        }
        let (limit, places) = self.times(code)?;
        let quest = Quest {
            id,
            code: code.to_owned(),
            level: row.required_level,
            from: taker.from,
            country: taker.country,
            suit: taker.suit,
            times: times.ok_or_else(|| format!("how often is {often:?}"))?,
            once: contents.once,
            npc,
            payers,
            share: self.share(code, &texts)?,
            texts,
            answers: self.answers(code)?,
            goals,
            steps,
            proof,
            drops: self.drops(code)?,
            after: taker.after,
            instead: taker.instead,
            during: taker.during,
            until: taker.until,
            holds: taker.holds,
            reopens: taker.reopens,
            starts_over: taker.starts_over,
            refill: self.refill(code)?,
            bet: self.bet(code)?,
            limit,
            places,
            gold: reward.gold,
            exp: exp(reward.exp)?,
            skill_exp: exp(reward.skill_exp)?,
            skill_points: reward.skill_points,
            shrine_points: shrine_points(reward)?,
            berserk_level: reward.berserk_level,
            items,
            own_country: own == "x",
            blue: self.blue(blue)?,
            choice,
            hidden: known.is_none(),
        };
        if let Some(mute) = quest
            .visits()
            .find(|way| way.says.is_empty() && !quest.payers.contains(&way.npc))
        {
            return Err(format!("the NPC {} has nothing to say", mute.npc));
        }
        let gives = quest.pays_in_items() || !quest.parcel().is_empty();
        if gives && quest.text(Text::NoRoom).is_empty() {
            return Err("its NPC never says that the bag is full".to_owned());
        }
        Ok(quest)
    }

    /// The quest [`HEARTS`]. Its items are the potion that it gives and the heart that it
    /// takes.
    fn hearts(&self) -> Option<Quest> {
        let mut rows = self.quests.by_id.iter();
        let (id, row) = rows.find(|(_, row)| row.codename == HEARTS)?;
        let line = self.quests.contents(HEARTS)?.objective_keys.first()?;
        let [(1, potion), (2, item)] = self.items(HEARTS)[..] else {
            return None;
        };
        let monsters = Vec::new();
        Some(Quest {
            id: *id,
            code: HEARTS.to_owned(),
            level: row.required_level,
            goals: vec![Goal {
                line: line.clone(),
                first: Vec::new(),
                task: Task::Gather { monsters, item },
                count: u32::MAX,
            }],
            items: vec![(potion, 1)],
            ..Default::default()
        })
    }

    /// [`Quest::items`] of the quest `id`. The pieces of an item count together,
    /// wherever the rows have them, and fill as few slots as they can
    /// [F OpenVSRO, e404152d5].
    fn gifts(&self, id: u32) -> Result<Vec<Stack>, String> {
        let mut pieces = BTreeMap::new();
        for row in self.reward_items.items(id) {
            *pieces.entry(row.codename.as_str()).or_insert(0) += row.count;
        }
        let mut gifts = Vec::new();
        for (name, count) in pieces {
            gifts.extend(self.stacks(name, count)?);
        }
        Ok(gifts)
    }

    /// [`Quest::blue`], as the list has it.
    fn blue(&self, column: &str) -> Result<BlueValues, String> {
        let values = parts(column, '+').map(|value| {
            let (name, number) = value.split_once(' ').unwrap_or((value, ""));
            let amount = whole(number)?;
            let degrees = self.options.degrees(name);
            let row = degrees.iter().find(|row| u16::from(row.degree) == amount);
            let option = row
                .ok_or_else(|| format!("there is no blue value {value}"))?
                .id;
            Ok(BlueValue { option, amount })
        });
        let values = values.collect::<Result<Vec<_>, String>>()?;
        BlueValues::of(&values).ok_or_else(|| "it gives too many blue values".to_owned())
    }

    /// The item with the code name `name`.
    fn item(&self, name: &str) -> Result<u32, String> {
        let mut rows = self.items.0.iter();
        let row = rows.find(|(_, row)| row.code_name() == name);
        row.and_then(|(id, _)| u32::try_from(*id).ok())
            .ok_or_else(|| format!("there is no item {name}"))
    }

    /// `left` pieces of the item `name`, by the slots they take.
    fn stacks(&self, name: &str, mut left: u32) -> Result<Vec<Stack>, String> {
        let mut rows = self.items.0.iter();
        let row = rows.find(|(_, row)| row.code_name() == name);
        let (item, most) = row
            .and_then(|(id, row)| Some((u32::try_from(*id).ok()?, row.max_stack()?)))
            .and_then(|(item, most)| Some((item, u16::try_from(most).ok()?)))
            .filter(|(_, most)| *most > 0)
            .ok_or_else(|| format!("no slot holds the item {name}"))?;
        let mut stacks = Vec::new();
        while left > 0 {
            let stack = u16::try_from(left).map_or(most, |left| left.min(most));
            stacks.push((item, stack));
            left -= u32::from(stack);
        }
        Ok(stacks)
    }

    /// The quests that lead to the quest `code`.
    fn before(&self, code: &str) -> BTreeSet<u32> {
        let leads = |row: &QuestRow| {
            let contents = self.quests.contents(&row.codename);
            contents.is_some_and(|contents| contents.follow_ups.iter().any(|next| next == code))
        };
        let rows = self.quests.by_id.iter().filter(|(_, row)| leads(row));
        rows.map(|(id, _)| *id).collect()
    }

    /// The visits that the list has for the quest `code`, by the numbers of their
    /// goals.
    fn visits(&self, code: &str) -> Result<BTreeMap<u8, Visit>, String> {
        let rows = self.visits.get(code).into_iter().flatten();
        let visits = rows.map(|row| {
            let [line, npc, takes, gives, says, again, no_room, told] = *row;
            let line: u8 = line.parse().map_err(|_| format!("the line {line}"))?;
            let say =
                |column| listed(column).map_or(Ok(Speech::new()), |said| self.speech(code, said));
            let (says, last) = says.split_once('|').unwrap_or((says, "-"));
            let (again, after) = again.split_once('|').unwrap_or((again, again));
            let visit = Visit {
                npc: self.model(npc)?,
                takes: self.parcel(takes)?,
                gives: self.parcel(gives)?,
                says: say(says)?,
                last: say(last)?,
                again: say(again)?,
                after: say(after)?,
                no_room: say(no_room)?,
                told: say(told)?,
            };
            if visit.gives.len() > visit.takes.len() && visit.no_room.is_empty() {
                return Err(format!("{npc} never says that the bag is full"));
            }
            Ok((line, visit))
        });
        visits.collect()
    }

    /// What the list has for the quest of `row` if that leads the character step by step. A step
    /// without an NPC is the hunt for the `monsters` that the quest has in its own list, and what
    /// that pays the quest gives in the end. `after` are the quests before it.
    fn stepped(
        &self,
        row: &QuestRow,
        after: &BTreeSet<u32>,
        monsters: Option<&str>,
    ) -> Result<Stepped, String> {
        let code = row.codename.as_str();
        let (mut goals, mut steps, mut end) = (Vec::new(), Vec::new(), Pay::default());
        for step in self.steps.get(code).into_iter().flatten() {
            let [line, npc, shows, wants, pays, says, no_room, told, meanwhile] = *step;
            let (line, text) = line.split_once('>').unwrap_or((line, line));
            let text = format!("SN_CON_{code}_{:02}", whole::<u8>(text)?);
            let text = self.line(&text)?;
            let say =
                |column| listed(column).map_or(Ok(Speech::new()), |said| self.speech(code, said));
            let pays = self.pay(pays)?;
            match listed(npc) {
                Some(npc) => {
                    let visit = Visit {
                        npc: self.model(npc)?,
                        shows: self.parcel(shows)?,
                        wants: self.parcel(wants)?,
                        pays,
                        says: self.keys(code, says)?,
                        no_room: say(no_room)?,
                        told: say(told)?,
                        ..Visit::default()
                    };
                    if !visit.pays.items.is_empty() && visit.no_room.is_empty() {
                        return Err(format!("{npc} never says that the bag is full"));
                    }
                    goals.push(Goal {
                        line: text.to_owned(),
                        first: Vec::new(),
                        task: Task::Visit(visit),
                        count: 1,
                    });
                }
                None => {
                    goals.extend(self.hunts(row, after, monsters, &[text])?);
                    end = pays;
                }
            }
            let meanwhile = parts(meanwhile, '/').map(|one| {
                let (npc, said) = one
                    .split_once('=')
                    .ok_or_else(|| format!("who says {one}"))?;
                Ok((self.model(npc)?, self.speech(code, said)?))
            });
            steps.push(Step {
                line: whole(line)?,
                meanwhile: meanwhile.collect::<Result<_, String>>()?,
            });
        }
        Ok((goals, steps, end))
    }

    /// What an NPC pays by a `column` of a list: `gold=`, `exp=` and items, with a `/` between
    /// them, and a `|` between items of which the character gets one.
    fn pay(&self, column: &str) -> Result<Pay, String> {
        let mut pay = Pay::default();
        for part in parts(column, '/') {
            match part.split_once('=') {
                Some(("gold", gold)) => pay.gold = whole(gold)?,
                Some(("exp", exp)) => pay.exp = whole(exp)?,
                _ => {
                    let one = part.split('|').map(|name| self.item(name));
                    pay.items.push(one.collect::<Result<_, String>>()?);
                }
            }
        }
        Ok(pay)
    }

    /// The trial that the list has for the quest `code`, and the number of its goal. More rows are
    /// the trials that come after it.
    fn trial(&self, code: &str) -> Result<Option<(u8, Trial)>, String> {
        let rows = self.trials.get(code).map_or(&[][..], Vec::as_slice);
        let parties = self.parties.get(code).map_or(&[][..], Vec::as_slice);
        if ![0, rows.len()].contains(&parties.len()) {
            let (trials, parties) = (rows.len(), parties.len());
            return Err(format!("{parties} rows of a party for {trials} trials"));
        }
        let parties = parties.iter().map(Some).chain(repeat(None));
        let trials = rows.iter().zip(parties);
        let trials = trials.map(|(row, party)| self.one_trial(code, row, party));
        let mut trials = trials.collect::<Result<Vec<_>, _>>()?.into_iter();
        let Some((line, mut first)) = trials.next() else {
            return Ok(None);
        };
        first.next = trials.map(|(_, trial)| trial).collect();
        Ok(Some((line, first)))
    }

    /// The trial of the quest `code` in a `row` of the list, which is for a `party` if that has a
    /// row, too, and the number of its goal.
    fn one_trial(
        &self,
        code: &str,
        row: &[&str; 19],
        party: Option<&[&str; 11]>,
    ) -> Result<(u8, Trial), String> {
        let [line, open, enter, suit, cargo, waits, scene, foe, rest @ ..] = *row;
        let [helpers, every, lasts, half, lost, calm, rest @ ..] = rest;
        let [takes, gives, stands, world, then] = rest;
        let line: u8 = line.parse().map_err(|_| format!("the line {line}"))?;
        let time = |column: &str| {
            let time: Result<u32, _> = column.parse();
            time.map_err(|_| format!("the time {column}"))
        };
        let text = |said: &str| listed(said).map(|said| self.key(code, said)).transpose();
        let (enter, stays) = enter.split_once('>').unwrap_or((enter, "-"));
        let escort = self.escorts.get(code);
        let again = party.map_or(["-"; 3], |[.., again, full, tomorrow]| {
            [*again, *full, *tomorrow]
        });
        let trial = Trial {
            world: listed(world).map_or_else(|| format!("INS_{}", spelled(code)), str::to_owned),
            open: time(open)? * 60_000,
            enter: text(enter)?,
            stays: text(stays)?,
            suit: text(suit)?,
            cargo: text(cargo)?,
            waits: time(waits)?,
            scene: listed(scene).map(str::to_owned),
            foe: listed(foe).map(|foe| self.foe(foe)).transpose()?,
            helpers: parts(helpers, '+')
                .map(|helper| self.foe(helper))
                .collect::<Result<_, _>>()?,
            every: time(every)?,
            lasts: time(lasts)? * 60,
            half: text(half)?,
            lost: text(lost)?,
            calm: text(calm)?,
            supply: self.supply(code, self.parcel(takes)?, again)?,
            gives: self.parcel(gives)?,
            stands: listed(stands).map_or(Ok(0), time)? * 1_000,
            party: party.map(|row| self.party(code, row)).transpose()?,
            escort: escort.map(|row| self.escort(code, row)).transpose()?,
            then: match then {
                "-" => Then::Npc,
                "paid" => Then::Paid,
                next => Then::Next(self.id(next)?),
            },
            next: Vec::new(),
        };
        Ok((line, trial))
    }

    /// Who goes with the character through the trial of the quest `code`, as a `row` of the list
    /// says it.
    fn escort(&self, code: &str, row: &[&str; 9]) -> Result<Escort, String> {
        let [companion, ends, arrives, greets, begins, late, says, scene, out] = *row;
        let text = |said: &str| self.key(code, said);
        let no_place = |at: &str| format!("no place is {at}");
        let ends = parts(ends, '/').map(|at| {
            let (at, [reach]) = place(at).ok_or_else(|| no_place(at))?;
            Ok((at, reach))
        });
        let (ten, five) = late.split_once(',').ok_or("it is late only once")?;
        let out = listed(out).map(|at| place(at).ok_or_else(|| no_place(at)));
        let out = out.transpose()?.map(|(out, [])| out);
        let scene = listed(scene).map(|scene| {
            let (name, seconds) = scene.split_once(' ')?;
            Some((name.to_owned(), seconds.parse().ok()?))
        });
        Ok(Escort {
            companion: self.model(companion)?,
            ends: ends.collect::<Result<_, String>>()?,
            brings: match arrives {
                "companion" => true,
                "character" => false,
                _ => return Err(format!("nobody arrives as {arrives}")),
            },
            greets: listed(greets).map(text).transpose()?,
            begins: text(begins)?,
            late: [text(ten)?, text(five)?],
            says: parts(says, '+').map(text).collect::<Result<_, _>>()?,
            scene: match scene {
                Some(scene) => Some(scene.ok_or("a scene without its seconds")?),
                None => None,
            },
            out,
        })
    }

    /// How a party gets into the trial of the quest `code`, as a `row` of the list says it.
    fn party(&self, code: &str, row: &[&str; 11]) -> Result<Party, String> {
        let [key, at, texts, says, begins, late, wins, dies, ..] = *row;
        let text = |said: &str| self.key(code, said);
        let texts: Vec<&str> = texts.split(',').collect();
        let &[elsewhere, alone, follows] = &texts[..] else {
            return Err(format!("{} texts of a party", texts.len()));
        };
        let places = parts(at, '/').map(|at| {
            let (at, [reach]) = place(at).ok_or_else(|| format!("no place is {at}"))?;
            Ok((at, reach))
        });
        let places: Vec<_> = places.collect::<Result<_, String>>()?;
        let key = listed(key).map(|key| {
            Ok::<_, String>(Key {
                item: self.item(key)?,
                places,
                elsewhere: text(elsewhere)?,
            })
        });
        let (ten, five) = late.split_once(',').ok_or("it is late only once")?;
        let says: Result<_, String> = says.split('+').map(text).collect();
        Ok(Party {
            key: key.transpose()?,
            alone: text(alone)?,
            follows: text(follows)?,
            says: says?,
            begins: text(begins)?,
            late: [text(ten)?, text(five)?],
            wins: text(wins)?,
            dies: text(dies)?,
        })
    }

    /// The monster in a `column` of the list of trials: its code name, the region and
    /// the place there, and how far from it it comes up at least and at most, with a
    /// space between them. Without the place it comes up beside a character.
    fn foe(&self, column: &str) -> Result<Foe, String> {
        let read = || {
            let (code, at) = column.split_once(' ')?;
            let model = *self.monster(code).ok()?.first()?;
            let beside = || {
                let (least, most) = at.split_once(' ')?;
                Some([least.parse().ok()?, most.parse().ok()?])
            };
            let (place, away) = match beside() {
                Some(away) => (None, away),
                None => place(at).map(|(place, away)| (Some(place), away))?,
            };
            Some(Foe { model, place, away })
        };
        read().ok_or_else(|| format!("no monster comes up as {column}"))
    }

    /// The tools that the list has for the quest `code`, with the numbers of their goals.
    fn tools(&self, code: &str) -> Result<Vec<(u8, Tool)>, String> {
        let rows = self.tools.get(code).into_iter().flatten();
        let tools = rows.map(|row| {
            let [line, item, monsters, places, calls, piece, chance, bad, seconds, texts, captive, says @ ..] =
                *row;
            let (item, others) = item.split_once('+').unwrap_or((item, "-"));
            let takes = parts(others, '+').map(|other| self.item(name_of(other)));
            let mut given = match listed(monsters) {
                Some(_) => Vec::new(),
                None => self.parcel(item)?,
            };
            for other in parts(others, '+').filter(|other| other.contains('=')) {
                given.extend(self.parcel(other)?);
            }
            let (on, slain, places) = match places.split_once(' ') {
                Some((on, reach)) if on.starts_with("MOB_") => (Some((on, reach)), "-", "-"),
                None if places.starts_with("MOB_") => (None, places, "-"),
                _ => (None, "-", places),
            };
            let (slain, killed) = rarity(slain)?;
            let (monsters, rarity) = rarity(monsters)?;
            let models = |codes| {
                let models = parts(codes, '+').map(|code| self.monster(code));
                let models: Result<Vec<_>, String> = models.collect();
                models.map(|models| models.concat())
            };
            let on = on.map(|(on, reach)| Ok::<_, String>((models(on)?, whole(reach)?)));
            let places = parts(places, '/').map(|column| {
                let place = place(column).map(|(place, [reach])| (place, reach));
                place.ok_or_else(|| format!("no place is {column}"))
            });
            let calls = parts(calls, '+').map(|call| {
                let (code, count) = call.split_once('=').unwrap_or((call, "1"));
                Ok((self.monster(code)?[0], whole(count)?))
            });
            let calls: Result<_, String> = calls.collect();
            let mut texts: Vec<&str> = texts.split(',').collect();
            if (5..8).contains(&texts.len()) {
                texts.resize(8, "0");
            }
            let texts: Result<[&str; 8], _> = texts.try_into();
            let texts = texts.map_err(|texts| format!("{} texts of a tool", texts.len()))?;
            let text = |said: &str| (said != "0").then(|| self.key(code, said)).transpose();
            let [elsewhere, enough, failed, no_room, told, found, gained, alone] = texts.map(text);
            let (piece, most) = match piece.split_once('=') {
                Some((piece, most)) => (piece, Some(whole(most)?)),
                None => (piece, None),
            };
            let shared = chance == "all";
            let chance = if shared { "100" } else { chance };
            let (chance, harder) = chance.split_once('-').unwrap_or((chance, "0"));
            let chance = whole(chance)?;
            let (told, rest) = (told?, 100_u8.saturating_sub(chance));
            let bad = listed(bad).map(|bad| {
                let (code, share) = bad.split_once('=').unwrap_or((bad, ""));
                let chance = if share.is_empty() { rest } else { whole(share)? };
                let item = self.item(code)?;
                Ok::<_, String>(Bad { item, chance, told })
            });
            let tool = Tool {
                item: self.item(name_of(item))?,
                takes: takes.collect::<Result<_, _>>()?,
                monsters: models(monsters)?,
                rarity: rarity.or(killed),
                supply: self.supply(code, given, says)?,
                places: places.collect::<Result<_, _>>()?,
                on: on.transpose()?,
                slain: models(slain)?,
                calls: calls?,
                shared,
                piece: self.item(piece)?,
                most,
                captive: listed(captive)
                    .map(|column| self.captive(code, column))
                    .transpose()?,
                chance,
                harder: whole(harder)?,
                bad: bad.transpose()?,
                seconds: whole(seconds)?,
                elsewhere: elsewhere?,
                enough: enough?,
                no_room: no_room?,
                failed: failed?,
                found: found?,
                gained: gained?,
                alone: alone?,
            };
            Ok((whole(line)?, tool))
        });
        tools.collect()
    }

    /// The captive that a `column` of the list of tools has for the quest `code`.
    fn captive(&self, code: &str, column: &str) -> Result<Captive, String> {
        let words: Vec<&str> = column.split(' ').collect();
        let (minutes, texts, guard) = match words[..] {
            [minutes, texts] => (minutes, texts, None),
            [minutes, texts, guard] => (minutes, texts, Some(guard)),
            _ => return Err(format!("no captive is {column}")),
        };
        let texts = texts.split(',').map(|said| self.key(code, said));
        let texts: Result<Vec<String>, String> = texts.collect();
        let texts: Result<[String; 4], _> = texts?.try_into();
        let texts = texts.map_err(|texts| format!("{} texts of a captive", texts.len()))?;
        let [ten, five, over, owner_died] = texts;
        Ok(Captive {
            minutes: whole(minutes)?,
            ten,
            five,
            over,
            owner_died,
            guard: guard.map(|code| self.model(code)).transpose()?,
        })
    }

    /// The traps that the list has for the quest `code`, by the numbers of their goals.
    fn traps(&self, code: &str) -> Result<BTreeMap<u8, Trap>, String> {
        let rows = self.catches.get(code).into_iter().flatten();
        let traps = rows.map(|row| {
            let [line, given, monster, captive, minutes, texts, says @ ..] = *row;
            let texts = texts.split(',').map(|said| self.key(code, said));
            let texts: Result<Vec<String>, String> = texts.collect();
            let texts: Result<[String; 8], _> = texts?.try_into();
            let texts = texts.map_err(|texts| format!("{} texts of a trap", texts.len()))?;
            let [escaped, has_one, other, ten, five, over, died, owner_died] = texts;
            let trap = Trap {
                supply: self.supply(code, self.parcel(given)?, says)?,
                monster: self.monster(monster)?[0],
                captive: self.model(captive)?,
                minutes: whole(minutes)?,
                escaped,
                has_one,
                other,
                ten,
                five,
                over,
                died,
                owner_died,
            };
            Ok((whole(line)?, trap))
        });
        traps.collect()
    }

    /// What the NPC of the quest `code` hands over, the `things`, and what a list has it say
    /// to do so once more, that there is no room for them, and that it did today.
    fn supply(&self, code: &str, things: Vec<Stack>, says: [&str; 3]) -> Result<Supply, String> {
        let say = |column| listed(column).map_or(Ok(Speech::new()), |said| self.speech(code, said));
        let [again, full, tomorrow] = says.map(say);
        let supply = Supply {
            things,
            again: again?,
            full: full?,
            tomorrow: tomorrow?,
        };
        let gives = !supply.things.is_empty() && !supply.again.is_empty();
        if gives && supply.full.is_empty() {
            return Err("nobody says that there is no room for what is given again".to_owned());
        }
        Ok(supply)
    }

    /// Who can take the quest `code`: everybody with the level `from` who did those that lead to
    /// it, which are `before`, unless the list says something else.
    fn taker(&self, code: &str, from: u8, before: &BTreeSet<u32>) -> Result<Taker, String> {
        let mut taker = Taker {
            from,
            country: None,
            suit: None,
            after: before.iter().map(|id| [(*id, 1)].into()).collect(),
            instead: BTreeSet::new(),
            during: None,
            until: BTreeSet::new(),
            holds: Vec::new(),
            reopens: BTreeSet::new(),
            starts_over: BTreeSet::new(),
        };
        let Some([level, country, worn, after]) = self.takers.get(code) else {
            return Ok(taker);
        };
        let number = |column: &str| {
            let number: Result<u8, _> = column.parse();
            number.map_err(|_| format!("who takes it is {column}"))
        };
        taker.from = listed(level).map_or(Ok(from), number)?;
        taker.country = listed(country).map(number).transpose()?;
        taker.suit = listed(worn).map(suit).transpose()?;
        if let Some(after) = listed(after) {
            taker.after.clear();
            for codes in after.split('+') {
                if let Some(closed) = codes.strip_prefix('!') {
                    taker.instead.insert(self.id(closed)?);
                    continue;
                }
                if let Some(running) = codes.strip_prefix('~') {
                    taker.during = Some(self.id(running)?);
                    continue;
                }
                if let Some(later) = codes.strip_prefix('<') {
                    taker.until.insert(self.id(later)?);
                    continue;
                }
                if let Some(again) = codes.strip_prefix('^') {
                    let over = again.strip_prefix('^');
                    let before = self.id(over.unwrap_or(again))?;
                    taker.after.push([(before, 1)].into());
                    taker.reopens.insert(before);
                    if over.is_some() {
                        taker.starts_over.extend([before, self.id(code)?]);
                    }
                    continue;
                }
                if codes.starts_with("ITEM_") {
                    let one = codes.split('/').map(|code| self.item(code));
                    taker.holds.push(one.collect::<Result<_, _>>()?);
                    continue;
                }
                let one = codes.split('/').map(|code| {
                    let (code, times) = code.split_once('=').unwrap_or((code, "1"));
                    Ok((self.id(code)?, number(times)?.into()))
                });
                taker.after.push(one.collect::<Result<_, String>>()?);
            }
        }
        Ok(taker)
    }

    /// The number of the quest with the code name `code`.
    fn id(&self, code: &str) -> Result<u32, String> {
        let mut rows = self.quests.by_id.iter();
        let row = rows.find(|(_, row)| row.codename == code);
        let (id, _) = row.ok_or_else(|| format!("there is no quest {code}"))?;
        Ok(*id)
    }

    /// What a character can answer to who offers it the quest `code`, as the list has it.
    fn answers(&self, code: &str) -> Result<Vec<Answer>, String> {
        let rows = self.answers.get(code).into_iter().flatten();
        let answers = rows.map(|[says, reply, closes]| {
            Ok(Answer {
                says: self.key(code, says)?,
                reply: self.key(code, reply)?,
                closes: self.id(closes)?,
            })
        });
        answers.collect()
    }

    /// How long a character has for the quest `code`, and to how many it is given, as the list has
    /// it.
    fn times(&self, code: &str) -> Result<(Option<Limit>, Option<Places>), String> {
        let Some([minutes, over, spoils, part, places, full]) = self.times.get(code) else {
            return Ok((None, None));
        };
        let limit = |minutes| {
            Ok::<_, String>(Limit {
                minutes: whole(minutes)?,
                over: self.key(code, over)?,
                spoils: listed(spoils).map(|item| self.item(item)).transpose()?,
            })
        };
        let places = |part| {
            Ok::<_, String>(Places {
                hours: hours(part)?,
                most: whole(places)?,
                full: self.speech(code, full)?,
            })
        };
        let limit = listed(minutes).map(limit).transpose()?;
        Ok((limit, listed(part).map(places).transpose()?))
    }

    /// What the NPC of the quest `code` hands over once more to who did it, as the list has it.
    fn refill(&self, code: &str) -> Result<Option<Refill>, String> {
        let Some([things, paid, left, says @ ..]) = self.refills.get(code) else {
            return Ok(None);
        };
        Ok(Some(Refill {
            supply: self.supply(code, self.parcel(things)?, *says)?,
            left: listed(left).map_or(Ok(Speech::new()), |left| self.speech(code, left))?,
            paid: *paid == "x",
        }))
    }

    /// The game that the NPC of the quest `code` plays for it, as the list has it.
    fn bet(&self, code: &str) -> Result<Option<Bet>, String> {
        let Some([drinks, limit, texts, prices]) = self.bets.get(code) else {
            return Ok(None);
        };
        let drinks = parts(drinks, '/').map(|drink| {
            let columns: Vec<&str> = drink.split('=').collect();
            let [item, worth, offered, said] = columns[..] else {
                return Err(format!("no drink is {drink}"));
            };
            Ok(Drink {
                item: self.item(item)?,
                worth: whole(worth)?,
                offered: self.key(code, offered)?,
                said: self.key(code, said)?,
            })
        });
        let numbers: Result<Vec<u32>, String> = limit.split(' ').map(whole).collect();
        let limit = match numbers?[..] {
            [least, most, step] if least <= most && step > 0 => [least, most, step],
            _ => return Err(format!("no limit is {limit}")),
        };
        let texts = texts.split(',').map(|said| self.key(code, said));
        let texts: Result<Vec<String>, String> = texts.collect();
        let texts: Result<[String; 8], _> = texts?.try_into();
        let texts = texts.map_err(|texts| format!("{} texts of a game", texts.len()))?;
        let [first, enough, much, asks, early, won, told, lost] = texts;
        let prices = parts(prices, '/').map(|price| self.price(code, price));
        Ok(Some(Bet {
            drinks: drinks.collect::<Result<_, String>>()?,
            limit,
            first,
            enough,
            much,
            asks,
            early,
            won,
            told,
            lost,
            prices: prices.collect::<Result<_, _>>()?,
        }))
    }

    /// A price in the list of games: the item or how much gold, and the numbers of its texts.
    fn price(&self, code: &str, price: &str) -> Result<Price, String> {
        let (wants, texts) = price.split_once(' ').unwrap_or((price, ""));
        let texts = texts.split(',').map(|said| self.key(code, said));
        let texts: Result<Vec<String>, String> = texts.collect();
        let mut texts = texts?.into_iter();
        let (Some(says), Some(pays), Some(refuses)) = (texts.next(), texts.next(), texts.next())
        else {
            return Err(format!("no price is {price}"));
        };
        Ok(Price {
            wants: match wants.starts_with("ITEM_") {
                true => Wants::Item(self.item(wants)?),
                false => Wants::Gold(whole(wants)?),
            },
            says,
            pays,
            refuses,
            poor: texts.next(),
        })
    }

    /// The items in a `column` of a list, with a `/` between them and a
    /// `=` before how many there are, if it is not one.
    fn parcel(&self, column: &str) -> Result<Vec<Stack>, String> {
        let mut parcel = Vec::new();
        for item in parts(column, '/') {
            let (name, count) = item.split_once('=').unwrap_or((item, "1"));
            let count: u32 = count.parse().map_err(|_| format!("how many is {item}"))?;
            parcel.extend(self.stacks(name, count)?);
        }
        Ok(parcel)
    }

    /// What is `said` of the quest `code` in a list, with the last words the NPC's.
    fn speech(&self, code: &str, said: &str) -> Result<Speech, String> {
        match self.keys(code, said)? {
            speech if speech.len() % 2 == 1 => Ok(speech),
            _ => Err(format!("its NPC does not say {said}")),
        }
    }

    /// What is `said` of the quest `code` in a list: the numbers of its texts, 0 for
    /// "Next", or the whole key of one.
    fn keys(&self, code: &str, said: &str) -> Result<Speech, String> {
        let key = |said| match said {
            "0" => Ok("SN_TALK_COMMON_NEXT".to_owned()),
            said => self.key(code, said),
        };
        said.split('>').map(key).collect()
    }

    /// The key of the text `said` of the quest `code` in a list: its number, or the key
    /// itself.
    fn key(&self, code: &str, said: &str) -> Result<String, String> {
        let number = said.parse();
        let key = number.map_or_else(|_| said.to_owned(), |number| talk_key(code, number));
        let key = Some(key).filter(|key| self.has_text(key));
        key.ok_or_else(|| format!("it has no text {said}"))
    }

    fn has_text(&self, key: &str) -> bool {
        self.texts.get(key).is_some()
    }

    fn goals(
        &self,
        row: &QuestRow,
        after: &BTreeSet<u32>,
        listed: Option<&str>,
        mut tasks: BTreeMap<u8, Task>,
    ) -> Result<Vec<Goal>, String> {
        let contents = self.quests.contents(&row.codename);
        let keys = &contents.ok_or("it has no lines")?.objective_keys;
        let lines: Result<Vec<&str>, String> = keys.iter().map(|key| self.line(key)).collect();
        let mut lines = lines?;
        // Two of them have more lines than their contents name.
        let asked = tasks.keys().last().map_or(0, |line| usize::from(*line));
        let asked = asked.max(listed.map_or(0, |groups| groups.split('/').count()));
        while lines.len() < asked {
            let next = format!("SN_CON_{}_{:02}", row.codename, lines.len() + 1);
            let Some((next, _)) = self.texts.0.get_key_value(&next) else {
                break;
            };
            lines.push(next);
        }
        let hunts: Vec<&str> = (1..)
            .zip(&lines)
            .filter(|(number, _)| !tasks.contains_key(number))
            .map(|(_, line)| *line)
            .collect();
        let mut hunts = self.hunts(row, after, listed, &hunts)?.into_iter();
        let mut goals = Vec::new();
        for (number, line) in (1..).zip(&lines) {
            let goal = match tasks.remove(&number) {
                Some(task) => Goal {
                    line: (*line).to_owned(),
                    first: Vec::new(),
                    count: match task {
                        Task::Tool(_) => self.pieces(line)?,
                        Task::Slay { .. } => self.deaths(line)?,
                        _ => 1,
                    },
                    task,
                },
                None => hunts.next().expect("every other line has a goal"),
            };
            goals.push(goal);
        }
        match tasks.keys().next() {
            Some(line) => Err(format!("it has no line {line}")),
            None => Ok(goals),
        }
    }

    /// The `key` of a line as the texts have it: some of them lack its number `_01`.
    fn line<'k>(&self, key: &'k str) -> Result<&'k str, String> {
        let bare = key.strip_suffix("_01").unwrap_or(key);
        let mut keys = [key, bare].into_iter();
        let line = keys.find(|key| self.has_text(key));
        line.ok_or_else(|| format!("no text for {key}"))
    }

    /// How many pieces or kills the `line` asks for: one if it has no number, as "Collect manho's
    /// wedding ring".
    fn pieces(&self, line: &str) -> Result<u32, String> {
        let text = self.text(Some(line))?;
        let one = !text.contains(|c: char| c.is_ascii_digit());
        let count = if one { Some(1) } else { count(text) };
        count.ok_or_else(|| format!("{line} says more than one number"))
    }

    /// How many characters have to die for the `line`: the first number in "Executing 20
    /// Thieves at Level 105 and Higher (%d)".
    fn deaths(&self, line: &str) -> Result<u32, String> {
        let count = numbers(self.text(Some(line))?).next();
        count.ok_or_else(|| format!("{line} says no number"))
    }

    /// The goals with these `lines`, which ask for kills or for what monsters drop.
    fn hunts(
        &self,
        row: &QuestRow,
        after: &BTreeSet<u32>,
        listed: Option<&str>,
        lines: &[&str],
    ) -> Result<Vec<Goal>, String> {
        let Some(first) = lines.first() else {
            return Ok(Vec::new());
        };
        // Only the line of a hunt says so. Any other asks for items, for those of
        // the quest before it where the quest has none of its own.
        let hunt = self.text(Some(*first))?.starts_with("Hunt");
        let mut items = self.items(&row.codename);
        if hunt {
            items.clear();
        } else if items.is_empty() {
            let before = after.iter().filter_map(|id| self.quests.quest(*id));
            items = before
                .flat_map(|quest| self.items(&quest.codename))
                .collect();
        }
        let mut rarities = Vec::new();
        let mut drops = Vec::new();
        let monsters: Result<Vec<_>, _> = match listed {
            Some(groups) => {
                let groups = groups.split('/').map(|group| {
                    let (group, drop) = match group.split_once('>') {
                        Some((group, item)) => (group, Some(self.item(item)?)),
                        None => (group, None),
                    };
                    drops.push(drop);
                    let (codes, rarity) = rarity(group)?;
                    rarities.push(rarity);
                    let monsters: Result<Vec<_>, _> =
                        parts(codes, '+').map(|code| self.monster(code)).collect();
                    Ok(monsters?.concat())
                });
                groups.collect()
            }
            None => {
                let named = self.hunted(row)?;
                let named = named.ok_or("its description names no monster")?;
                let names = named.split(['/', ',']);
                names.map(|name| self.monsters(name)).collect()
            }
        };
        let mut monsters = monsters?;
        // One line counts every monster. Of several each has its own, or one
        // monster drops what they ask for.
        if lines.len() == 1 {
            monsters = vec![monsters.concat()];
        } else if monsters.len() == 1 && !hunt {
            monsters = vec![monsters.concat(); lines.len()];
        }
        if lines.len() != monsters.len() {
            let (lines, monsters) = (lines.len(), monsters.len());
            return Err(format!("it has {lines} lines for {monsters} monsters"));
        }
        let mut goals = Vec::new();
        for (at, (&line, monsters)) in lines.iter().zip(monsters).enumerate() {
            let own = line.strip_prefix("SN_CON_").and_then(|line| {
                let own = number(line.strip_prefix(row.codename.as_str())?);
                items.iter().find(|(of, _)| own == Some(*of))
            });
            let drop = match lines.len() {
                1 => drops.iter().flatten().next(),
                _ => drops.get(at).and_then(Option::as_ref),
            };
            let own = own.or(items.get(at)).map(|(_, item)| item);
            let item = drop.or(own).copied();
            if !hunt && item.is_none() {
                return Err(format!("nothing drops for {line}"));
            }
            let rarity = rarities.get(at).copied().flatten();
            goals.push(Goal {
                line: line.to_owned(),
                first: Vec::new(),
                task: match item {
                    Some(item) => Task::Gather { monsters, item },
                    None => Task::Hunt { monsters, rarity },
                },
                count: self.pieces(line)?,
            });
        }
        Ok(goals)
    }

    /// The kills that the quest of `row` asks for, if its description names members of the
    /// guilds of the jobs instead of monsters: "Trader and Hunter Union Members at Level 105
    /// and Higher".
    fn kills(&self, row: &QuestRow) -> Result<Option<Task>, String> {
        let named = self.hunted(row)?;
        let foes = named.and_then(|named| named.split_once(" Union Members at Level "));
        let Some((guilds, level)) = foes else {
            return Ok(None);
        };
        let jobs = guilds.split(" and ").map(|name| job(&name.to_lowercase()));
        let level = count(level).and_then(|level| level.try_into().ok());
        Ok(Some(Task::Slay {
            jobs: jobs.collect::<Result<_, _>>()?,
            level: level.ok_or("its description names no level")?,
        }))
    }

    /// The theme of the collection book that a quest with the lines `keys` asks for, if it does:
    /// "Complete the Burning Abyss collection" is what the book calls "Flame Mountain - The
    /// Burning Abyss".
    fn collection(&self, keys: &[String]) -> Result<Option<Task>, String> {
        let [key] = keys else {
            return Ok(None);
        };
        let line = self.text(Some(self.line(key)?))?;
        let name = line.strip_prefix("Complete the ");
        let Some(name) = name.and_then(|name| name.strip_suffix(" collection")) else {
            return Ok(None);
        };
        let called = |theme: &&CollectionTheme| {
            let title = self.text(Some(&theme.name_key));
            title.is_ok_and(|title| title.ends_with(name))
        };
        let theme = self.themes.iter().find(called);
        let theme = theme.ok_or_else(|| format!("no collection is called {name:?}"))?;
        Ok(Some(Task::Collection(theme.index)))
    }

    /// The monsters that the description of the quest of `row` names, if it names some.
    fn hunted(&self, row: &QuestRow) -> Result<Option<&str>, String> {
        let described = self.text(row.description_key.as_deref())?;
        let named = described.split_once("• Monster</font></strong><br>");
        let named = named.and_then(|(_, rest)| rest.split("<br>").next());
        Ok(named.filter(|named| !["None", "N/A"].contains(&named.trim())))
    }

    /// What an NPC hands over or monsters drop for the quest `code`, by numbers. The
    /// items go by its code name, with the number of their line where there are
    /// several.
    fn items(&self, code: &str) -> Vec<(u8, u32)> {
        let code = spelled(code);
        let numbered = |(id, row): (&i32, &ItemDataRow)| {
            let rest = row.code_name().strip_prefix("ITEM_")?;
            let rest = rest.strip_prefix(code.as_str())?;
            let number = if rest.is_empty() { 0 } else { number(rest)? };
            let dropped = row.is_quest_item();
            dropped.then_some((number, u32::try_from(*id).ok()?))
        };
        let mut items: Vec<_> = self.items.0.iter().filter_map(numbered).collect();
        items.sort_unstable();
        items
    }

    /// [`Quest::texts`] of the quest `code`, from the list or by how many there are:
    /// of a hunt, or of the `way` to the NPC that pays. The first may have the number
    /// 2, and the fifth of seven is for the full bag. An NPC that hands nothing over
    /// has no text for that. The list has 10 of them, or 13 with the last three that only
    /// some quests have ([`widen`]).
    fn talk(
        &self,
        code: &str,
        listed: Option<&str>,
        way: Option<&Visit>,
    ) -> Result<[Speech; 14], String> {
        if let Some(listed) = listed {
            let said = |(at, said): (usize, &str)| match said {
                "0" => Ok(Speech::new()),
                said if at == Text::Reward as usize => self.keys(code, said),
                said => self.speech(code, said),
            };
            let texts = listed.split(',').enumerate().map(said);
            let texts: Result<Vec<Speech>, String> = texts.collect();
            return widen(texts?).ok_or_else(|| format!("the list has {listed} for its texts"));
        }
        let there: Vec<u8> = (1..=9)
            .filter(|number| self.has_text(&talk_key(code, *number)))
            .collect();
        let empty_handed = way.map(|visit| visit.takes.is_empty());
        let texts = match (empty_handed, &there[..]) {
            (None, &[offer, taken, denied, running, paid, done]) => {
                Some([offer, offer, taken, denied, running, 0, paid, done, 0, 0])
            }
            (None, &[offer, taken, denied, running, full, paid, done]) => {
                Some([offer, offer, taken, denied, running, full, paid, done, 0, 0])
            }
            (Some(true), &[offer, taken, denied, running, paid]) => {
                Some([offer, offer, taken, denied, running, 0, paid, 0, 0, 0])
            }
            (Some(true), &[offer, taken, denied, running, paid, sent]) => {
                Some([offer, offer, taken, denied, running, 0, paid, 0, sent, 0])
            }
            (Some(false), &[offer, taken, denied, running, full, paid]) => {
                Some([offer, offer, taken, denied, running, full, paid, 0, 0, 0])
            }
            (Some(false), &[offer, taken, denied, running, full, paid, sent]) => {
                Some([offer, offer, taken, denied, running, full, paid, 0, sent, 0])
            }
            _ => None,
        };
        let one = |number| match number {
            0 => Speech::new(),
            number => vec![talk_key(code, number)],
        };
        let texts = texts.map(|texts| texts.map(one));
        let texts = texts.and_then(|texts| widen(texts.to_vec()));
        texts.ok_or_else(|| format!("its NPC has the texts {there:?}"))
    }

    /// [`Quest::share`] of the quest `code` with these `texts`, from the list, or for a party where
    /// its NPC has words for who is alone.
    fn share(&self, code: &str, texts: &[Speech; 14]) -> Result<Share, String> {
        match self.shares.get(code) {
            Some(&"near") => Ok(Share::Near),
            Some(&"party") => Ok(Share::Party),
            Some(other) => Err(format!("nobody hunts for it {other}")),
            None if texts[Text::Alone as usize].is_empty() => Ok(Share::InTurn),
            None => Ok(Share::Party),
        }
    }

    fn text(&self, key: Option<&str>) -> Result<&str, String> {
        let text = key.and_then(|key| self.texts.get(key));
        text.ok_or_else(|| format!("no text for {}", key.unwrap_or("xxx")))
    }

    /// How monsters drop what the quest `code` asks for, as far as the list has it.
    fn drops(&self, code: &str) -> Result<Drops, String> {
        let [chances, several] = self.drops.get(code).copied().unwrap_or(["-"; 2]);
        let mut drops = Drops {
            several: listed(several).is_some(),
            ..Default::default()
        };
        for drop in parts(chances, '+') {
            let Some((code, chance)) = drop.split_once('=') else {
                drops.others = Some(whole(drop)?);
                continue;
            };
            let (monsters, chance) = (self.monster(code)?, whole(chance)?);
            let chances = monsters.into_iter().map(|monster| (monster, chance));
            drops.chances.extend(chances);
        }
        Ok(drops)
    }

    /// The monster with the code name `code`.
    fn monster(&self, code: &str) -> Result<Vec<u32>, String> {
        let monsters = self.models(|row| row.is_monster() && row.code_name() == code);
        let found = Some(monsters).filter(|monsters| !monsters.is_empty());
        found.ok_or_else(|| format!("there is no monster {code}"))
    }

    /// The monsters that go by `name`, or all that stand in the shrines. Those of an event
    /// have the names of others and do not count.
    fn monsters(&self, name: &str) -> Result<Vec<u32>, String> {
        let monsters = match name {
            "All Monsters in the Shrine" => {
                let nests = self.nests.iter();
                let there = nests.filter(|nest| SHRINES.contains(&nest.position.region));
                let there: BTreeSet<u32> = there.map(|nest| nest.ref_id).collect();
                let mut monsters = self.models(CharacterDataRow::is_monster);
                monsters.retain(|monster| there.contains(monster));
                monsters
            }
            _ => self.models(|row| {
                row.is_monster()
                    && !row.code_name().starts_with("MOB_EV")
                    && self.name(row).is_some_and(|own| means(name, own))
            }),
        };
        if monsters.is_empty() {
            return Err(format!("no monster is called {name:?}"));
        }
        Ok(monsters)
    }

    /// The NPC that gives the quest of `row`: the one of the list, else the one that
    /// has its code name, else the one whose name is in its text.
    fn giver(&self, row: &QuestRow, listed: Option<&str>) -> Result<u32, String> {
        if let Some(code) = listed {
            return self.model(code);
        }
        let quest = row.codename.as_str();
        let own = quest.rsplit_once('_').map_or(quest, |(npc, _)| npc);
        let own = own.replacen("QNO", "NPC", 1);
        let npcs = self.models(|row| *row.code_name() == own);
        if let [npc] = npcs[..] {
            return Ok(npc);
        }
        self.named(self.text(row.giver_key.as_deref())?, None)
    }

    /// The NPC that the description of the quest of `row` names besides the one that
    /// gives it, `giver`.
    fn other(&self, row: &QuestRow, giver: u32) -> Result<u32, String> {
        let described = self.text(row.description_key.as_deref())?;
        let named = described.split_once("• NPC</font></strong><br>");
        let named = named.and_then(|(_, rest)| rest.split("<br><br>").next());
        self.named(named.ok_or("its description names no NPC")?, Some(giver))
    }

    /// The NPC or the captive with the code name `code`.
    fn model(&self, code: &str) -> Result<u32, String> {
        match self.models(|row| row.code_name() == code)[..] {
            [model] => Ok(model),
            _ => Err(format!("there is no {code}")),
        }
    }

    /// The one NPC whose name is in `text`, but for the one that is known.
    fn named(&self, text: &str, known: Option<u32>) -> Result<u32, String> {
        let mut npcs = self.models(|row| {
            matches!(row.type_ids(), Some((1, 2, 2, _)))
                && self.name(row).is_some_and(|name| text.contains(name))
        });
        npcs.retain(|npc| Some(*npc) != known);
        match npcs[..] {
            [npc] => Ok(npc),
            _ => Err(format!("{} NPCs for {text:?}", npcs.len())),
        }
    }

    fn name(&self, row: &CharacterDataRow) -> Option<&str> {
        self.texts.get(row.name_key()?)
    }

    fn models(&self, wanted: impl Fn(&CharacterDataRow) -> bool) -> Vec<u32> {
        let rows = self.characters.0.iter().filter(|(_, row)| wanted(row));
        let ids = rows.filter_map(|(id, _)| u32::try_from(*id).ok());
        let mut models: Vec<u32> = ids.collect();
        models.sort_unstable();
        models
    }
}

/// The texts of a quest, which are the usual 10, or those and the 3 that only some have, in the
/// order of [`Text`]. None is [`Text::Today`].
fn widen(mut texts: Vec<Speech>) -> Option<[Speech; 14]> {
    if ![10, 13].contains(&texts.len()) {
        return None;
    }
    texts.resize(14, Speech::new());
    texts.try_into().ok()
}

/// The key of the text `number` of the quest `code`.
fn talk_key(code: &str, number: u8) -> String {
    format!("SN_TALK_{}_{number:02}", spelled(code))
}

/// How the texts and the items of the quest `code` spell its name: that of one NPC in
/// another way than the quests that it gives.
fn spelled(code: &str) -> String {
    code.replace("BAEKRYOUNG", "BAEKRYEONG")
}

/// The number at the end of a code name, of which it is the `rest`.
fn number(rest: &str) -> Option<u8> {
    rest.strip_prefix('_')?.parse().ok()
}

/// Whether `text` calls a monster by its `name`, be it in the plural. Only
/// letters and numbers count: a "Sand Worm" is a Sandworm.
pub(super) fn means(text: &str, name: &str) -> bool {
    let bare = |s: &str| -> String {
        let letters = s.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let (text, name) = (bare(text), bare(name));
    let wolves = name.strip_suffix('f').map(|stem| format!("{stem}ves"));
    text == name || text == format!("{name}s") || Some(text) == wolves
}

/// How often a quest can be done, if the text says it: "Available Once",
/// "Available 3 Times", "1 time only", or "Can be repeat" for 0, whatever comes
/// behind a full stop. One with "Repetition available" can be taken again until it is
/// done [F OpenVSRO, e404152d5]. The client is told in four bits.
pub(super) fn times(text: &str) -> Option<u8> {
    match text.split('.').next()? {
        "Can be repeat" => Some(0),
        "Available Once" | "Available once" | "1 time only" | "Repetition available" => Some(1),
        "Available twice" => Some(2),
        often => {
            let often = count(often.strip_prefix("Available ")?)?;
            often.try_into().ok().filter(|times| *times < 16)
        }
    }
}

/// What the list has for a group of monsters: their code names and, after a `=`, the
/// rarity that they must have.
fn rarity(listed: &str) -> Result<(&str, Option<u8>), String> {
    let Some((codes, rarity)) = listed.split_once('=') else {
        return Ok((listed, None));
    };
    match rarity {
        "normal" => Ok((codes, Some(0))),
        "champion" => Ok((codes, Some(1))),
        "giant" => Ok((codes, Some(4))),
        _ => Err(format!("no monster is {rarity}")),
    }
}

/// What one has to wear by a `column` of a list: the suit of a job, or after a `!` anything but
/// that.
fn suit(column: &str) -> Result<Suit, String> {
    match column.strip_prefix('!') {
        Some(name) => job(name).map(Suit::NotOf),
        None => job(column).map(Suit::Of),
    }
}

/// The part of the day that a list calls `name`.
fn hours(name: &str) -> Result<Hours, String> {
    match name {
        "day" => Ok(Hours::Day),
        "night" => Ok(Hours::Night),
        _ => Err(format!("there is no part of the day {name}")),
    }
}

/// The job that a list calls `name`.
fn job(name: &str) -> Result<Job, String> {
    match name {
        "trader" => Ok(Job::Trader),
        "thief" => Ok(Job::Thief),
        "hunter" => Ok(Job::Hunter),
        _ => Err(format!("there is no job {name}")),
    }
}

/// What the row of a `reward` has for a shrine.
fn shrine_points(reward: &QuestRewardRow) -> Result<Option<(Shrine, u32)>, String> {
    let shrine = match reward.shrine.as_str() {
        "xxx" => return Ok(None),
        "TEMPLE_ANUBIS" => Shrine::Anubis,
        "TEMPLE_HAROERIS" => Shrine::Haroeris,
        shrine => return Err(format!("it gives points for {shrine}")),
    };
    Ok(Some((shrine, reward.shrine_points)))
}

/// How many a line asks for: the one number in "Hunt 14 Weasel (%d)".
fn count(line: &str) -> Option<u32> {
    let mut numbers = numbers(line);
    let count = numbers.next()?;
    numbers.next().is_none().then_some(count)
}

/// The numbers in `text`.
fn numbers(text: &str) -> impl Iterator<Item = u32> + '_ {
    let numbers = text.split(|c: char| !c.is_ascii_digit());
    numbers.filter_map(|digits| digits.parse().ok())
}
