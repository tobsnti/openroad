//! The quests the server gives, read from the texts of the user's own client.
//! No table of the client names the monsters of a quest or the NPCs that give it,
//! take something for it or pay for it; the original server has them in scripts.
//! The texts name them: the line of the journal says how many, the description
//! which monsters and NPCs, and a text of its own who gives it. NPCs and items may
//! also go by the quest's code name. Which quests there are, and what the texts have
//! wrong or do not say, stands in lists of our own ([`LISTS`]).

mod read;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::job::Job;

use crate::blue::BlueValues;
use crate::gameworld::Shrine;
use crate::store::Position;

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

/// The quests that are given; where some of them send the character, if their texts do
/// not say all of it; the trials of some; who can take those that are not for everybody
/// with their level, or not right after those before them; the tools of some; and what
/// others have the character catch. Each asks for kills, for what monsters drop or a tool gives,
/// for a way to other NPCs, for a trial, for a monster alive or for a collection, pays in gold,
/// experience, skill points, points for a shrine and items, and follows only quests
/// that are given, too: the user's files say so of every one. The last lists say how often
/// monsters drop something, what a character can answer to an offer besides yes and no, what
/// is given only for a time or only to a few, what an NPC hands over again after a quest, and
/// which quests lead the character step by step.
pub const LISTS: Lists = Lists {
    quests: include_str!("../data/quests.tsv"),
    visits: include_str!("../data/quest_visits.tsv"),
    trials: include_str!("../data/quest_trials.tsv"),
    takers: include_str!("../data/quest_takers.tsv"),
    tools: include_str!("../data/quest_tools.tsv"),
    catches: include_str!("../data/quest_catches.tsv"),
    drops: include_str!("../data/quest_drops.tsv"),
    answers: include_str!("../data/quest_answers.tsv"),
    times: include_str!("../data/quest_times.tsv"),
    refills: include_str!("../data/quest_refills.tsv"),
    parties: include_str!("../data/quest_parties.tsv"),
    escorts: include_str!("../data/quest_escorts.tsv"),
    bets: include_str!("../data/quest_bets.tsv"),
    gifts: include_str!("../data/quest_gifts.tsv"),
    steps: include_str!("../data/quest_steps.tsv"),
    shares: include_str!("../data/quest_shares.tsv"),
};

/// The [`LISTS`], or others like them.
#[derive(Clone, Copy, Default)]
pub struct Lists<'a> {
    pub quests: &'a str,
    pub visits: &'a str,
    pub trials: &'a str,
    pub takers: &'a str,
    pub tools: &'a str,
    pub catches: &'a str,
    pub drops: &'a str,
    pub answers: &'a str,
    pub times: &'a str,
    pub refills: &'a str,
    pub parties: &'a str,
    pub escorts: &'a str,
    pub bets: &'a str,
    pub gifts: &'a str,
    pub steps: &'a str,
    pub shares: &'a str,
}

/// The quest that every herb dealer gives, for something that any monster can drop. It is not in
/// the [`LISTS`], and it names no NPC and no monster.
pub const HEARTS: &str = "QSP_ALL_POTION_1";

