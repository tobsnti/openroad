//! The tools of quests: an item that the character uses to get what a quest asks for.
//!
//! Idea: a tool calls monsters that drop the pieces ([`super::gather`]), or gives one by
//! chance: at once, when a monster has stepped into it ([`super::snare`]), or when the
//! character has worked with it for some seconds. Whatever it does meanwhile, even a teleport,
//! does not matter: only the player stops the work [F OpenVSRO, e404152d5]. Some get the
//! character another tool.

use std::collections::BTreeMap;

use packets::agent::inventory::ITEM_USE_ERROR_QUEST;
use packets::agent::quest::{
    QuestGatheringBegin, QuestGatheringCancelRequest, QuestGatheringCancelResponse, QuestNotice,
};

use super::catch::{self, NO_TARGET};
use super::foe::come_up;
use super::{journal, party, quest, snare, trial, turns};
use crate::features::combat::api::stands;
use crate::features::inventory::api::{held, stow, take, tell_given, tell_left, GIVEN};
use crate::quests::{Foe, Goal, Quest, Tool};
use crate::registrar::{Phases, Registrar};
use crate::store::{Item, Position};
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::distance;
use crate::world::{Player, Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Tools>();
    r.item_tells((3, 3, 9, 0), may, used);
    r.snares(may, used);
    r.handle(stop, Phases::GAME);
    r.on_kill(turns_into_a_piece);
    r.on_kill(shares);
    r.on_kill(|world, _, uid| forget(world, uid));
    r.on_dismiss(forget);
    r.on_items(found);
    r.timer(Stage::Timers, tick);
}

/// How far from the character the monsters that it calls come up, at least and at most
/// [F OpenVSRO, e404152d5].
const AROUND: [f32; 2] = [20.0, 100.0];

/// They leave after five minutes. In the original some never do [F OpenVSRO, e404152d5].
const STAYS: u64 = 5 * 60 * STEPS_PER_SECOND;

/// What the client shows of a tool that cannot be used, where its quest has no words for
/// it, and of a full bag [V PK2].
const CANNOT: &str = "UIIT_MSG_QUEST_ERR_CANNOT_USE_ITEM";
const FULL: &str = "UIIT_MSG_STRGERR_INVENTORY_FULL";

#[derive(Default)]
struct Tools {
    /// The work of the characters, by their ids in the store.
    works: BTreeMap<u32, Work>,
    /// The monsters that were called, by their unique ids.
    called: BTreeMap<u32, Called>,
}

struct Work {
    quest: u32,
    tool: u32,
    /// The step at which it is done.
    ends: u64,
}

struct Called {
    /// The id of the character that did.
    by: u32,
    /// The step at which it leaves.
    leaves: u64,
}

/// The tools that the character `uid` uses for what its quests still ask for, as long as it needs
/// more pieces, with these.
fn in_use(world: &World, uid: u32) -> impl Iterator<Item = (&Quest, &Tool)> {
    let open = journal::open(world, uid);
    open.flat_map(move |(quest, goal)| {
        let player = world.player(uid);
        let tools = goal.tools().filter(move |tool| {
            player.is_some_and(|player| lacks(&player.character.bag, goal, tool))
        });
        tools.map(move |tool| (quest, tool))
    })
}

/// Whether who has this `bag` needs more of what the `tool` gets it for the `goal`. It needs none
/// for another tool whose own piece it has already.
fn lacks(bag: &[Item], goal: &Goal, tool: &Tool) -> bool {
    let mut next = goal.tools().filter(|next| next.takes.contains(&tool.piece));
    tool.most.is_none_or(|most| held(bag, tool.piece) < most)
        && next.all(|next| lacks(bag, goal, next))
}

/// Whether the `tool` works at this `place`.
fn works(tool: &Tool, place: Position) -> bool {
    let mut places = tool.places.iter();
    tool.places.is_empty() || places.any(|(there, reach)| distance(place, *there) <= *reach)
}

