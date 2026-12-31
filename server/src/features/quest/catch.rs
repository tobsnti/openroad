//! The traps of quests: what the character throws at a monster to catch it alive.
//!
//! Idea: whether the trap holds the monster, and what the character leads from then on, is
//! not the quest's ([`World::catch`]). The quest says which monster it is, and how long the
//! character has to bring it to the NPC. Only the end of that time is kept, and only in
//! memory: who goes to another place loses what it leads [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;

use packets::agent::inventory::ITEM_USE_ERROR_QUEST;
use packets::agent::quest::{QuestCatchResult, CATCH_ESCAPED, CATCH_HELD};

use super::tools::tell;
use super::{journal, quest};
use crate::quests::{Goal, Quest, Trap};
use crate::registrar::{CaptiveLost, Catch, Registrar};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Ends>();
    r.on_captive_lost(lost);
    r.on_leave(|world, uid| {
        let ends = &mut world.state_mut::<Ends>().0;
        ends.retain(|(owner, _), _| *owner != uid);
    });
    r.timer(Stage::Timers, tick);
}

/// What the client shows of a trap that is thrown at nothing, or too far [V PK2].
pub(super) const NO_TARGET: &str = "UIIT_SKILL_USE_FAIL_NONESELECTETARGET";
const TOO_FAR: &str = "UIIT_MSG_QUEST_ERR_TOO_FAR_FROM_CATCH_MONSTER";

const MINUTE: u64 = 60 * STEPS_PER_SECOND;

/// The steps at which the time for the captives is over, by the unique ids of the characters
/// that lead them and by their models.
#[derive(Default)]
struct Ends(BTreeMap<(u32, u32), u64>);

/// The trap that `is` it, and its quest.
fn find(world: &World, is: impl Fn(&Trap) -> bool) -> Option<(&Quest, &Trap)> {
    let mut quests = world.refdata().quests().iter();
    quests.find_map(|quest| Some((quest, quest.traps().find(|trap| is(trap))?)))
}

/// The character `uid` uses `item`, a trap of a quest that it took, and throws it at what it
/// has selected. It is gone then, or cannot be thrown, and the client is told why. `None` if
/// it is no such trap.
pub(super) fn throw(world: &mut World, uid: u32, item: u32) -> Option<Result<bool, u16>> {
    let things = |trap: &Trap| trap.supply.things.iter().any(|(thing, _)| *thing == item);
    let (quest, trap) = find(world, things)?;
    journal::state(world, uid, quest.id)?;
    let (quest, trap) = (quest.id, trap.clone());
    let result = match world.catch(uid, trap.monster, trap.captive) {
        Catch::Caught => {
            let ends = world.steps() + u64::from(trap.minutes) * MINUTE;
            world
                .state_mut::<Ends>()
                .0
                .insert((uid, trap.captive), ends);
            journal::time_left(world, uid, quest, Some(trap.minutes));
            journal::changed(world, uid, before(trap.captive, 0));
            CATCH_HELD
        }
        Catch::Escaped => {
            tell(world, uid, Some(trap.escaped));
            CATCH_ESCAPED
        }
        Catch::HasOne => return refuse(world, uid, trap.has_one),
        Catch::OtherMonster => return refuse(world, uid, trap.other),
        Catch::NoTarget => return refuse(world, uid, NO_TARGET.to_owned()),
        Catch::TooFar => return refuse(world, uid, TOO_FAR.to_owned()),
    };
    if let Some(session) = world.session_of(uid) {
        world.send(session, QuestCatchResult { quest, result }.into());
    }
    Some(Ok(true))
}

fn refuse(world: &mut World, uid: u32, why: String) -> Option<Result<bool, u16>> {
    tell(world, uid, Some(why));
    Some(Err(ITEM_USE_ERROR_QUEST))
}

/// How far the character was with a goal before it caught or lost the `captive`: `was` for the
/// one that asks for that, as far as `now` for others.
fn before(captive: u32, was: u32) -> impl Fn(&Goal, u32) -> u32 {
    move |goal, now| match goal.trap() {
        Some(trap) if trap.captive == captive => was,
        _ => now,
    }
}

/// The character `uid` lost the `captive`, or died itself.
fn lost(world: &mut World, uid: u32, captive: u32, why: CaptiveLost) {
    let Some((quest, trap)) = find(world, |trap| trap.captive == captive) else {
        return;
    };
    let text = match why {
        CaptiveLost::Died => trap.died.clone(),
        CaptiveLost::OwnerDied => trap.owner_died.clone(),
    };
    failed(world, uid, (quest.id, captive), text);
}

/// The character `uid` leads the captive for a quest no more, and reads why. It can catch
/// another.
fn failed(world: &mut World, uid: u32, (quest, captive): (u32, u32), why: String) {
    world.state_mut::<Ends>().0.remove(&(uid, captive));
    tell(world, uid, Some(why));
    journal::changed(world, uid, before(captive, 1));
    journal::time_left(world, uid, quest, None);
}

/// Who has ten minutes, five or none left for what it leads reads so.
fn tick(world: &mut World) {
    let now = world.steps();
    let ends = world.state::<Ends>().0.iter();
    let due = ends.filter_map(|(&(uid, captive), ends)| {
        let left = ends.saturating_sub(now);
        let mut marks = [10, 5, 0].into_iter();
        let minutes = marks.find(|minutes| left == u64::from(*minutes) * MINUTE)?;
        Some((uid, captive, minutes))
    });
    let due: Vec<(u32, u32, u32)> = due.collect();
    for (uid, captive, minutes) in due {
        let Some((quest, trap)) = find(world, |trap| trap.captive == captive) else {
            continue;
        };
        let (quest, trap) = (quest.id, trap.clone());
        if minutes == 0 {
            world.part_with(uid, captive);
            failed(world, uid, (quest, captive), trap.over);
            continue;
        }
        journal::time_left(world, uid, quest, Some(minutes));
        let text = if minutes == 5 { trap.five } else { trap.ten };
        tell(world, uid, Some(text));
    }
}

/// The quest `id` of the character `uid` is over, and what it caught for it goes.
pub(super) fn let_go(world: &mut World, uid: u32, id: u32) {
    let traps = quest(world, id).into_iter().flat_map(Quest::traps);
    let captives: Vec<u32> = traps.map(|trap| trap.captive).collect();
    for captive in captives {
        world.state_mut::<Ends>().0.remove(&(uid, captive));
        world.part_with(uid, captive);
    }
}