/// A quest that asks for kills, for what monsters drop or a tool gives, for a way to other
/// NPCs, for a trial, for a monster alive or for a collection, and gives gold, experience, skill
/// points, points for a shrine and items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quest {
    pub id: u32,
    /// Its code name, which the keys of its texts are made of.
    pub code: String,
    /// The level that it is meant for.
    pub level: u8,
    /// The level that a character needs to take it.
    pub from: u8,
    /// The country that a character has to be from to take it, if not from any: 0 for
    /// China, 1 for Europe.
    pub country: Option<u8>,
    /// The suit that it has to wear, or must not wear, to take it, if that matters.
    pub suit: Option<Suit>,
    /// How often a character can do it, 0 for as often as it likes.
    pub times: u8,
    /// Whether a character that gives it up cannot take it again.
    pub once: bool,
    /// What a character has to do before it: one quest of each of these, by its number, and how
    /// often.
    pub after: Vec<BTreeMap<u32, u32>>,
    /// The quests that have to be closed to a character before it: it gave them up, or one of its
    /// [`Answer`]s closed them.
    pub instead: BTreeSet<u32>,
    /// The quest that it is for: its NPC gives it only while that one runs, and only then hands
    /// over its [`Refill`].
    pub during: Option<u32>,
    /// The quests that it is for, too: once a character has done one of them, its NPC gives
    /// neither it nor its [`Refill`] any more.
    pub until: BTreeSet<u32>,
    /// What a character has to have in its bag to be given it: one of each of these items.
    pub holds: Vec<Vec<u32>>,
    /// The quests that it has to do again before it, once it has given this one up.
    pub reopens: BTreeSet<u32>,
    /// The quests that it can do again once it was paid for this one.
    pub starts_over: BTreeSet<u32>,
    pub refill: Option<Refill>,
    /// The game that its NPC plays for it. The character never takes such a quest: it is done
    /// when the game is won.
    pub bet: Option<Bet>,
    pub limit: Option<Limit>,
    pub places: Option<Places>,
    /// The NPC that gives it. One that no NPC gives comes to the character by itself
    /// ([`Quest::comes`]).
    pub npc: Option<u32>,
    /// The NPCs that take it back, each of which pays for it: the one that gives it, or those
    /// that the character is sent to.
    pub payers: Vec<u32>,
    /// What its NPCs say, and what the player reads of it, in the order of [`Text`].
    pub texts: [Speech; 14],
    /// What the character can answer besides that to the first words of [`Text::Offer`].
    pub answers: Vec<Answer>,
    pub goals: Vec<Goal>,
    /// What goes with each of the goals, if the character has to reach them one after the other.
    /// Else it is empty.
    pub steps: Vec<Step>,
    /// Whom in a party what one of them hunts for it counts for.
    pub share: Share,
    /// What its NPC hands over with it, and what that becomes once all else is done.
    pub proof: Option<[Stack; 2]>,
    pub drops: Drops,
    pub gold: u64,
    pub exp: u32,
    pub skill_exp: u32,
    pub skill_points: u32,
    /// The points it gives for a shrine, if it is a quest of the war of the jobs for them. It
    /// keeps the character in its job until it is over [F OpenVSRO, e404152d5].
    pub shrine_points: Option<(Shrine, u32)>,
    /// The level that the berserk of the character gets, 0 where it keeps the one it has.
    pub berserk_level: u8,
    /// The items it gives, by the slots of the bag they take.
    pub items: Vec<Stack>,
    /// Whether the character gets only those of them that are for its country.
    pub own_country: bool,
    /// The blue values that they have.
    pub blue: BlueValues,
    /// What the character gets one of, which it chooses.
    pub choice: Vec<Stack>,
    /// Whether the user's files do not say what it gives, so that the client cannot show it.
    pub hidden: bool,
}

/// What goes with a goal that is open only when the character has reached all before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// The number of its line in the journal. Where several steps have the same, the line has the
    /// text of the one that the character is at.
    pub line: u8,
    /// What NPCs say until the goal is reached, by their models. One of them can be the NPC that
    /// the character is sent to: it says so while something is missing that it wants.
    pub meanwhile: Vec<(u32, Speech)>,
}

/// What an NPC pays for a way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pay {
    pub gold: u64,
    pub exp: u32,
    /// The character gets one of each of these, the one that suits it best.
    pub items: Vec<Vec<u32>>,
}

/// Whom in a party that shares its EXP and its items a kill counts for, and who can find a piece in
/// what a monster drops.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Share {
    /// Who is next in turn.
    #[default]
    InTurn,
    /// Everyone near.
    Near,
    /// Everyone near, and nobody outside of such a party.
    Party,
}

/// A game in the talk with an NPC. The character treats it to drinks, one after the other, until it
/// has had just as much as it can take, which it does not say. Its texts go by their keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Bet {
    pub drinks: Vec<Drink>,
    /// The least that it can take, the most, and the steps between them. That is another one
    /// each time.
    pub limit: [u32; 3],
    /// What it says to the first drink, and to the one after which it has had enough.
    pub first: String,
    pub enough: String,
    /// What it says when it has had too much, which is the end.
    pub much: String,
    /// How the character asks for what it came for.
    pub asks: String,
    /// What the NPC says to that if it could take more, which is the end, too.
    pub early: String,
    /// What it says when the character has it.
    pub won: String,
    /// What the player reads then, and when the game is lost.
    pub told: String,
    pub lost: String,
    /// What the NPC wants for it after the drinks: the first of these that the character has.
    pub prices: Vec<Price>,
}