/// The tool that `item` is for the character `uid` as long as it needs more pieces, and the quest
/// that asks for them. At each place that can be another one.
fn needed(world: &World, uid: u32, item: u32) -> Option<(&Quest, &Tool)> {
    let place = world.player(uid)?.character.position;
    let its = in_use(world, uid).filter(|(_, tool)| tool.item == item);
    its.min_by_key(|(_, tool)| !works(tool, place))
}

/// Whether the tool `item` is gone when the character `uid` uses it now, or the key of what its
/// client shows if it cannot be used.
fn can(world: &World, uid: u32, item: u32) -> Result<bool, &str> {
    if let Some(opens) = party::opens(world, uid, item) {
        return opens.map(|()| false);
    }
    let player = world.player(uid).ok_or(CANNOT)?;
    let character = &player.character;
    let skill = world.refdata().skill_of_item(item);
    if skill.is_some_and(|skill| trial::stands(world, uid, skill).is_some()) {
        return snare::fits(world, uid, item).map(|()| true);
    }
    let Some((quest, tool)) = needed(world, uid, item) else {
        let quests = world.refdata().quests().iter();
        let taken = quests.filter(|quest| journal::state(world, uid, quest.id).is_some());
        let mut tools = taken.flat_map(Quest::tools);
        let tool = tools.find(|tool| tool.item == item);
        return Err(tool
            .and_then(|tool| tool.enough.as_deref())
            .unwrap_or(CANNOT));
    };
    let tools = world.state::<Tools>();
    let mut called = tools.called.values();
    // Who still has the tool would call one monster after the other.
    let waits = tool.stays() && called.any(|called| called.by == character.id);
    if waits || !tool.slain.is_empty() || tools.works.contains_key(&character.id) {
        return Err(CANNOT);
    }
    let alone = tool.alone.as_deref();
    if let Some(alone) = alone.filter(|_| !turns::suits(world, uid, quest)) {
        return Err(alone);
    }
    if !works(tool, character.position) {
        return Err(tool.elsewhere.as_deref().unwrap_or(CANNOT));
    }
    if tool
        .takes
        .iter()
        .any(|item| held(&character.bag, *item) == 0)
    {
        return Err(CANNOT);
    }
    if let Some((monsters, reach)) = &tool.on {
        let target = world.selected(player.session).ok_or(NO_TARGET)?;
        let monster = world.monster(target).ok_or(NO_TARGET)?.ref_id;
        let (there, _) = stands(world, uid, target).ok_or(NO_TARGET)?;
        if distance(character.position, there) > *reach {
            return Err(CANNOT);
        }
        if !monsters.contains(&monster) {
            return Err(tool.elsewhere.as_deref().unwrap_or(CANNOT));
        }
    }
    if tool.calls.is_empty() && character.free_slots().next().is_none() {
        return Err(tool.no_room.as_deref().unwrap_or(FULL));
    }
    snare::fits(world, uid, item)?;
    Ok(!tool.stays())
}

/// Whether one of the tools `item` is gone when the character `uid` uses it now. If it
/// cannot, its client is told why. A trap is thrown here, for that says whether it is gone.
fn may(world: &mut World, uid: u32, item: u32) -> Result<bool, u16> {
    if let Some(thrown) = catch::throw(world, uid, item) {
        return thrown;
    }
    let text = match can(world, uid, item) {
        Ok(gone) => return Ok(gone),
        Err(text) => text.to_owned(),
    };
    tell(world, uid, Some(text));
    Err(ITEM_USE_ERROR_QUEST)
}

/// The character `uid` used the tool `item`, begins to work with it, lays it on the ground or goes
/// into a trial with it.
fn used(world: &mut World, uid: u32, item: u32) {
    if party::used(world, uid, item) || snare::lay(world, uid, item) {
        return;
    }
    let (Some((quest, tool)), Some(player)) = (needed(world, uid, item), world.player(uid)) else {
        return;
    };
    let (quest, seconds) = (quest.id, tool.seconds);
    if seconds == 0 {
        done(world, uid, item, 0);
        return;
    }
    let (character, session) = (player.character.id, player.session);
    let work = Work {
        quest,
        tool: item,
        ends: world.steps() + u64::from(seconds) * STEPS_PER_SECOND,
    };
    world.state_mut::<Tools>().works.insert(character, work);
    world.send(session, QuestGatheringBegin { quest, seconds }.into());
}

