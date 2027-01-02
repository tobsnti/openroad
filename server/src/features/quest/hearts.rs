//! The quest of the herb dealers: any monster can drop a cursed heart, and for every ten of them
//! a dealer gives a potion that takes skills back.
//!
//! Idea: all five dealers give it, each in words of its own, and they trade as often as one likes.
//! No other quest does, so that is here. What a character took, how many hearts it has and that
//! it can give up is as with every quest. All of it [F OpenVSRO, e404152d5].

use super::reward::{self, NO_SUCH_QUEST};
use super::talk::{last_word, say};
use super::{journal, turns};
use crate::features::inventory::api::{give, held, take, tell_left};
use crate::features::progress::api::{level_rate, offer_withdrawal};
use crate::placed::HERB_DEALERS;
use crate::quests::HEARTS;
use crate::registrar::Registrar;
use crate::store::Item;
use crate::talk::{self, Entry};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.topics(topics);
    r.drops(drops);
}

/// How many hearts a potion costs.
const PRICE: u32 = 10;

/// How many hearts and potions are enough: who has as many gets no more.
const MOST_HEARTS: u32 = 300;
const MOST_POTIONS: u32 = 30;

/// How many of 100 monsters drop a heart, less for those of another level ([`level_rate`]).
const CHANCE: f32 = 5.0;

/// What a dealer says.
#[derive(Clone, Copy)]
enum Words {
    Offer,
    TooFewHearts,
    NoRoom,
    Reward,
    NoPotion,
    TooManyPotions,
}

/// The numbers of the texts for [`Words`], of each of the [`HERB_DEALERS`].
const WORDS: [[u8; 6]; 5] = [
    [1, 2, 3, 4, 5, 23],
    [1, 2, 3, 4, 5, 23],
    [13, 14, 15, 16, 17, 24],
    [18, 19, 20, 21, 22, 25],
    [18, 19, 20, 21, 22, 25],
];

/// The quest in the reference data.
#[derive(Clone, Copy)]
struct Hearts {
    quest: u32,
    level: u8,
    heart: u32,
    potion: u32,
}

fn hearts(world: &World) -> Option<Hearts> {
    let mut quests = world.refdata().quests().iter();
    let quest = quests.find(|quest| quest.code == HEARTS)?;
    Some(Hearts {
        quest: quest.id,
        level: quest.level,
        heart: quest.goals.first()?.item()?,
        potion: quest.items.first()?.0,
    })
}

/// Whether the quest with the number `quest` is this one.
pub(super) fn is_its(world: &World, quest: u32) -> bool {
    hearts(world).is_some_and(|its| its.quest == quest)
}

/// Which of the [`HERB_DEALERS`] the NPC `npc` is.
fn dealer(world: &World, npc: u32) -> Option<usize> {
    let name = world.refdata().code_name(world.npc(npc)?.ref_id)?;
    HERB_DEALERS.iter().position(|dealer| *dealer == name)
}

/// The key of the text with this `number`.
fn key(number: u8) -> String {
    format!("SN_TALK_{HEARTS}_{number:02}")
}

/// The key of the `words` of the dealer that talks to the character `uid`.
fn words(world: &World, uid: u32, words: Words) -> Option<String> {
    let dealer = dealer(world, talk::partner(world, uid)?)?;
    Some(key(WORDS[dealer][words as usize]))
}

fn topics(world: &World, uid: u32, npc: u32) -> Vec<Entry> {
    let level = world.player(uid).map_or(0, |player| player.character.level);
    let its = hearts(world).filter(|its| level >= its.level && dealer(world, npc).is_some());
    its.map(|its| about(explain, its.quest))
        .into_iter()
        .collect()
}

/// The character asks for the quest with the number `quest`, and `then` is what comes of it.
fn about(then: fn(&mut World, u32, u32), quest: u32) -> Entry {
    Entry::new(format!("SN_{HEARTS}"), then, quest)
}

/// The dealer says what the potion does.
fn explain(world: &mut World, uid: u32, quest: u32) {
    let entries = vec![about(ask, quest), Entry::new(key(7), use_potion, quest)];
    say(world, uid, Some(key(0)), entries);
}