/// What the NPC of a [`Bet`] is treated to.
#[derive(Clone, Debug, PartialEq)]
pub struct Drink {
    pub item: u32,
    pub worth: u32,
    /// How the character offers it, and what the NPC says to it after another one.
    pub offered: String,
    pub said: String,
}

/// What the NPC of a [`Bet`] trades for.
#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    pub wants: Wants,
    pub says: String,
    pub pays: String,
    pub refuses: String,
    /// What it says to who does not have as much gold.
    pub poor: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wants {
    /// One piece of it.
    Item(u32),
    Gold(u64),
}

/// How long a character has for a quest from when it takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub minutes: u32,
    /// What the player reads when they are over, and the quest with them.
    pub over: String,
    /// What the piece that the quest asks for turns into then. The time starts with that piece,
    /// where there is one, and not with the quest.
    pub spoils: Option<u32>,
}

/// To how many characters a quest is given, and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    /// The part of the day in which it is given. All places are free when that begins.
    pub hours: Hours,
    pub most: u32,
    /// What the NPC says when none is free.
    pub full: Speech,
}

/// A part of the day, by the clock of the world [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hours {
    /// From four in the morning to eight in the evening.
    Day,
    Night,
}

impl Hours {
    /// The part of the day that the `hour` is in.
    pub fn of(hour: u8) -> Self {
        match hour {
            4..20 => Self::Day,
            _ => Self::Night,
        }
    }
}

/// What a character has to wear to take a quest. Which of the guilds of the jobs it is in does not
/// matter, and once it has the quest, neither does the suit [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Suit {
    /// The suit of this job.
    Of(Job),
    /// Anything but the suit of this job.
    NotOf(Job),
}

impl Suit {
    /// Whether it is right for a character to wear the suit of the job `worn`, or none.
    pub fn fits(self, worn: Option<Job>) -> bool {
        match self {
            Self::Of(job) => worn == Some(job),
            Self::NotOf(job) => worn != Some(job),
        }
    }
}

/// An item and how many pieces of it are in a slot.
pub type Stack = (u32, u16);

/// What an NPC says until it has said all, by the keys of the texts: its words, what the
/// character answers, its next words and so on. With its last words the character can do
/// what there is to do. [`Text::Reward`] can end with an answer instead, for which a quest
/// without a reward to show is paid at once, and so can what an NPC says for a [`Step`]. Empty
/// where there is no text.
pub type Speech = Vec<String>;

/// What a character can answer to who offers it a quest, and what that leads to. Where the first
/// words of the offer have no other answer, these stand for taking it and denying it.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The key of what it says.
    pub says: String,
    /// The key of what the NPC says to that.
    pub reply: String,
    /// The quest that is closed to the character from then on. If it is the one that was offered,
    /// it does not take that, with any other it does.
    pub closes: u32,
}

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
    /// That the bag is too full for what the NPC gives: for its reward, and for what it hands
    /// over with the quest unless [`Text::NoRoomParcel`] says that.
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
    /// The same as [`Text::Running`] where nothing but kills or pieces are left. It is said
    /// instead of it, where there is such a text.
    RunningHunt,
    /// The same where nothing but ways to NPCs are left.
    RunningWay,
    /// That the bag is too full for what the NPC hands over with the quest, where it has other
    /// words for that than for the reward.
    NoRoomParcel,
    /// That the character did it today. Where this is said it can do the quest once a day.
    Today,
}

/// A line of a quest.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    /// The key of its text in the journal.
    pub line: String,
    /// The tools that get the character what it needs for the task.
    pub first: Vec<Tool>,
    pub task: Task,
    /// How many kills or pieces it takes, [`u32::MAX`] where one can always bring more. One
    /// visit is enough, and so is one trial or one monster to catch.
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
    /// Kills of characters in the shrines of Egypt that wear the suit of one of these jobs, from
    /// this level on. The original has the region in its scripts, which we do not know.
    Slay {
        jobs: Vec<Job>,
        level: u8,
    },
    Visit(Visit),
    Trial(Trial),
    Tool(Tool),
    Catch(Trap),
    /// Every talisman of the theme with this number in the collection book.
    Collection(u32),
}

