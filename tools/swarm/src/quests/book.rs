//! What quests there are, as the server's admin socket has them (`quests`): no packet tells who
//! gives a quest, who can take it and what it asks for.
//!
//! Idea: quests that come after one another are played by one bot in that order, a [`Chain`]. Where
//! a character can only do one of two things, there is a chain for each.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use packets::agent::character_data::{ItemClass, ItemClassResolver};
use serde::Deserialize;

/// An item and how many pieces of it.
pub type Stack = (u32, u16);

#[derive(Deserialize)]
pub struct Book {
    pub quests: Vec<Quest>,
    /// The last type numbers of the items that quests give, none for a piece of equipment.
    items: HashMap<u32, Option<[u32; 3]>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Quest {
    pub id: u32,
    pub code: String,
    /// The level that it takes.
    pub from: u8,
    /// Whose it is, if not everybody's: 0 for China, 1 for Europe.
    pub country: Option<u8>,
    /// The suit of a job that it takes, or that nobody may wear for it.
    pub suit: Option<Suit>,
    /// How often a character can do it, 0 for as often as it likes.
    pub times: u32,
    /// One of each of these has to be done, so often.
    pub after: Vec<BTreeMap<u32, u32>>,
    /// These have to be closed to the character.
    pub instead: BTreeSet<u32>,
    /// Who gives it up cannot take it again.
    pub once: bool,
    /// It takes a party that shares its EXP and its items.
    pub party: bool,
    pub daily: bool,
    /// Its NPC gives it only by day or by night, and only to a few.
    pub timed: bool,
    pub npc: u32,
    pub payer: u32,
    /// What there is to answer besides yes and no, each with the quest that this closes.
    pub answers: Vec<(String, u32)>,
    /// What the NPC hands over with it.
    pub parcel: Vec<Stack>,
    pub goals: Vec<Goal>,
    pub gold: u64,
    pub exp: u64,
    pub skill_points: u32,
    pub items: Vec<Stack>,
    pub choice: Vec<Stack>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suit {
    Of(u8),
    NotOf(u8),
}

#[derive(Clone, Debug, Deserialize)]
pub struct Goal {
    /// The key of its text in the journal.
    pub line: String,
    pub count: u32,
    pub task: Task,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    Hunt {
        monsters: Vec<u32>,
        rarity: Option<u8>,
    },
    Gather {
        monsters: Vec<u32>,
        item: u32,
    },
    Slay {},
    Visit {
        npc: u32,
    },
    Trial {},
    Tool {},
    Catch {},
    Collection {},
}

/// What a character has done, by which NPCs give it quests.
#[derive(Clone, Debug, Default)]
pub struct Taker {
    pub level: u8,
    pub country: u8,
    /// How often it did each quest.
    pub done: BTreeMap<u32, u32>,
    /// The quests that are closed to it.
    pub closed: BTreeSet<u32>,
}

/// A quest of a [`Chain`], by its place in the book, and which of its [`Quest::answers`] the bot
/// gives, none for the usual yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub quest: usize,
    pub answer: Option<usize>,
}

/// What one bot plays, one after the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain(pub Vec<Link>);

impl ItemClassResolver for Book {
    /// Whatever else a bot has is equipment that it got from the world file.
    fn item_class(&self, item: u32) -> ItemClass {
        match self.items.get(&item) {
            Some(Some([3, tid3, tid4])) => ItemClass::Expendable {
                tid3: *tid3,
                tid4: *tid4,
            },
            Some(Some([_, tid3, tid4])) => ItemClass::Container {
                tid3: *tid3,
                tid4: *tid4,
            },
            _ => ItemClass::Equipment,
        }
    }
}

impl Quest {
    /// Whether its NPC gives it to `who`, once that has the level for it.
    pub fn is_next(&self, who: &Taker) -> bool {
        let times = |id| who.done.get(&id).copied().unwrap_or(0);
        let left = self.times == 0 || times(self.id) < self.times;
        let done = |(id, often): (&u32, &u32)| times(*id) >= *often;
        let next = self.after.iter().all(|one| one.iter().any(done));
        let instead = self.instead.is_subset(&who.closed);
        let open = left && next && instead && !who.closed.contains(&self.id);
        open && self.is_for(who.country) && !matches!(self.suit, Some(Suit::Of(_)))
    }

    /// Whether its NPC gives it to `who`.
    pub fn is_open(&self, who: &Taker) -> bool {
        self.is_next(who) && who.level >= self.from
    }

    fn is_for(&self, country: u8) -> bool {
        self.country.is_none_or(|own| own == country)
    }

