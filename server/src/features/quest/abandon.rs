//! A character gives up a quest that it took, by a button of its journal.

use packets::agent::quest::{
    QuestAbandonRequest, QuestAbandonResponse, ABANDON_TALKING, QUEST_UPDATE_ABANDON,
};

use super::gather::hand_in;
use super::{journal, quest};
use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(abandon, Phases::GAME);
}

/// 0x70D9: what the character gathered for the quest goes with it, and its NPC offers
/// it again. Not while it talks to an NPC. For a quest it has not taken there is no
/// answer.
fn abandon(
    world: &mut World,
    session: SessionId,
    request: QuestAbandonRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let id = request.quest;
    journal::state(world, uid, id).ok_or(Reason::NotHandled)?;
    if talk::partner(world, uid).is_some() {
        let code = ABANDON_TALKING;
        world.send(session, QuestAbandonResponse::Refused { code }.into());
        return Ok(());
    }
    world.send(
        session,
        QuestAbandonResponse::Abandoned { quest: id }.into(),
    );
    let goals = quest(world, id).into_iter().flat_map(|quest| &quest.goals);
    let items: Vec<u32> = goals.filter_map(|goal| goal.item).collect();
    hand_in(world, uid, &items);
    journal::leave(world, uid, id, QUEST_UPDATE_ABANDON);
    Ok(())
}
