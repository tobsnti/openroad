//! The quests the server gives, read from the texts of the user's own client.
//! No table of the client names the monsters of a quest or the NPCs that give it,
//! take something for it or pay for it; the original server has them in scripts.
//! The texts name them: the line of the journal says how many, the description
//! which monsters and NPCs, and a text of its own who gives it. NPCs and items may
//! also go by the quest's code name. Which quests there are stands in
//! `server/data/quests.tsv`, and where some of them send the character in
//! `server/data/quest_visits.tsv`, with the names and numbers that the texts have
//! wrong or do not say.

mod read;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeSet;

pub(crate) use read::read;

/// The files the quests are read from: the quests, their lines, their rewards,
/// the items among these, and the texts with the lines, what the NPCs say, the
/// descriptions and the names.
pub const QUEST_FILES: [&str; 8] = [
    "questdata.txt",
    "questcontentsdata.txt",
    "refqusetreward.txt",
    "refquestrewarditems.txt",
    "textquest_speech&name.txt",
    "textquest_queststring.txt",
    "textquest_otherstring.txt",
    "textdata_object.txt",
];

/// The quests that are given. Each asks for kills, for what monsters drop or for a
/// way to other NPCs, pays in gold, experience, skill points and items, none of them
/// to choose from, and follows only quests that are given, too: the user's files say
/// so of every one.
pub const LIST: &str = include_str!("../data/quests.tsv");

/// Where some of them send the character, if their texts do not say all of it.
pub const VISITS: &str = include_str!("../data/quest_visits.tsv");

/// A quest that asks for kills, for what monsters drop or for a way to other NPCs,
/// and gives gold, experience, skill points and items.
#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    pub id: u32,
    /// Its code name, which the keys of its texts are made of.
    pub code: String,
    /// The level it is given from.
    pub level: u8,
    /// How often a character can do it, 0 for as often as it likes.
    pub times: u8,
    /// Whether a character that gives it up cannot take it again.
    pub once: bool,
    /// The quests that a character has to do before it.
    pub after: BTreeSet<u32>,
    /// The NPC that gives it.
    pub npc: u32,
    /// The NPC that takes it back and pays for it: the same, or the one that the
    /// character is sent to.
    pub payer: u32,
    /// What its NPCs say, and what the player reads of it, in the order of [`Text`].
    pub texts: [Speech; 10],
    pub goals: Vec<Goal>,
    pub gold: u64,
    pub exp: u32,
    pub skill_exp: u32,
    pub skill_points: u32,
    /// The items it gives, by the slots of the bag they take.
    pub items: Vec<Stack>,
}

/// An item and how many pieces of it are in a slot.
pub type Stack = (u32, u16);

/// What an NPC says until it has said all, by the numbers of the texts: its words,
/// what the character answers (0 for "Next"), its next words and so on. With its
/// last words the character can do what there is to do. Empty where there is no text.
pub type Speech = Vec<u8>;

/// What is said of a quest, in the order of [`Quest::texts`].
#[derive(Clone, Copy)]
pub enum Text {
    /// That there is this quest.
    Offer,
    /// The same to one who has done it.
    Again,
    Taken,
    Denied,
    /// That it is not done yet.
    Running,
    /// That the bag is too full for what the NPC gives.
    NoRoom,
    /// That it is paid.
    Reward,
    /// What the player reads when everything is done and it can go to be paid.
    Done,
    /// What the player reads when it has taken the quest.
    Sent,
    /// That nobody can do it alone. Where this is said a hunt is only given to who is in a
    /// party that shares its EXP and its items, and what is no hunt is only paid then.
    Alone,
}

/// A line of a quest.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    /// The key of its text in the journal.
    pub line: String,
    pub task: Task,
    /// How many kills or pieces it takes. One visit is enough.
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// Kills of any of these monsters.
    Hunt {
        monsters: Vec<u32>,
        /// The rarity they must have, 0 for an ordinary one, if only those count.
        rarity: Option<u8>,
    },
    /// Pieces of an item that any of these monsters drops.
    Gather {
        monsters: Vec<u32>,
        item: u32,
    },
    Visit(Visit),
}

/// The way to an NPC that has something to say, takes something from the character or
/// gives it something. The last one can be the one that pays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visit {
    pub npc: u32,
    pub takes: Vec<Stack>,
    pub gives: Vec<Stack>,
    /// What it says. The one that pays says [`Text::Reward`] instead.
    pub says: Speech,
    /// The same to one who was with all the others. If this is not empty, only that one
    /// is given something.
    pub last: Speech,
    /// The same to one who was there before.
    pub again: Speech,
    /// That the bag is too full for what it gives.
    pub no_room: Speech,
    /// What the player reads when it was there, but was not everywhere yet, or was paid
    /// there.
    pub told: Speech,
}

impl Goal {
    /// What monsters drop for it.
    pub fn item(&self) -> Option<u32> {
        match self.task {
            Task::Gather { item, .. } => Some(item),
            _ => None,
        }
    }

    pub fn visit(&self) -> Option<&Visit> {
        match &self.task {
            Task::Visit(visit) => Some(visit),
            _ => None,
        }
    }
}

impl Quest {
    /// What is said of it, by the numbers of the texts.
    pub fn text(&self, text: Text) -> &Speech {
        &self.texts[text as usize]
    }

    /// Whether it asks for anything else than a way.
    pub fn is_hunt(&self) -> bool {
        self.goals.iter().any(|goal| goal.visit().is_none())
    }

    /// Whether it gives anything at all.
    pub fn pays(&self) -> bool {
        let value = [self.exp, self.skill_exp, self.skill_points];
        self.gold > 0 || value.iter().any(|value| *value > 0) || !self.items.is_empty()
    }

    /// The NPCs that the character is sent to.
    pub fn visits(&self) -> impl Iterator<Item = &Visit> {
        self.goals.iter().filter_map(Goal::visit)
    }

    /// Whether the NPC `model` has to do with it.
    pub fn concerns(&self, model: u32) -> bool {
        let mut visits = self.visits();
        [self.npc, self.payer].contains(&model) || visits.any(|visit| visit.npc == model)
    }

    /// What its NPC hands over with it: whatever another one takes and none gives.
    pub fn parcel(&self) -> Vec<Stack> {
        let given = |item: u32| self.visits().any(|visit| held(&visit.gives, item));
        let takes = self.visits().flat_map(|visit| &visit.takes);
        takes.filter(|(item, _)| !given(*item)).copied().collect()
    }

    /// Whether `item` is there for this quest alone, until it is over.
    pub fn owns(&self, item: u32) -> bool {
        let gathered = self.goals.iter().any(|goal| goal.item() == Some(item));
        let mut visits = self.visits();
        gathered || visits.any(|visit| held(&visit.takes, item) || held(&visit.gives, item))
    }
}

/// The key of the text `number` of the quest `code`.
pub fn talk_key(code: &str, number: u8) -> String {
    format!("SN_TALK_{}_{number:02}", spelled(code))
}

/// How the texts and the items of the quest `code` spell its name: that of one NPC in
/// another way than the quests that it gives.
fn spelled(code: &str) -> String {
    code.replace("BAEKRYOUNG", "BAEKRYEONG")
}

/// Whether `item` is among the `stacks`.
fn held(stacks: &[Stack], item: u32) -> bool {
    stacks.iter().any(|(held, _)| *held == item)
}
