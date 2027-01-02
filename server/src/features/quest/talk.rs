//! The talk in which an NPC gives its quests, hears of those that send to it, and
//! pays.
//!
//! Idea: what there is to say follows from the journal ([`matter`]), and what the
//! character can say leads to what the NPC says next, so each step of the talk is a
//! function and nothing has to be kept between them.

use super::journal::{self, Journal, Journals};
use super::{bet, hours, party, quest, reward, steps, text, trial, turns, visit};
use crate::outfit::worn_suit;
use crate::quests::{Goal, Quest, Speech, Text};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::talk::{self, Entry};
use crate::world::World;
use std::iter::once;

pub(super) fn register(r: &mut Registrar) {
    r.topics(topics);
}

/// What an NPC has to do with a quest of a character.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Matter {
    /// It has the quest to give, once more if the character has done it.
    Offer { again: bool },
    /// It has something for who is in a party, and the character is in none.
    Alone,
    /// It gave the quest to as many as can have it, and will give it again.
    Full,
    /// The character did the quest today and can do it once a day.
    Today,
    /// It gave the quest, which is not done, and what is left of it.
    Running(Left),
    /// It hands over once more what it does for the goal of this number, or without one what it
    /// paid for the quest, which the character did ([`Quest::refill`]): that has none left.
    Refill(Option<u8>),
    /// It did so today, and says that the character has to come again tomorrow.
    Tomorrow(Option<u8>),
    /// It would hand over more of what it paid for the quest, but the character has some left.
    Stocked,
    /// It pays for the quest, which is done but for the way to it.
    Reward,
    /// The quest sends the character to it, for the goal of this number. It is the last
    /// one if the character was with all the others.
    Visit { goal: u8, last: bool },
    /// The character was there for that goal, and maybe with all the others, too.
    Visited { goal: u8, all: bool },
    /// It is this NPC, and has something to say until the goal of this number is reached.
    Meanwhile { goal: u8, npc: u32 },
}

/// What is left of a quest that is not done.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Left {
    /// Kills or pieces, and ways to NPCs: more than one kind, or none of them is left.
    Both,
    /// Nothing but kills or pieces.
    Hunt,
    /// Nothing but ways to NPCs.
    Way,
}

/// Whether the character `uid`, which does not have `quest` now, can have it. It needs the level for
/// it, is of its country, wears its suit and has what it wants to see, and can do it again or for
/// the first time, once those that come before are done. Of two quests that must each come before
/// the other it can have only one. A trial needs its worlds, too, and must not begin in another,
/// and some quests are only given in a part of the day.
pub(super) fn can_have(world: &World, uid: u32, quest: &Quest) -> bool {
    let Some(player) = world.player(uid) else {
        return false;
    };
    let character = &player.character;
    let journal = world.state::<Journals>().0.get(character.id);
    let times = |id| journal.map_or(0, |journal| journal.times(id));
    let left = quest.times == 0 || times(quest.id) < quest.times.into();
    let done = |(id, often): (&u32, &u32)| times(*id) >= *often;
    let next = quest.after.iter().all(|one| one.iter().any(done));
    let lost = |id: &u32| journal.is_some_and(|journal| journal.lost.contains(id));
    let runs = |id: &u32| journal.is_some_and(|journal| journal.taken.contains_key(id));
    let during = quest.during.iter().all(runs);
    let next = next && during && quest.instead.iter().all(lost);
    let is_rival = |id: u32| super::quest(world, id).is_some_and(|it| it.until.contains(&quest.id));
    let first = |id: &u32| times(*id) == 0 && !(runs(id) && is_rival(*id));
    let next = next && quest.until.iter().all(first);
    let holds = |one: &Vec<u32>| {
        let mut items = one.iter();
        items.any(|item| journal::pieces(&character.bag, *item) > 0)
    };
    let next = next && quest.holds.iter().all(holds);
    let country = world.refdata().country(character.ref_id);
    let fits = character.level >= quest.from && [None, country].contains(&quest.country);
    let worn = worn_suit(world.refdata(), character);
    let dressed = quest.suit.is_none_or(|suit| suit.fits(worn));
    let begins =
        |(_, trial)| trial::has_worlds(world, trial) && trial::begun_by(world, quest.id).is_none();
    let can = left && next && !runs(&quest.id) && !lost(&quest.id) && fits && dressed;
    can && quest.trial().is_none_or(begins) && hours::is_given(world, quest)
}

