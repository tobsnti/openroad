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

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;
    use packets::agent::guild::GuildData;

    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::npc_dialog::model::GUILD;
    use crate::plugins::hud::npc_dialog::ui::DialogLine;
    use crate::plugins::hud::player_mini_info::PlayerVitals;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::window_smoke::hud_app;

    #[test]
    fn the_npc_names_the_abilities_they_have() {
        let says = |has| speech(has, &ClientUiStrings::default());
        assert!(says(NONE).starts_with("Currently there is no additional mercenary ability."));
        assert!(says(MERCENARY_HIT).contains(" is [Accuracy/parry rate increase]."));
        let two = says(MERCENARY_DEFENCE | MERCENARY_HEALTH);
        assert!(two.contains(" are [Defense power increase]/ [Life increase]."));
    }

    /// The HUD while the master of a guild of `level` talks to the NPC of the unique id 7.
    fn talking(level: u8) -> App {
        let mut app = hud_app();
        let world = app.world_mut();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![GUILD],
        });
        world.resource_mut::<PlayerVitals>().name = "Master".into();
        world.resource_mut::<GuildRoster>().data = Some(GuildData { level, ..record() });
        app.update();
        app
    }

    /// Clicks the line of the NPC's window that reads `label`, and tells what follows from it.
    fn click(app: &mut App, label: &str) -> (Vec<GuildAction>, Vec<Refusal>) {
        let world = app.world_mut();
        let mut lines = world.query_filtered::<(Entity, &Text), With<DialogLine>>();
        let mut lines = lines.iter(world);
        let (entity, _) = lines
            .find(|(_, text)| text.contains(label))
            .expect("the line");
        world.trigger(Activate { entity });
        // The window follows its page a frame later.
        app.update();
        app.update();
        let world = app.world_mut();
        let mut actions = world.resource_mut::<Messages<GuildAction>>();
        let actions = actions.drain().collect();
        let mut refusals = world.resource_mut::<Messages<Refusal>>();
        (actions, refusals.drain().collect())
    }

    #[test]
    fn the_page_is_for_a_guild_of_level_4() {
        for (level, opens, refused) in [
            (3, false, vec![Refusal::Guild(GUILD_TOO_LOW_FOR_ABILITIES)]),
            (4, true, vec![]),
        ] {
            let mut app = talking(level);
            assert_eq!(click(&mut app, "mercenary"), (vec![], refused), "{level}");
            let page = app.world().resource::<NpcDialogState>();
            let is_open = matches!(
                page,
                NpcDialogState::Open {
                    page: DialogPage::Mercenaries,
                    ..
                }
            );
            assert_eq!(is_open, opens, "{level}");
        }
    }

    #[test]
    fn a_line_asks_for_its_ability_unless_they_cannot_get_it() {
        let mut app = talking(4);
        click(&mut app, "mercenary");
        let asks = |ability| (vec![GuildAction::Strengthen { npc: 7, ability }], vec![]);
        let reads = |code| (vec![], vec![Refusal::Guild(code)]);
        let two = MERCENARY_ATTACK | MERCENARY_HIT;
        for (has, line, follows) in [
            (NONE, "3. ", asks(MERCENARY_HIT)),
            (MERCENARY_HIT, "3. ", reads(GUILD_HAS_THE_ABILITY)),
            (two, "4. ", reads(GUILD_TWO_ABILITIES)),
            (two, "5. ", asks(NONE)),
            (NONE, "5. ", (vec![], vec![])),
        ] {
            let mut roster = app.world_mut().resource_mut::<GuildRoster>();
            roster.data.as_mut().expect("the guild").mercenary_attr = has;
            app.update();
            assert_eq!(click(&mut app, line), follows, "{line}for {has}");
        }
        let log = app.world().resource::<SystemMessageLog>();
        let told = |text: &str| log.iter().any(|line| line.text.starts_with(text));
        assert!(told("There is no added mercenary ability"));
    }
}