/// The `monster` has stepped into what the character `uid` laid with the `skill` of a tool.
/// Whether that gives it something.
pub(super) fn sprung(world: &mut World, uid: u32, skill: u32, monster: u32) -> bool {
    let refdata = world.refdata();
    let model = world.monster(monster).map(|monster| monster.ref_id);
    let prey = model.and_then(|model| refdata.monster(model));
    let prey = prey.map_or(0, |prey| prey.level);
    let level = world.player(uid).map_or(0, |player| player.character.level);
    let item = in_use(world, uid)
        .map(|(_, tool)| tool.item)
        .find(|item| refdata.skill_of_item(*item) == Some(skill));
    item.is_some_and(|item| done(world, uid, item, prey.saturating_sub(level)))
}

/// The character `killer` killed `monster`, and with that one of the tools that go with such kills
/// is a piece: that of who is next in turn and has one.
fn turns_into_a_piece(world: &mut World, killer: u32, monster: u32) {
    let Some(monster) = world.monster(monster) else {
        return;
    };
    let (monster, rarity) = (monster.ref_id, monster.data.rarity & 0x0F);
    let turned = |goal: &Goal| {
        let mut tools = goal.tools();
        let tool = tools.find(|tool| {
            tool.slain.contains(&monster) && tool.rarity.is_none_or(|asked| asked == rarity)
        });
        tool.map(|tool| tool.item)
    };
    for (id, hunters) in turns::in_turn(world, killer, |goal| turned(goal).is_some()) {
        let mut goals = quest(world, id).into_iter().flat_map(|quest| &quest.goals);
        let Some(item) = goals.find_map(turned) else {
            continue;
        };
        let bag = |uid: u32| world.player(uid).map(|player| &player.character.bag);
        let has = |uid: &u32| bag(*uid).is_some_and(|bag| held(bag, item) > 0);
        let Some(uid) = hunters.into_iter().find(has) else {
            continue;
        };
        if done(world, uid, item, 0) {
            lose(world, uid, item);
            turns::had_turn(world, id, uid);
        }
    }
}

/// The character `killer` killed `monster`, and with that everybody in its party who needs one has
/// a piece, if it was called with a tool that shares them.
fn shares(world: &mut World, killer: u32, monster: u32) {
    let Some(monster) = world.monster(monster).map(|monster| monster.ref_id) else {
        return;
    };
    let called = |tool: &&Tool| {
        let mut calls = tool.calls.iter();
        tool.shared && calls.any(|(model, _)| *model == monster)
    };
    let asks = |goal: &Goal| goal.tools().any(|tool| called(&tool));
    for (id, hunters) in turns::in_turn(world, killer, asks) {
        for uid in hunters {
            let piece = in_use(world, uid)
                .filter(|(quest, _)| quest.id == id)
                .map(|(_, tool)| tool)
                .find(called)
                .map(|tool| tool.piece);
            if let Some(piece) = piece {
                find(world, uid, piece);
            }
        }
    }
}

/// What the character `uid` used the tool `item` for comes, if it still needs that, on a monster
/// that is so many levels `above` it. Whether it gets something.
fn done(world: &mut World, uid: u32, item: u32, above: u8) -> bool {
    let Some(tool) = needed(world, uid, item).map(|(_, tool)| tool.clone()) else {
        return false;
    };
    if !tool.calls.is_empty() {
        call(world, uid, &tool.calls, AROUND);
        return false;
    }
    let Some(player) = world.player(uid) else {
        return false;
    };
    if player.character.free_slots().next().is_none() {
        tell(world, uid, tool.no_room.or(Some(FULL.to_owned())));
        return false;
    }
    let dice = world.chance().u8(..100);
    let harder = tool.harder.saturating_mul(above);
    let chance = tool.chance.saturating_sub(harder);
    let bad = tool
        .bad
        .filter(|bad| dice < chance.saturating_add(bad.chance));
    let (found, told) = match bad {
        _ if dice < chance => (tool.piece, tool.gained),
        Some(bad) => (bad.item, bad.told),
        None => {
            tell(world, uid, tool.failed);
            return false;
        }
    };
    let has = find(world, uid, found);
    if has {
        for item in tool.takes {
            lose(world, uid, item);
        }
        tell(world, uid, told);
    }
    has
}