/// The way to an NPC that has something to say, takes something from the character or
/// gives it something. The last one can be the one that pays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visit {
    pub npc: u32,
    pub takes: Vec<Stack>,
    pub gives: Vec<Stack>,
    /// What the character has to have with it and keeps. What can be worn, it has to wear.
    pub shows: Vec<Stack>,
    /// What the NPC takes of the character's own things, just as many.
    pub wants: Vec<Stack>,
    pub pays: Pay,
    /// What it says. The one that pays says [`Text::Reward`] instead.
    pub says: Speech,
    /// The same to one who was with all the others. If this is not empty, only that one
    /// is given something.
    pub last: Speech,
    /// The same to one who was there before, and to one who was with all the others, too.
    pub again: Speech,
    pub after: Speech,
    /// That the bag is too full for what it gives.
    pub no_room: Speech,
    /// What the player reads when it was there, but was not everywhere yet, or was paid
    /// there.
    pub told: Speech,
}

/// A fight in a world of its own, into which the NPC that gives the quest sends the
/// character, or the leader of its party takes it. It is passed when the foe is dead, or when
/// the character lives when the time is up. A ghost has to be killed in Berserk, and where there
/// is no foe, it is passed after the scene. Its texts go by their keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    /// The code name of the world.
    pub world: String,
    /// How many milliseconds a copy of it is open.
    pub open: u32,
    /// What the character answers its NPC to go there, if that sends it, and what the NPC says if it
    /// would rather not.
    pub enter: Option<String>,
    pub stays: Option<String>,
    /// What the player reads who comes in a job suit, and who comes with a transport, if the
    /// character cannot.
    pub suit: Option<String>,
    pub cargo: Option<String>,
    /// How many seconds the character is there before the foe comes up, and the scene that its
    /// client plays meanwhile.
    pub waits: u32,
    pub scene: Option<String>,
    pub foe: Option<Foe>,
    /// Who comes to help the foe for the first half of the time, all at once, and how many
    /// seconds later they come again, 0 if they do not. Where somebody goes with the character they
    /// come as long as the two are on their way, and not at once.
    pub helpers: Vec<Foe>,
    pub every: u32,
    /// How many seconds the character has to live from then on.
    pub lasts: u32,
    /// What the player reads when half of them are over.
    pub half: Option<String>,
    /// What the player reads when the character is dead, if that ends the trial, or when it has to
    /// give up a quest that began in another trial ([`Then::Next`]).
    pub lost: Option<String>,
    /// If the foe is a ghost, what the player reads whose character killed it without being in
    /// Berserk. Such a trial is not passed when the time is up, either.
    pub calm: Option<String>,
    /// What the NPC hands over for it, with the quest, and what this becomes when the trial is
    /// passed.
    pub supply: Supply,
    pub gives: Vec<Stack>,
    /// For how many milliseconds the foe or a helper stands still in a snare that the NPC handed
    /// over, 0 if it hands over none.
    pub stands: u32,
    /// How a party gets there, if it is for one.
    pub party: Option<Party>,
    /// Who goes with the character, if somebody does.
    pub escort: Option<Escort>,
    pub then: Then,
    /// The trials that come after it, one by one, before the goal is reached: each has another foe.
    /// One of the same world goes on in the same copy, and if it has no time of its own (`lasts`),
    /// it has what the one before left.
    pub next: Vec<Trial>,
}

impl Trial {
    /// The trial that comes after so many others, or itself after none.
    pub fn after(&self, others: usize) -> Option<&Trial> {
        match others.checked_sub(1) {
            Some(before) => self.next.get(before),
            None => Some(self),
        }
    }
}

/// What comes after a trial that is passed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    /// The way to the NPC that pays.
    Npc,
    /// Nothing: the character is paid in the trial.
    Paid,
    /// It is paid there, too, and takes the quest of this number at once, whose trial it goes into.
    /// That quest is only there: who leaves its trial without having passed it gives it up, and has
    /// to do the one before once more.
    Next(u32),
}

/// Who goes with the character through a trial. That is passed when they are where the way ends,
/// and what is said and played there is over. It is lost when one of them dies, or when the time
/// is up. The texts go by their keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Escort {
    /// The model of the companion.
    pub companion: u32,
    /// The places where the way ends, how close to one of them, and whether the companion has to
    /// be there, or the character.
    pub ends: Vec<(Position, f32)>,
    pub brings: bool,
    /// What the companion says when it comes.
    pub greets: Option<String>,
    /// What the player reads then, and when ten minutes are left, and five.
    pub begins: String,
    pub late: [String; 2],
    /// What the companion says when they are there.
    pub says: Vec<String>,
    /// The scene that the client plays when they are there, and how many seconds it takes.
    pub scene: Option<(String, u32)>,
    /// Where the character goes then, if not back.
    pub out: Option<Position>,
}