/// What the NPC with the model `npc` has to do with `quest` for the character `uid`, if
/// anything. Without what it is to be brought it has nothing to say.
pub(super) fn matter(world: &World, uid: u32, npc: u32, quest: &Quest) -> Option<Matter> {
    let character = &world.player(uid)?.character;
    let journal = world.state::<Journals>().0.get(character.id);
    let bag = &character.bag;
    let alone = !quest.text(Text::Alone).is_empty() && !turns::in_company(world, uid);
    let Some(counts) = journal.and_then(|journal| journal.counts(world, uid, quest)) else {
        let today = |journal: &Journal| journal.did_today(quest.id);
        let waits = quest.is_daily() && journal.is_some_and(today);
        let offer = match alone && quest.is_hunt() {
            _ if hours::is_full(world, quest) => Matter::Full,
            true => Matter::Alone,
            false if waits => Matter::Today,
            false => Matter::Offer {
                again: journal.is_some_and(|journal| journal.times(quest.id) > 0),
            },
        };
        let more = || more(world, journal?, bag, quest);
        let has = || more().or(can_have(world, uid, quest).then_some(offer));
        return (quest.npc == Some(npc)).then(has).flatten();
    };
    if !quest.steps.is_empty() {
        return steps::matter(world.refdata(), character, npc, quest, &counts);
    }

    let goals = || journal::goals(quest).zip(&counts);
    let done = goals().all(|((_, goal), &count)| match goal.visit() {
        Some(way) if quest.payers.contains(&way.npc) => visit::carries(bag, &way.takes),
        _ => count >= goal.count,
    });
    let is_payer = quest.payers.contains(&npc);
    if is_payer && done {
        let alone = alone && !quest.is_hunt();
        return Some(if alone { Matter::Alone } else { Matter::Reward });
    }
    let ways = || goals().filter(|((_, goal), _)| goal.visit().is_some());
    let left = ways().filter(|(_, &count)| count == 0).count();
    let here = |((number, goal), &count): ((u8, &Goal), &u32)| {
        let way = goal.visit().filter(|way| way.npc == npc)?;
        match count {
            0 => visit::carries(bag, &way.takes).then_some(Matter::Visit {
                goal: number,
                last: left == 1,
            }),
            _ => (!way.again.is_empty()).then_some(Matter::Visited {
                goal: number,
                all: left == 0,
            }),
        }
    };
    let here: Vec<Matter> = goals().filter_map(here).filter(|_| !is_payer).collect();
    let open = here
        .iter()
        .find(|matter| matches!(matter, Matter::Visit { .. }));
    let today = |goal: &u8| {
        let last = journal.and_then(|journal| journal.taken.get(&quest.id)?.get(goal));
        last == Some(&journal::today(world))
    };
    let refill = |((number, goal), &count): ((u8, &Goal), &u32)| {
        let supply = goal.supply().filter(|supply| !supply.again.is_empty())?;
        // It can also just say where there are more of the tool.
        let tools = goal.tools().filter(|tool| !tool.supply.again.is_empty());
        let things = supply.things.iter().map(|(item, _)| *item);
        let party = goal.trial().and_then(|trial| trial.party.as_ref());
        let key = party.and_then(|party| party.key.as_ref());
        let things = things.chain(key.map(|key| key.item));
        let mut things = things.chain(tools.map(|tool| tool.item));
        let left = things.any(|item| journal::pieces(bag, item) > 0);
        let waits = !supply.tomorrow.is_empty() && today(&number);
        (count < goal.count && !left).then_some(match waits {
            true => Matter::Tomorrow(Some(number)),
            false => Matter::Refill(Some(number)),
        })
    };
    let remains = || {
        let undone = goals().filter(|((_, goal), &count)| count < goal.count);
        let visits: Vec<bool> = undone
            .map(|((_, goal), _)| goal.visit().is_some())
            .collect();
        match (visits.contains(&true), visits.contains(&false)) {
            (true, false) => Left::Way,
            (false, true) => Left::Hunt,
            _ => Left::Both,
        }
    };
    let refill = || {
        goals()
            .find_map(refill)
            .unwrap_or(Matter::Running(remains()))
    };
    let running = (quest.npc == Some(npc)).then(refill);
    open.or(here.first()).copied().or(running)
}