    /// The quests that it has to do with.
    fn ties(&self) -> impl Iterator<Item = u32> + '_ {
        let after = self.after.iter().flat_map(BTreeMap::keys);
        let closes = self.answers.iter().map(|(_, closes)| *closes);
        after.chain(&self.instead).copied().chain(closes)
    }
}

impl Book {
    pub fn quest(&self, id: u32) -> Option<&Quest> {
        self.quests.iter().find(|quest| quest.id == id)
    }

    /// What the bots of a country play. Quests that are for everybody and have nothing to do with
    /// those of a country go to one of the two.
    pub fn chains(&self, country: u8) -> Vec<Chain> {
        let mut chains = Vec::new();
        for group in self.groups() {
            let mut own = group.iter().filter_map(|&at| self.quests[at].country);
            let own = match own.next() {
                None => self.quests[group[0]].id % 2 == u32::from(country),
                first => first.into_iter().chain(own).any(|of| of == country),
            };
            if own {
                let ways = self.ways(&group).into_iter();
                chains.extend(ways.map(|closed| self.chain(&group, country, closed)));
            }
        }
        chains.retain(|chain| !chain.0.is_empty());
        chains
    }

    /// The quests that have to do with each other, by their places.
    fn groups(&self) -> Vec<Vec<usize>> {
        let places = (0..).zip(&self.quests).map(|(at, quest)| (quest.id, at));
        let places: HashMap<u32, usize> = places.collect();
        let mut group: Vec<usize> = (0..self.quests.len()).collect();
        for (at, quest) in self.quests.iter().enumerate() {
            for other in quest.ties().filter_map(|id| places.get(&id)) {
                let (from, to) = (group[at], group[*other]);
                let all = group.iter_mut().filter(|own| **own == from);
                all.for_each(|own| *own = to);
            }
        }
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for (at, own) in group.into_iter().enumerate() {
            groups.entry(own).or_default().push(at);
        }
        groups.into_values().collect()
    }

    /// The quests that a character can close to itself in a group, each a way through it. Where it
    /// need not close any, that is a way, too.
    fn ways(&self, group: &[usize]) -> Vec<Option<u32>> {
        let quests = group.iter().map(|&at| &self.quests[at]);
        let answers = quests.flat_map(|quest| {
            let answers = quest.answers.iter();
            answers.map(|(_, closes)| (quest.id == *closes, *closes))
        });
        let answers: Vec<(bool, u32)> = answers.collect();
        let free = answers.iter().all(|(refuses, _)| *refuses);
        let ways = answers.iter().map(|(_, closes)| Some(*closes));
        free.then_some(None).into_iter().chain(ways).collect()
    }

    /// The quests of the `group` that one character can do, in an order in which it can, each as
    /// often as those after it need.
    fn chain(&self, group: &[usize], country: u8, closed: Option<u32>) -> Chain {
        let mut who = Taker {
            level: u8::MAX,
            country,
            ..Taker::default()
        };
        let mut left = group.to_vec();
        left.sort_by_key(|&at| (self.quests[at].from, self.quests[at].id));
        let mut chain = Vec::new();
        while let Some(next) = left.iter().position(|&at| self.quests[at].is_next(&who)) {
            let quest = left.remove(next);
            let Quest { id, answers, .. } = &self.quests[quest];
            let mut answers = answers.iter();
            let answer = answers.position(|(_, closes)| Some(*closes) == closed);
            let refuses = closed == Some(*id);
            let often = if refuses { 1 } else { self.often(group, *id) };
            chain.extend((0..often).map(|_| Link { quest, answer }));
            who.closed.extend(closed.filter(|_| answer.is_some()));
            if !refuses {
                who.done.insert(*id, often);
            }
        }
        Chain(chain)
    }

    /// How often somebody has to do the quest `id` for all others of its `group`.
    fn often(&self, group: &[usize], id: u32) -> u32 {
        let after = group.iter().flat_map(|&at| &self.quests[at].after);
        let often = after.filter_map(|one| one.get(&id).copied());
        often.max().unwrap_or(1)
    }

    /// The quests that nobody can come to, for what they come after no character can have done.
    pub fn lost(&self) -> impl Iterator<Item = &Quest> {
        let chains = [0, 1].into_iter().flat_map(|country| self.chains(country));
        let links = chains.flat_map(|chain| chain.0);
        let played: BTreeSet<usize> = links.map(|link| link.quest).collect();
        let quests = self.quests.iter().enumerate();
        quests.filter_map(move |(at, quest)| (!played.contains(&at)).then_some(quest))
    }
}
