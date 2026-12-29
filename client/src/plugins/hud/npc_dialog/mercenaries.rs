//! What the master of a guild gives all of its mercenaries at an NPC for guilds: two abilities out
//! of four, or none again.
//!
//! Idea: a page of the NPC's window ([`DialogPage::Mercenaries`]). The NPC names the abilities
//! they have, and each of the [`LINES`] under it asks the server for one at once; what they have
//! then comes with the guild's record, and the page is written anew [F OpenVSRO, e404152d5:
//! `CIF_NPCTalk::ShowGuildSoldierAbilityMenu`].

use bevy::prelude::*;
use packets::agent::guild_mercenary::{
    MERCENARY_ATTACK, MERCENARY_DEFENCE, MERCENARY_HEALTH, MERCENARY_HIT,
};

use super::guild::GuildLine;
use super::model::{DialogPage, NpcDialogState};
use crate::plugins::error_text::{
    Refusal, Shown, GUILD_HAS_THE_ABILITY, GUILD_TOO_LOW_FOR_ABILITIES, GUILD_TWO_ABILITIES,
};
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::textdata::ClientUiStrings;

/// The first level whose mercenaries can have abilities, and how many they can.
pub const FIRST_LEVEL: u8 = 4;
const MOST: u32 = 2;

/// Takes away all abilities.
const NONE: u8 = 0;

/// The lines of the page, from the top.
pub const LINES: [GuildLine; 5] = [
    GuildLine::Strengthen(MERCENARY_DEFENCE),
    GuildLine::Strengthen(MERCENARY_ATTACK),
    GuildLine::Strengthen(MERCENARY_HIT),
    GuildLine::Strengthen(MERCENARY_HEALTH),
    GuildLine::Strengthen(NONE),
];

/// What the line for `ability` reads: the key, and what to show without one. For none it names ten
/// times the points that the original's server takes [F OpenVSRO, e404152d5:
/// CGuild::GetMercenaryAttrCost], and ours.
pub fn label(ability: u8) -> (&'static str, &'static str) {
    match ability {
        MERCENARY_DEFENCE => (
            "UIIT_CTL_GUILD_SOLDIER_ABILITY_DEFENSE",
            "Defense power increase (500,000 gold/50,000 GP)",
        ),
        MERCENARY_ATTACK => (
            "UIIT_CTL_GUILD_SOLDIER_ABILITY_ATTACK",
            "Attack power increase (500,000 gold/50,000 GP)",
        ),
        MERCENARY_HIT => (
            "UIIT_CTL_GUILD_SOLDIER_ABILITY_HIT",
            "Accuracy/parry rate increase (500,000 gold/50,000 GP)",
        ),
        MERCENARY_HEALTH => (
            "UIIT_CTL_GUILD_SOLDIER_ABILITY_HEALTH",
            "Life increase (500,000 gold/50,000 GP)",
        ),
        _ => (
            "UIIT_CTL_GUILD_SOLDIER_ABILITY_INITIALIZE",
            "Guild mercenary ability reset (500,000 gold/ 100,000 GP)",
        ),
    }
}

/// The name of each ability.
const NAMES: [(u8, &str, &str); 4] = [
    (
        MERCENARY_DEFENCE,
        "UIIT_MSG_GUILD_SOLDIER_ABILITY_DEFENSE",
        "Defense power increase",
    ),
    (
        MERCENARY_ATTACK,
        "UIIT_MSG_GUILD_SOLDIER_ABILITY_ATTACK",
        "Attack power increase",
    ),
    (
        MERCENARY_HIT,
        "UIIT_MSG_GUILD_SOLDIER_ABILITY_HIT",
        "Accuracy/parry rate increase",
    ),
    (
        MERCENARY_HEALTH,
        "UIIT_MSG_GUILD_SOLDIER_ABILITY_HEALTH",
        "Life increase",
    ),
];

/// What the NPC says to the master of a guild whose mercenaries have the abilities `has`.
pub fn speech(has: u8, ui: &ClientUiStrings) -> String {
    let names = NAMES.iter().filter(|(ability, ..)| has & ability != 0);
    let names = names.map(|(_, key, english)| ui.get_or(key, english));
    let names: Vec<&str> = names.collect();
    let (key, english) = match names.len() {
        0 => (
            "UIIT_MSG_GUILD_SOLDIER_ABILITY_ZERO",
            "Currently there is no additional mercenary ability. Mercenary can possess maximum 2 \
             additional abilities.",
        ),
        1 => (
            "UIIT_MSG_GUILD_SOLDIER_ABILITY_ONE",
            "Currently additional mercenary ability is [%s]. Mercenary can possess maximum 2 \
             additional abilities.",
        ),
        _ => (
            "UIIT_MSG_GUILD_SOLDIER_ABILITY_TWO",
            "Currently additional mercenary abilities are [%s]/ [%s]. Mercenary can possess \
             maximum 2 additional abilities.",
        ),
    };
    format_template(ui.get_or(key, english), &names)
}

const NOTHING_TO_TAKE: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILD_SOLDIER_ABILITY_INITIALIZE_ERROR",
    "There is no added mercenary ability, so cannot be reset.",
);

/// Turns the page for a guild that is of the level for it, and asks the server for an ability,
/// unless the mercenaries cannot get it.
pub fn on_mercenary_line(
    mut lines: MessageReader<GuildLine>,
    mut dialog: ResMut<NpcDialogState>,
    ids: Query<&NetworkId>,
    roster: Res<GuildRoster>,
    mut actions: MessageWriter<GuildAction>,
    mut refusals: MessageWriter<Refusal>,
    mut news: NewsTeller,
) {
    let mut refuse = |code| {
        refusals.write(Refusal::Guild(code));
    };
    for line in lines.read() {
        let Some(guild) = &roster.data else {
            continue;
        };
        let has = guild.mercenary_attr;
        match *line {
            GuildLine::Mercenaries if guild.level < FIRST_LEVEL => {
                refuse(GUILD_TOO_LOW_FOR_ABILITIES)
            }
            GuildLine::Mercenaries => {
                if let NpcDialogState::Open { page, .. } = &mut *dialog {
                    *page = DialogPage::Mercenaries;
                }
            }
            GuildLine::Strengthen(NONE) if has == NONE => {
                news.tell(News(NOTHING_TO_TAKE, Vec::new()))
            }
            GuildLine::Strengthen(ability) if has & ability != 0 => refuse(GUILD_HAS_THE_ABILITY),
            GuildLine::Strengthen(ability) if ability != NONE && has.count_ones() >= MOST => {
                refuse(GUILD_TWO_ABILITIES)
            }
            GuildLine::Strengthen(ability) => {
                let npc = dialog.npc().and_then(|npc| ids.get(npc).ok());
                let asks = npc.map(|npc| GuildAction::Strengthen {
                    npc: npc.0,
                    ability,
                });
                actions.write_batch(asks);
            }
            _ => {}
        }
    }
}