/// What the NPC of `quest` has for a character with this `journal` and `bag` that did it, as long
/// as what it is for runs.
fn more(world: &World, journal: &Journal, bag: &[Item], quest: &Quest) -> Option<Matter> {
    let refill = quest.refill.as_ref()?;
    let runs = quest.during.iter().all(|id| journal.taken.contains_key(id));
    let runs = runs && quest.until.iter().all(|id| journal.times(*id) == 0);
    let mut things = refill.supply.things.iter();
    let left = things.any(|(item, _)| journal::pieces(bag, *item) > 0);
    let left = left && !refill.left.is_empty();
    let today = journal.refilled.get(&quest.id) == Some(&journal::today(world));
    (runs && journal.times(quest.id) > 0).then_some(match today {
        _ if left => Matter::Stocked,
        true => Matter::Tomorrow(None),
        false => Matter::Refill(None),
    })
}

/// The quest `id`, and what the NPC that talks to the character `uid` has to do with it.
pub(super) fn matter_with(world: &World, uid: u32, id: u32) -> Option<(&Quest, Matter)> {
    let npc = world.npc(talk::partner(world, uid)?)?.ref_id;
    let quest = quest(world, id)?;
    Some((quest, matter(world, uid, npc, quest)?))
}

/// The quests that the NPC `npc` has to do with for the character `uid`.
fn topics(world: &World, uid: u32, npc: u32) -> Vec<Entry> {
    let Some(npc) = world.npc(npc).map(|npc| npc.ref_id) else {
        return Vec::new();
    };
    let quests = world.refdata().quests().iter();
    let quests = quests.filter(|quest| matter(world, uid, npc, quest).is_some());
    let entries = quests.map(|quest| Entry::new(format!("SN_{}", quest.code), open, quest.id));
    entries.collect()
}

/// What the first page of a talk adds to the number of its quest, the second twice and
/// so on. The numbers of the user's quests end long before it.
pub(super) const PAGE: u32 = 1 << 24;