/// The item with which the leader of a party gets it into a trial. Who was there has it no longer
/// when the foe is dead.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub item: u32,
    /// The places where it can be used, and how far from them.
    pub places: Vec<(Position, f32)>,
    /// What the player reads whose character is at none of them.
    pub elsewhere: String,
}

/// How a party gets into a trial: its leader uses an item or asks the NPC, and the others are asked
/// whether they come along. Such a trial is passed only when the foe is dead. The foe speaks. The
/// texts go by their keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Party {
    /// What the leader uses, if the NPC does not send the party.
    pub key: Option<Key>,
    /// What the player reads whose character is in no party that shares its EXP and its items, or
    /// does not lead it. Without a key the NPC says it.
    pub alone: String,
    pub follows: String,
    /// What is said before the fight, by the foe, by a character, and so on in turn.
    pub says: Vec<String>,
    /// What the players read when the fight begins, and when ten minutes of it are left, and five.
    pub begins: String,
    pub late: [String; 2],
    /// What the foe says when the time is up, and when it dies.
    pub wins: String,
    pub dies: String,
}

/// What the NPC that gives a quest hands over with it for the character to use, and once more
/// to who has none left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Supply {
    pub things: Vec<Stack>,
    /// What the NPC says to hand it over once more. It does so only if it says anything.
    pub again: Speech,
    /// That the bag is too full for it.
    pub full: Speech,
    /// That the character had it today already. If the NPC does not say this, it hands it over
    /// as often as it is asked.
    pub tomorrow: Speech,
}

/// What the NPC of a quest hands over once more to who did it: what it paid for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Refill {
    pub supply: Supply,
    /// What it says to who has some of it left. If it has no words for that, it hands over more
    /// all the same.
    pub left: Speech,
    /// Whether the day on which it paid for the quest counts for [`Supply::tomorrow`].
    pub paid: bool,
}

/// How monsters drop what a quest asks for, or the tool for it, as far as that is known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drops {
    /// How many of 100 of these monsters do.
    pub chances: Vec<(u32, f32)>,
    /// How many of 100 of the others do.
    pub others: Option<f32>,
    /// Whether one monster can drop several of these things.
    pub several: bool,
}

/// Pieces of an item that the character gets when it uses another one, the tool, one of
/// which is gone then. The tool calls monsters that drop them, or gives one by chance. Its
/// texts go by their keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub item: u32,
    /// What else the character needs for it, which is gone then, too.
    pub takes: Vec<u32>,
    /// The monsters that drop it, as long as there are pieces to get.
    pub monsters: Vec<u32>,
    /// The rarity that a monster must have to drop it or to be one of the `slain`, if only such
    /// count.
    pub rarity: Option<u8>,
    /// What the NPC hands over where no monster drops it, and of what it `takes`.
    pub supply: Supply,
    /// The places where it works, and how far from there it does. It works anywhere if
    /// there are none.
    pub places: Vec<(Position, f32)>,
    /// The monsters that it works on, and how far from one the character may be, which has
    /// selected it.
    pub on: Option<(Vec<u32>, f32)>,
    /// The monsters of which each turns one of it into a piece when the character kills it. It
    /// cannot be used then.
    pub slain: Vec<u32>,
    /// The monsters it calls, and how many of each. Where its pieces are `shared` a dead one
    /// gives one to everybody in the party of the character, and drops none.
    pub calls: Vec<(u32, u8)>,
    pub shared: bool,
    /// What the line asks for, and what becomes of it where that is a monster. A tool that is
    /// used [first](Goal::first) gets the character what it needs for that, and so many at most.
    pub piece: u32,
    pub most: Option<u32>,
    pub captive: Option<Captive>,
    /// How many of 100 times there is a piece, how many fewer for each level that the monster in
    /// a snare is above the character, and what there can be else.
    pub chance: u8,
    pub harder: u8,
    pub bad: Option<Bad>,
    /// How many seconds the character works with it before that shows. A snare shows it when a
    /// monster has stepped into it.
    pub seconds: u8,
    /// What the player reads at any other place or with any other monster, with all the
    /// pieces, without a free slot in the bag, when there is nothing, when it gets the tool,
    /// when it gets a piece, and without the company that the quest asks for.
    pub elsewhere: Option<String>,
    pub enough: Option<String>,
    pub no_room: Option<String>,
    pub failed: Option<String>,
    pub found: Option<String>,
    pub gained: Option<String>,
    pub alone: Option<String>,
}