/// The dealer offers the quest, or trades with who has taken it.
fn ask(world: &mut World, uid: u32, quest: u32) {
    let taken = journal::state(world, uid, quest).is_some();
    let its = match potions(world, uid) {
        _ if !taken => Words::Offer,
        Ok(_) => Words::Reward,
        Err(why) => why,
    };
    let words = words(world, uid, its);
    match its {
        Words::Offer => {
            let entries = vec![
                Entry::new("SN_TALK_COMMON_ACCEPT", accept, quest),
                Entry::new("SN_TALK_COMMON_DENY", explain, quest),
            ];
            say(world, uid, words, entries);
        }
        Words::Reward => reward::show(world, uid, quest, words),
        _ => last_word(world, uid, words),
    }
}

fn accept(world: &mut World, uid: u32, quest: u32) {
    journal::take(world, uid, quest);
    talk::dismiss(world, uid);
}

/// The client of who has a potion opens its window for it. Anyone else hears that it takes one.
fn use_potion(world: &mut World, uid: u32, quest: u32) {
    if !offer_withdrawal(world, uid) {
        let words = words(world, uid, Words::NoPotion);
        let entries = vec![Entry::new("SN_TALK_COMMON_OK", explain, quest)];
        say(world, uid, words, entries);
    }
}

/// How many potions the character `uid` gets for its hearts, at least one, or why it gets none.
fn potions(world: &World, uid: u32) -> Result<u32, Words> {
    let (Some(its), Some(player)) = (hearts(world), world.player(uid)) else {
        return Err(Words::TooFewHearts);
    };
    let character = &player.character;
    let [hearts, potions] = [its.heart, its.potion].map(|item| held(&character.bag, item));
    if potions >= MOST_POTIONS {
        Err(Words::TooManyPotions)
    } else if hearts < PRICE {
        Err(Words::TooFewHearts)
    } else if character.free_slots().next().is_none() {
        Err(Words::NoRoom)
    } else {
        Ok((hearts / PRICE).min(MOST_POTIONS - potions))
    }
}

/// The dealer `npc` gives the character `uid` the potions for its hearts, with which the quest is
/// over. The hearts of a stack of potions leave at least one slot, so the next has room, too.
pub(super) fn trade(world: &mut World, uid: u32, npc: u32) -> Result<(), u8> {
    let its = hearts(world).filter(|_| dealer(world, npc).is_some());
    let its = its.ok_or(NO_SUCH_QUEST)?;
    journal::state(world, uid, its.quest).ok_or(NO_SUCH_QUEST)?;
    let session = world.session_of(uid).ok_or(NO_SUCH_QUEST)?;
    let mut due = potions(world, uid).map_err(|_| NO_SUCH_QUEST)?;
    let most = world.refdata().max_stack(its.potion).max(1);
    while due > 0 {
        let stack = due.min(most);
        for left in take(world, uid, its.heart, stack * PRICE) {
            tell_left(world, session, &left, 0);
        }
        give(world, uid, Item::new(0, its.potion, stack as u16)).map_err(|_| NO_SUCH_QUEST)?;
        due -= stack;
    }
    journal::finish(world, uid, its.quest);
    Ok(())
}

/// A monster that the character `killer` killed drops one heart at most. The members of its party
/// have a chance one after the other, until one of them finds it.
fn drops(world: &mut World, killer: u32, monster: u32) -> Vec<(u32, Item)> {
    let (Some(its), Some(monster)) = (hearts(world), world.monster(monster)) else {
        return Vec::new();
    };
    let level = monster.data.level;
    let hunters = turns::in_turn(world, killer, |goal| goal.item() == Some(its.heart));
    for uid in hunters.into_iter().flat_map(|(_, uids)| uids) {
        turns::had_turn(world, its.quest, uid);
        let Some(player) = world.player(uid) else {
            continue;
        };
        let character = &player.character;
        let chance = (CHANCE * level_rate(character.level, level)) as u8;
        let needs = held(&character.bag, its.heart) < MOST_HEARTS;
        if needs && world.chance().u8(..100) < chance {
            return vec![(uid, Item::one(0, its.heart))];
        }
    }
    Vec::new()
}
