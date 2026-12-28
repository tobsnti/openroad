//! The gold that the wars of the guild have brought in. The master asks an NPC for guilds how
//! much it is, and then is asked whether to fetch it [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::guild_war::GuildWarRewardAck;

use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::GuildAction;

/// 0xB114, if the player still talks to the NPC.
pub fn ask_to_fetch(
    mut answers: MessageReader<GuildWarRewardAck>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    mut pending: ResMut<PendingPetition>,
) {
    for gold in answers.read().filter_map(|answer| answer.gold) {
        if let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) {
            let fetch = GuildAction::FetchPrize { npc: id.0, gold };
            pending.0 = Some(Question::Guild(fetch));
        }
    }
}