/// What a piece is that holds a monster alive: it gets away when its time is over and when the
/// character dies, which can catch another then. The texts go by their keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Captive {
    /// How many minutes the character has to bring it to the NPC.
    pub minutes: u32,
    /// What the player reads with ten minutes left, with five, when the time is over, and when the
    /// character dies.
    pub ten: String,
    pub five: String,
    pub over: String,
    pub owner_died: String,
    /// The monster that comes up beside the character every minute until then, unless it is in a
    /// town.
    pub guard: Option<u32>,
}

/// What a tool gives that is not what the line asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Bad {
    pub item: u32,
    /// How many of 100 times it does.
    pub chance: u8,
    /// What the player reads then.
    pub told: Option<String>,
}

impl Tool {
    /// Whether it is not gone when it is used: the NPC hands it over only once.
    pub fn stays(&self) -> bool {
        held(&self.supply.things, self.item) && self.supply.again.is_empty()
    }
}

/// A monster that the character throws traps at, until one holds it, and then leads to the
/// NPC that pays. The traps are what its NPC hands over. Its texts go by their keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trap {
    pub supply: Supply,
    pub monster: u32,
    /// The model of what goes after the character from then on.
    pub captive: u32,
    /// How many minutes the character has to bring it to the NPC.
    pub minutes: u32,
    /// What the player reads when the monster gets away, when the character leads one already,
    /// and when it is another monster.
    pub escaped: String,
    pub has_one: String,
    pub other: String,
    /// What the player reads when ten and five minutes are left, and when none is.
    pub ten: String,
    pub five: String,
    pub over: String,
    /// What the player reads when the captive dies, and when the character itself does.
    pub died: String,
    pub owner_died: String,
}

/// A monster that comes up for a quest, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Foe {
    pub model: u32,
    /// Beside a character that is there, if it has no place.
    pub place: Option<Position>,
    /// How far from there it is at least and at most.
    pub away: [f32; 2],
}

impl Goal {
    /// What it asks for pieces of.
    pub fn item(&self) -> Option<u32> {
        match &self.task {
            Task::Gather { item, .. } => Some(*item),
            Task::Tool(tool) => Some(tool.piece),
            _ => None,
        }
    }

    pub fn visit(&self) -> Option<&Visit> {
        match &self.task {
            Task::Visit(visit) => Some(visit),
            _ => None,
        }
    }

    pub fn trial(&self) -> Option<&Trial> {
        match &self.task {
            Task::Trial(trial) => Some(trial),
            _ => None,
        }
    }

    /// The tools that the character uses for it, the one that gets it the pieces last.
    pub fn tools(&self) -> impl Iterator<Item = &Tool> {
        let last = match &self.task {
            Task::Tool(tool) => Some(tool),
            _ => None,
        };
        self.first.iter().chain(last)
    }

    pub fn trap(&self) -> Option<&Trap> {
        match &self.task {
            Task::Catch(trap) => Some(trap),
            _ => None,
        }
    }

    /// What the NPC hands over for it.
    pub fn supply(&self) -> Option<&Supply> {
        let other = match &self.task {
            Task::Trial(trial) => Some(&trial.supply),
            Task::Catch(trap) => Some(&trap.supply),
            _ => None,
        };
        let mut supplies = self.tools().map(|tool| &tool.supply).chain(other);
        supplies.find(|supply| **supply != Supply::default())
    }

    /// Whether the character gets `item` for this goal alone.
    pub fn owns(&self, item: u32) -> bool {
        let mut tools = self.tools().flat_map(|tool| {
            let bad = tool.bad.as_ref().map(|bad| bad.item);
            [Some(tool.item), Some(tool.piece), bad]
        });
        self.item() == Some(item) || tools.any(|own| own == Some(item))
    }
}