/// The character `uid` has one of the item `item` less.
fn lose(world: &mut World, uid: u32, item: u32) {
    let Some(session) = world.session_of(uid) else {
        return;
    };
    for left in take(world, uid, item, 1) {
        tell_left(world, session, &left, 0);
    }
}

/// The character `uid` has a piece more of `item`, if its bag has room for that.
pub(super) fn find(world: &mut World, uid: u32, item: u32) -> bool {
    let Some(session) = world.session_of(uid) else {
        return false;
    };
    let held = stow(world, uid, Item::one(0, item), GIVEN);
    if let Ok(held) = &held {
        tell_given(world, session, held);
    }
    held.is_ok()
}

/// The character `uid` has `more` of the item `ref_id` in its bag, or fewer. Of a tool that it
/// got it may read what that is for.
fn found(world: &mut World, uid: u32, ref_id: u32, more: i32) {
    let tool = needed(world, uid, ref_id).filter(|_| more > 0);
    let text = tool.and_then(|(_, tool)| tool.found.clone());
    tell(world, uid, text);
}

/// The monsters `models` come up so far `away` from the character `uid`, so many of each.
pub(super) fn call(world: &mut World, uid: u32, models: &[(u32, u8)], away: [f32; 2]) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let (by, place) = (player.character.id, player.character.position);
    let leaves = world.steps() + STAYS;
    for &(model, count) in models {
        let foe = Foe {
            model,
            place: Some(place),
            away,
        };
        for _ in 0..count {
            let monster = come_up(world, place.layer, &foe);
            let called = &mut world.state_mut::<Tools>().called;
            called.insert(monster, Called { by, leaves });
        }
    }
}

/// A monster is no more that a tool may have called.
fn forget(world: &mut World, monster: u32) {
    world.state_mut::<Tools>().called.remove(&monster);
}

/// The monsters whose time is up leave, and who is done with its work gets what comes of
/// it, on its way to another place not before it is there.
fn tick(world: &mut World) {
    let now = world.steps();
    let called = world.state::<Tools>().called.iter();
    let gone = called.filter(|(_, called)| called.leaves <= now);
    let gone: Vec<u32> = gone.map(|(monster, _)| *monster).collect();
    for monster in gone {
        world.dismiss(monster);
    }
    let works = world.state::<Tools>().works.iter();
    let due = works.filter(|(_, work)| work.ends <= now);
    let due: Vec<(u32, u32)> = due.map(|(by, work)| (*by, work.tool)).collect();
    for (by, tool) in due {
        let its = |player: &(u32, &Player)| player.1.character.id == by;
        let Some(uid) = world.players().find(its).map(|(uid, _)| uid) else {
            continue;
        };
        world.state_mut::<Tools>().works.remove(&by);
        done(world, uid, tool, 0);
    }
}

/// 0x70DB: the player stops the work for a quest. The tool is gone all the same.
fn stop(
    world: &mut World,
    session: SessionId,
    request: QuestGatheringCancelRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let quest = request.quest;
    let answer = match journal::state(world, uid, quest) {
        Some(_) => QuestGatheringCancelResponse::Cancelled { quest },
        None => QuestGatheringCancelResponse::Refused { code: 2 },
    };
    let character = world.player(uid).map(|player| player.character.id);
    let works = &mut world.state_mut::<Tools>().works;
    works.retain(|by, work| Some(*by) != character || work.quest != quest);
    world.send(session, answer.into());
    Ok(())
}

/// The client of the character `uid` shows the `text`, if there is one.
pub(super) fn tell(world: &mut World, uid: u32, text: Option<String>) {
    if let (Some(text), Some(session)) = (text, world.session_of(uid)) {
        world.send(session, QuestNotice { text }.into());
    }
}
