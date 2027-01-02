//! The reward of a quest: its NPC pays for it once.

use packets::agent::quest::{
    QuestNotice, QuestRewardOffer, QuestRewardRequest, QuestRewardResponse, QUEST_FINISHED,
};

use super::gather::{hand_in, lose, things};
use super::talk::{matter_with, Matter};
use super::{hearts, journal, quest};
use crate::features::inventory::api::{give as give_item, tell_gold};
use crate::features::progress::api::{gain, gain_skill_points};
use crate::quests::{Quest, Stack};
use crate::registrar::{Phases, Registrar};
use crate::store::Item;
use crate::talk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(claim, Phases::GAME);
}

/// The client of the character `uid` shows what the quest `id` gives, which it
/// knows itself, and what its NPC says to that.
pub(super) fn show(world: &mut World, uid: u32, id: u32, words: Option<String>) {
    let Some(session) = world.session_of(uid) else {
        return;
    };
    let offer = QuestRewardOffer {
        quest: id,
        unused: 4,
        text: words.unwrap_or_default(),
    };
    world.send(session, offer.into());
}

/// Whether the bag of the character `uid` has as many free slots as what the quest
/// `id` gives takes. What it gathered for the quest is still in it
/// [F OpenVSRO, e404152d5].
pub(super) fn has_room(world: &World, uid: u32, id: u32) -> bool {
    let (Some(player), Some(quest)) = (world.player(uid), quest(world, id)) else {
        return false;
    };
    let slots = gifts(world, uid, quest).len() + usize::from(!quest.choice.is_empty());
    player.character.free_slots().count() >= slots
}

/// The items that the character `uid` gets for the `quest`, whatever it chooses.
fn gifts(world: &World, uid: u32, quest: &Quest) -> Vec<Stack> {
    let refdata = world.refdata();
    let country = world
        .player(uid)
        .and_then(|player| refdata.country(player.character.ref_id));
    let is_own = |item| refdata.item(item).and_then(|row| row.country()) == country.map(u32::from);
    let gifts = quest
        .items
        .iter()
        .filter(|(item, _)| !quest.own_country || is_own(*item));
    gifts.copied().collect()
}

/// The quest `id` of the character `uid` is over, without a reward to show.
pub(super) fn settle(world: &mut World, uid: u32, id: u32) {
    if let Some(npc) = talk::partner(world, uid) {
        let request = QuestRewardRequest {
            quest: id,
            chosen: Vec::new(),
        };
        let _ = pay(world, uid, npc, &request);
    }
    talk::dismiss(world, uid);
}

/// 0x7515: the character takes the reward. The talk ends, whether it gets it or
/// not.
fn claim(world: &mut World, session: SessionId, request: QuestRewardRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let npc = talk::partner(world, uid).ok_or(Reason::NotHandled)?;
    let paid = match hearts::is_its(world, request.quest) {
        true => hearts::trade(world, uid, npc),
        false => pay(world, uid, npc, &request),
    };
    let answer = match paid {
        Ok(()) => QuestRewardResponse::Given,
        Err(code) => QuestRewardResponse::Refused { code },
    };
    talk::dismiss(world, uid);
    world.send(session, answer.into());
    Ok(())
}

// Why there is no reward, in the original's codes [F OpenVSRO, e404152d5].
pub(super) const NO_SUCH_QUEST: u8 = 1;
const WRONG_CHOICE: u8 = 2;

/// Pays the character `uid` for the quest it names, which is over with that. What
/// it has for the quest is gone before. The original pays for any quest the client
/// names; here it has to be done, and `npc` the one that pays for it. A bag that has
/// become too full since the offer is no reason to take what was gathered, which
/// the original does all the same.
fn pay(world: &mut World, uid: u32, npc: u32, request: &QuestRewardRequest) -> Result<(), u8> {
    let id = request.quest;
    let due = matter_with(world, uid, id).filter(|(_, matter)| *matter == Matter::Reward);
    let (quest, _) = due.ok_or(NO_SUCH_QUEST)?;
    if !has_room(world, uid, id) {
        return Err(NO_SUCH_QUEST);
    }
    let mut items = gifts(world, uid, quest);
    match (&quest.choice[..], &request.chosen[..]) {
        ([], []) => {}
        (choice, [chosen]) => {
            let mut choice = choice.iter();
            let chosen = choice.find(|(item, _)| item == chosen);
            items.push(*chosen.ok_or(WRONG_CHOICE)?);
        }
        _ => return Err(WRONG_CHOICE),
    }
    give(world, uid, npc, id, &items);
    Ok(())
}

/// The quest `id` of the character `uid` is over where that is, without an NPC.
pub(super) fn give_here(world: &mut World, uid: u32, id: u32) {
    let items = quest(world, id).map(|quest| gifts(world, uid, quest));
    give(world, uid, uid, id, &items.unwrap_or_default());
}

/// The character `uid` gets the `gold` and the experience and skill experience `earned`, from
/// `origin`.
pub(super) fn earn(world: &mut World, uid: u32, origin: u32, gold: u64, earned: [u32; 2]) {
    let [exp, skill_exp] = earned;
    if exp > 0 || skill_exp > 0 {
        gain(world, uid, origin, exp, skill_exp);
    }
    let Some(player) = world.player_mut(uid).filter(|_| gold > 0) else {
        return;
    };
    player.character.gold += gold;
    tell_gold(world, uid, 1);
}

/// The character `uid` gets the `items` and all else that the quest `id` gives, from `origin`. The
/// quest is over with that, and what the character has for it is gone. Of what it had before, it
/// keeps what was not asked for.
fn give(world: &mut World, uid: u32, origin: u32, id: u32, items: &[Stack]) {
    let Some(quest) = quest(world, id) else {
        return;
    };
    let (gold, earned) = (quest.gold, [quest.exp, quest.skill_exp]);
    let (skill_points, shrine_points) = (quest.skill_points, quest.shrine_points);
    let (berserk_level, blue, trades) = (quest.berserk_level, quest.blue, quest.trades());
    let told = quest
        .visits()
        .filter(|way| quest.steps.is_empty() && quest.payers.contains(&way.npc))
        .find_map(|way| way.told.last())
        .cloned();
    let things = things(world, uid, id);
    hand_in(world, uid, &things);
    for &(item, count) in items {
        let item = Item {
            blue,
            ..Item::new(0, item, count)
        };
        let _ = give_item(world, uid, item);
    }
    earn(world, uid, origin, gold, earned);
    if skill_points > 0 {
        gain_skill_points(world, uid, skill_points, 1);
    }
    if let Some((shrine, points)) = shrine_points {
        world.gave_shrine_points(uid, shrine, points);
    }
    if berserk_level > 0 {
        world.gave_berserk_level(uid, berserk_level);
    }
    journal::finish(world, uid, id);
    for (item, count) in trades {
        lose(world, uid, item, count);
    }
    let Some(session) = world.session_of(uid) else {
        return;
    };
    let over = QuestNotice {
        text: QUEST_FINISHED.to_owned(),
    };
    world.send(session, over.into());
    if let Some(text) = told {
        world.send(session, QuestNotice { text }.into());
    }
}