/// The character asks for a quest, or answers what the NPC said of it: `about` is the
/// number of the quest and how many answers there were before ([`PAGE`]).
fn open(world: &mut World, uid: u32, about: u32) {
    let (id, page) = (about % PAGE, (about / PAGE) as usize);
    let Some((quest, matter)) = matter_with(world, uid, id) else {
        return talk::dismiss(world, uid);
    };
    let room = reward::has_room(world, uid, id);
    let shows = quest.pays() && !quest.hidden;
    let plays = quest.bet.is_some();
    let trial = quest.trial().map(|(_, trial)| trial);
    let enter = trial.and_then(|trial| trial.enter.clone());
    let may_stay = trial.is_some_and(|trial| trial.stays.is_some());
    let obstacle = trial.and_then(|trial| party::obstacle(world, uid, trial));
    let obstacle = obstacle.map(str::to_owned);
    let speech = speech(quest, matter, room);
    let said = |at: usize| speech.get(at).cloned();
    let (words, answer) = (said(2 * page), said(2 * page + 1));
    let on = answer.map(|answer| Entry::new(answer, open, about + PAGE));
    let mut answers: Vec<Entry> = on.into_iter().collect();
    if page == 0 && matches!(matter, Matter::Offer { .. }) && !journal::full(world, uid) {
        let own = (0..).zip(&quest.answers);
        answers.extend(own.map(|(n, answer)| Entry::new(&answer.says, reply, id + n * PAGE)));
    }
    if !answers.is_empty() {
        return say(world, uid, words, answers);
    }
    let entries = match matter {
        Matter::Offer { .. } if plays => return bet::begin(world, uid, id, words),
        Matter::Offer { .. } => {
            let first = match journal::full(world, uid) {
                true => Entry::new("SN_TALK_COMMON_MAXQUEST", deny, id),
                false => Entry::new("SN_TALK_COMMON_ACCEPT", accept, id),
            };
            vec![first, Entry::new("SN_TALK_COMMON_DENY", deny, id)]
        }
        Matter::Reward if room && shows => return reward::show(world, uid, id, words),
        // There is nothing to show, and nothing more to say.
        Matter::Reward if room && words.is_none() => return reward::settle(world, uid, id),
        Matter::Reward if room => vec![Entry::new("SN_TALK_COMMON_OK", reward::settle, id)],
        Matter::Visit { .. } if words.is_none() => return visit::arrive(world, uid, id),
        Matter::Visit { .. } => vec![Entry::new("SN_TALK_COMMON_OK", visit::arrive, id)],
        Matter::Refill(_) => vec![Entry::new("SN_TALK_COMMON_OK", visit::refill, id)],
        Matter::Running(_) => match enter {
            Some(_) if obstacle.is_some() => return last_word(world, uid, obstacle),
            Some(enter) => {
                let stays = may_stay.then(|| Entry::new("SN_TALK_COMMON_DENY", stay, id));
                let enters = Entry::new(enter, trial::enter, id);
                once(enters).chain(stays).collect()
            }
            None => return last_word(world, uid, words),
        },
        _ => return last_word(world, uid, words),
    };
    say(world, uid, words, entries);
}

/// What the NPC says of a `matter` with `quest`, where the bag has `room` for what the
/// quest gives.
fn speech(quest: &Quest, matter: Matter, room: bool) -> &Speech {
    const NOTHING: &Speech = &Speech::new();
    match matter {
        Matter::Offer { again: false } => quest.text(Text::Offer),
        Matter::Offer { again: true } => quest.text(Text::Again),
        Matter::Alone => quest.text(Text::Alone),
        Matter::Full => quest.places.as_ref().map_or(NOTHING, |places| &places.full),
        Matter::Today => quest.text(Text::Today),
        Matter::Running(left) => running(quest, left),
        Matter::Refill(goal) => visit::supply(quest, goal).map_or(NOTHING, |way| &way.again),
        Matter::Tomorrow(goal) => visit::supply(quest, goal).map_or(NOTHING, |way| &way.tomorrow),
        Matter::Reward if room => quest.text(Text::Reward),
        Matter::Reward => quest.text(Text::NoRoom),
        Matter::Visit { goal, last } => match visit::of(quest, goal) {
            Some(way) if last && !way.last.is_empty() => &way.last,
            way => way.map_or(NOTHING, |way| &way.says),
        },
        Matter::Visited { goal, all: false } => {
            visit::of(quest, goal).map_or(NOTHING, |way| &way.again)
        }
        Matter::Visited { goal, all: true } => {
            visit::of(quest, goal).map_or(NOTHING, |way| &way.after)
        }
        Matter::Stocked => quest.refill.as_ref().map_or(NOTHING, |refill| &refill.left),
        Matter::Meanwhile { goal, npc } => steps::meanwhile(quest, goal, npc).unwrap_or(NOTHING),
    }
}

/// What the NPC says of `quest`, which is not done, when it is only `left` that is: what it has
/// for that, else the same as when more is.
fn running(quest: &Quest, left: Left) -> &Speech {
    let own = match left {
        Left::Both => Text::Running,
        Left::Hunt => Text::RunningHunt,
        Left::Way => Text::RunningWay,
    };
    match quest.text(own) {
        said if said.is_empty() => quest.text(Text::Running),
        said => said,
    }
}

