//! A quest that leads the character step by step.
//!
//! Idea: of its goals only the first that is not reached is open. The NPC that this one leads to
//! talks of it and pays for the way, others have something to say meanwhile, and the journal
//! shows no more than the character came to.

use packets::agent::character_data::{QuestObjective, OBJECTIVE_OPEN};

use super::journal::left;
use super::talk::Matter;
use super::visit::carries;
use crate::quests::{Pay, Quest, Speech, Stack, Step, Visit};
use crate::refdata::RefData;
use crate::store::Character;

/// What goes with the goal `number` of `quest`.
fn step(quest: &Quest, number: u8) -> Option<&Step> {
    quest.steps.get(usize::from(number).checked_sub(1)?)
}

/// What the NPC `npc` has to do with `quest` for the `character`, which is so far with each goal
/// as the `counts` say.
pub(super) fn matter(
    refdata: &RefData,
    character: &Character,
    npc: u32,
    quest: &Quest,
    counts: &[u32],
) -> Option<Matter> {
    let Some((goal, asked)) = left(quest, counts.iter().copied()).next() else {
        return quest.payers.contains(&npc).then_some(Matter::Reward);
    };
    let way = asked.visit().filter(|way| way.npc == npc);
    if way.is_some_and(|way| has_all(refdata, character, way)) {
        return Some(Matter::Visit { goal, last: false });
    }
    let waits = meanwhile(quest, goal, npc).is_some();
    waits.then_some(Matter::Meanwhile { goal, npc })
}

/// Whether the `character` has all that the NPC of the `way` wants to see and to take.
fn has_all(refdata: &RefData, character: &Character, way: &Visit) -> bool {
    let is_worn = |item: u32| refdata.item(item).is_some_and(|row| row.is_equipment());
    let wears = |item: u32| character.equipment.iter().any(|worn| worn.ref_id == item);
    let shows = way.shows.iter().copied();
    let (worn, carried): (Vec<_>, Vec<_>) = shows.partition(|(item, _)| is_worn(*item));
    let bag = &character.bag;
    worn.iter().all(|(item, _)| wears(*item)) && carries(bag, &carried) && carries(bag, &way.wants)
}

/// What the NPC `npc` says until the goal `number` of `quest` is reached, if anything.
pub(super) fn meanwhile(quest: &Quest, number: u8, npc: u32) -> Option<&Speech> {
    let mut said = step(quest, number)?.meanwhile.iter();
    Some(&said.find(|(who, _)| *who == npc)?.1)
}

/// The items that the `character` gets where an NPC `pays`: of each row the first one for its
/// sex, and rather one of the kind of armour that it wears than another. Which one the original
/// gives is not known [U].
pub(super) fn chosen(refdata: &RefData, character: &Character, pays: &Pay) -> Vec<Stack> {
    let sex = refdata
        .row(character.ref_id)
        .and_then(|model| model.gender());
    let suits = |item: &u32| {
        let own = refdata.item(*item).and_then(|row| row.gender());
        own.is_none() || own == sex
    };
    let family = |item: u32| {
        let (kind, group, family, _) = refdata.item(item)?.type_ids()?;
        Some((kind, group, family))
    };
    let worn = character.equipment.iter();
    let worn: Vec<_> = worn.filter_map(|worn| family(worn.ref_id)).collect();
    let is_like = |item: &u32| family(*item).is_some_and(|family| worn.contains(&family));
    let best = |one: &Vec<u32>| {
        let suitable: Vec<u32> = one.iter().copied().filter(suits).collect();
        let like = suitable.iter().copied().find(is_like);
        Some((like.or(suitable.first().copied())?, 1))
    };
    pays.items.iter().filter_map(best).collect()
}

/// What the journal shows of the `objectives`, one for each goal of `quest`: those that the
/// character has reached, and the one that it is at. Of several steps with the same line it
/// shows the last.
pub(super) fn lines(quest: &Quest, objectives: Vec<QuestObjective>) -> Vec<QuestObjective> {
    let mut lines: Vec<QuestObjective> = Vec::new();
    for (step, objective) in quest.steps.iter().zip(objectives) {
        let open = objective.state == OBJECTIVE_OPEN;
        lines.retain(|line| line.id != step.line);
        lines.push(QuestObjective {
            id: step.line,
            ..objective
        });
        if open {
            break;
        }
    }
    lines
}
