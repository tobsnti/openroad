//! The reward of a quest: the NPC that gave the quest pays for it once.

use packets::agent::quest::{
    QuestNotice, QuestRewardOffer, QuestRewardRequest, QuestRewardResponse, QUEST_FINISHED,
};

use super::gather::hand_in;
use super::journal::{self, DONE};
use super::{quest, text, Text};
use crate::features::inventory::api::tell_gold;
use crate::features::progress::api::{gain, gain_skill_points};
use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(claim, Phases::GAME);
}

/// The client of the character `uid` shows what the quest `id` gives, which it
/// knows itself.
pub(super) fn show(world: &mut World, uid: u32, id: u32) {
    let (Some(session), Some(quest)) = (world.session_of(uid), quest(world, id)) else {
        return;
    };
    let offer = QuestRewardOffer {
        quest: id,
        unused: 4,
        text: text(quest, Text::Reward),
    };
    world.send(session, offer.into());
}

/// 0x7515: the character takes the reward. The talk ends, whether it gets it or
/// not.
fn claim(world: &mut World, session: SessionId, request: QuestRewardRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let npc = talk::partner(world, uid).ok_or(Reason::NotHandled)?;
    let answer = match pay(world, uid, npc, &request) {
        Ok(()) => QuestRewardResponse::Given,
        Err(code) => QuestRewardResponse::Refused { code },
    };
    talk::dismiss(world, uid);
    world.send(session, answer.into());
    Ok(())
}

// Why there is no reward, in the original's codes [F OpenVSRO, e404152d5].
const NO_SUCH_QUEST: u8 = 1;
const WRONG_CHOICE: u8 = 2;

/// Pays the character `uid` for the quest it names, which is over with that. What
/// it gathered for it is gone before. The original pays for any quest the client
/// names; here it has to be done, and `npc` the one that gave it.
fn pay(world: &mut World, uid: u32, npc: u32, request: &QuestRewardRequest) -> Result<(), u8> {
    let id = request.quest;
    let quest = quest(world, id).ok_or(NO_SUCH_QUEST)?;
    let gave_it = world.npc(npc).is_some_and(|npc| npc.ref_id == quest.npc);
    if !gave_it || journal::state(world, uid, id) != Some(DONE) {
        return Err(NO_SUCH_QUEST);
    }
    // None of the quests has items to choose from.
    if !request.chosen.is_empty() {
        return Err(WRONG_CHOICE);
    }
    let (gold, exp, skill_exp) = (quest.gold, quest.exp, quest.skill_exp);
    let skill_points = quest.skill_points;
    let items = quest.goals.iter().filter_map(|goal| goal.item);
    let items: Vec<u32> = items.collect();
    hand_in(world, uid, &items);
    gain(world, uid, npc, exp, skill_exp);
    let player = world.player_mut(uid).ok_or(NO_SUCH_QUEST)?;
    player.character.gold += gold;
    let session = player.session;
    tell_gold(world, uid, 1);
    if skill_points > 0 {
        gain_skill_points(world, uid, skill_points, 1);
    }
    journal::finish(world, uid, id);
    let over = QuestNotice {
        text: QUEST_FINISHED.to_owned(),
    };
    world.send(session, over.into());
    Ok(())
}
