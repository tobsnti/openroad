//! A character gives up a quest that it took, by a button of its journal.

use packets::agent::quest::{
    QuestAbandonRequest, QuestAbandonResponse, ABANDON_TALKING, QUEST_UPDATE_ABANDON,
};

use super::gather::{hand_in, things};
use super::{hours, journal};
use crate::registrar::{Phases, Registrar};
use crate::talk;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(abandon, Phases::GAME);
}

/// 0x70D9: what the character has for the quest goes with it, and its NPC offers it
/// again. Not while it talks to an NPC. For a quest it has not taken there is no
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
    give_up(world, uid, id);
    hours::leave_place(world, id);
    Ok(())
}

/// The quest `id` goes from the character `uid`, which is not done with it, and so does what the
/// character has for it.
pub(super) fn give_up(world: &mut World, uid: u32, id: u32) {
    let things = things(world, uid, id);
    hand_in(world, uid, &things);
    journal::leave(world, uid, id, QUEST_UPDATE_ABANDON);
}