impl Quest {
    /// What is said of it.
    pub fn text(&self, text: Text) -> &Speech {
        &self.texts[text as usize]
    }

    /// Whether a character can do it once a day.
    pub fn is_daily(&self) -> bool {
        !self.text(Text::Today).is_empty()
    }

    /// Whether it asks for anything else than a way.
    pub fn is_hunt(&self) -> bool {
        self.goals.iter().any(|goal| goal.visit().is_none())
    }

    /// Whether it comes to the character by itself, once that has the level for it.
    pub fn comes(&self) -> bool {
        self.npc.is_none() && !self.payers.is_empty()
    }

    /// Whether it gives anything at all.
    pub fn pays(&self) -> bool {
        let value = [self.exp, self.skill_exp, self.skill_points];
        self.gold > 0 || value.iter().any(|value| *value > 0) || self.pays_in_items()
    }

    /// Whether it gives items, or one that the character chooses.
    pub fn pays_in_items(&self) -> bool {
        !self.items.is_empty() || !self.choice.is_empty()
    }

    /// The NPCs that the character is sent to.
    pub fn visits(&self) -> impl Iterator<Item = &Visit> {
        self.goals.iter().filter_map(Goal::visit)
    }

    /// The tools that the character gets pieces with.
    pub fn tools(&self) -> impl Iterator<Item = &Tool> {
        self.goals.iter().flat_map(Goal::tools)
    }

    /// The traps for what the character has to catch.
    pub fn traps(&self) -> impl Iterator<Item = &Trap> {
        self.goals.iter().filter_map(Goal::trap)
    }

    /// Its trial, if it has one, and the number of the goal that this is.
    pub fn trial(&self) -> Option<(u8, &Trial)> {
        let mut goals = (1..).zip(&self.goals);
        goals.find_map(|(number, goal)| Some((number, goal.trial()?)))
    }

    /// Whether the NPC `model` has to do with it.
    pub fn concerns(&self, model: u32) -> bool {
        let visits = self.visits().map(|visit| visit.npc);
        let meanwhile = self.steps.iter().flat_map(|step| &step.meanwhile);
        let others = visits.chain(meanwhile.map(|(npc, _)| *npc));
        let mut all = self.npc.into_iter().chain(others);
        self.payers.contains(&model) || all.any(|npc| npc == model)
    }

    /// What the character has to have with it: what NPCs take, what goes with its trial,
    /// its traps, and its tools that no monster drops.
    fn needs(&self) -> impl Iterator<Item = &Stack> {
        let taken = self.visits().flat_map(|visit| &visit.takes);
        let supplies = self.goals.iter().filter_map(Goal::supply);
        let given = self.proof.iter().map(|[given, _]| given);
        let needs = taken.chain(supplies.flat_map(|supply| &supply.things));
        needs.chain(given)
    }

    /// What it asks for of the things that the character has to have before ([`Quest::holds`]), and
    /// how many: its NPC takes no more than that.
    pub fn trades(&self) -> Vec<(u32, u32)> {
        let pieces = |goal: &Goal| Some((goal.item()?, goal.count));
        let brought = |item| self.holds.iter().flatten().any(|held| *held == item);
        let pieces = self.goals.iter().filter_map(pieces);
        pieces.filter(|(item, _)| brought(*item)).collect()
    }

    /// What its NPC hands over with it: whatever the character needs and no other gives.
    pub fn parcel(&self) -> Vec<Stack> {
        let given = |item: u32| self.visits().any(|visit| held(&visit.gives, item));
        let needs = self.needs();
        needs.filter(|(item, _)| !given(*item)).copied().collect()
    }

    /// Whether `item` is there for this quest alone, until it is over.
    pub fn owns(&self, item: u32) -> bool {
        let gathered = self.goals.iter().any(|goal| goal.owns(item));
        let given = self.visits().flat_map(|visit| &visit.gives);
        let won = self.trial().into_iter().flat_map(|(_, trial)| &trial.gives);
        let proof = self.proof.iter().flatten();
        let mut own = self.needs().chain(given).chain(won).chain(proof);
        let own = gathered || own.any(|(owned, _)| *owned == item);
        own && !self.trades().iter().any(|(traded, _)| *traded == item)
    }
}

/// Whether `item` is among the `stacks`.
fn held(stacks: &[Stack], item: u32) -> bool {
    stacks.iter().any(|(held, _)| *held == item)
}