/// The character says one of the [`Quest::answers`]: `about` is the number of the quest and
/// which one it is ([`PAGE`]).
fn reply(world: &mut World, uid: u32, about: u32) {
    let (id, which) = (about % PAGE, (about / PAGE) as usize);
    let answers = quest(world, id).map_or(Vec::new(), |quest| quest.answers.clone());
    let Some(answer) = answers.get(which).cloned() else {
        return talk::dismiss(world, uid);
    };
    journal::close(world, uid, answer.closes, &answers);
    match answer.closes == id {
        true => last_word(world, uid, Some(answer.reply)),
        false => take(world, uid, id, Some(answer.reply)),
    }
}

fn accept(world: &mut World, uid: u32, id: u32) {
    let words = quest(world, id).and_then(|quest| quest.text(Text::Taken).first().cloned());
    take(world, uid, id, words);
}

/// The NPC answers what the character asked when it had taken the quest `id`.
fn explain(world: &mut World, uid: u32, id: u32) {
    let words = quest(world, id).and_then(|quest| text(quest, Text::Taken));
    last_word(world, uid, words);
}

/// The character would rather not go into the trial of the quest `id`.
fn stay(world: &mut World, uid: u32, id: u32) {
    let trial = quest(world, id).and_then(Quest::trial);
    let words = trial.and_then(|(_, trial)| trial.stays.clone());
    last_word(world, uid, words);
}

/// The NPC hands over what goes with the quest, if there is room in the bag, and says
/// `thanks`. If it can be paid for at once, as a quest that only asks to listen, or its first step
/// is to hear more, the talk goes on.
fn take(world: &mut World, uid: u32, id: u32, thanks: Option<String>) {
    let parcel = quest(world, id).map(Quest::parcel).unwrap_or_default();
    let taken = visit::hand_over(world, uid, &parcel);
    if taken {
        journal::take(world, uid, id);
        hours::take_place(world, id);
    }
    let words = match taken {
        true => thanks,
        false => quest(world, id).and_then(full),
    };
    let more = matter_with(world, uid, id).is_some_and(|(quest, matter)| match matter {
        Matter::Reward => true,
        Matter::Visit { .. } => !quest.steps.is_empty(),
        _ => false,
    });
    if more {
        let on = vec![Entry::new("SN_TALK_COMMON_NEXT", open, id)];
        return say(world, uid, words, on);
    }
    let asks = quest(world, id).and_then(|quest| quest.text(Text::Taken).get(1).cloned());
    match asks.filter(|_| taken) {
        Some(asks) => say(world, uid, words, vec![Entry::new(asks, explain, id)]),
        None => last_word(world, uid, words),
    }
}

/// The key of what the NPC says when the bag is too full for what it hands over with `quest`.
/// It can have other words for that than for the reward: those of its tool or trap, or of
/// [`Text::NoRoomParcel`].
fn full(quest: &Quest) -> Option<String> {
    let mut supplies = quest.goals.iter().filter_map(Goal::supply);
    let own = supplies.find_map(|supply| supply.full.last().cloned());
    let parcel = || text(quest, Text::NoRoomParcel);
    own.or_else(parcel).or_else(|| text(quest, Text::NoRoom))
}

fn deny(world: &mut World, uid: u32, id: u32) {
    let words = quest(world, id).and_then(|quest| text(quest, Text::Denied));
    last_word(world, uid, words);
}

/// The NPC says `words`, after which there is only to go.
pub(super) fn last_word(world: &mut World, uid: u32, words: Option<String>) {
    let go = |world: &mut World, uid, _| talk::dismiss(world, uid);
    say(
        world,
        uid,
        words,
        vec![Entry::new("SN_TALK_COMMON_OK", go, 0)],
    );
}

/// The NPC says `words`, to which the character can answer with one of the `entries`.
/// Without words the talk is over.
pub(super) fn say(world: &mut World, uid: u32, words: Option<String>, entries: Vec<Entry>) {
    match words {
        Some(words) => talk::say(world, uid, words, entries),
        None => talk::dismiss(world, uid),
    }
}
