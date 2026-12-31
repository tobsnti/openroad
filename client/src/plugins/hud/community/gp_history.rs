//! What the points of the guild went for, as an NPC for guilds tells a member
//! `[F OpenVSRO, e404152d5: CNIFGPHistoryWnd]`.
//!
//! The places are those of `guild_gp.2dt`. **Ours**: the frame is that of the boxes, and the times
//! are in UTC, where the original's are those of the player's computer.

use bevy::prelude::*;

use packets::agent::guild_leadership::{GuildGpHistoryEntry, GuildGpHistoryResponse};
use packets::agent::siege_request::{SiegeDone, SiegeResponse};

use crate::plugins::error_text::Refusal;
use crate::plugins::hud::community::page::ROW_PITCH;
use crate::plugins::hud::game_window::spawn_blacksquare;
use crate::plugins::hud::modal_dialog::{close_box, plate_node, Area, BoxBuilder, BoxPlan};
use crate::plugins::hud::npc_dialog::guild::AtNpc;
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::NetworkId;
use crate::util::date::civil;

const PLAN: BoxPlan = BoxPlan {
    size: (464.0, 311.0),
    title: (10.0, 11.0, 443.0, 12.0),
    title_text: ("UIIT_STT_GUILD_GP_HISTORY", "GP Usage History"),
    confirm: (194.0, 267.0, 76.0, 24.0),
    cancel: None,
};
const PLATE: Area = (19.0, 47.0, 427.0, 212.0);
const LIST: Area = (30.0, 57.0, 388.0, 192.0);
const BAR: Area = (429.0, 64.0, 16.0, 162.0);

/// What the points went for, by the `reason` of an entry.
const REASONS: [(&str, &str); 9] = [
    ("UIIT_STT_FORTRESS_BUFF", "Fortress War Blessing Buff"),
    (
        "UIIT_STT_FORTRESS_GP_HISTORY_STRUCTURE",
        "Fortress Structures",
    ),
    (
        "UIIT_STT_FORTRESS_GP_HISTORY_NPC_EMPLOYMENT",
        "Fortress NPC Employment",
    ),
    (
        "UIIT_STT_FORTRESS_GP_HISTORY_GUARD_EMPLOYMENT",
        "Fortress Guard Employment",
    ),
    (
        "UIIT_STT_FORTRESS_GP_HISTORY_FORTRESS_ITEM_CREATE",
        "Fortress Items Production",
    ),
    ("UIIT_STT_FORTRESS_GP_HISTORY_GROWTH", "Guild Growth"),
    (
        "UIIT_STT_FORTRESS_GP_HISTORY_GUILD_ITEM_BUY",
        "Guild Item Purchases",
    ),
    (
        "UIIT_STT_FORTRESS_GP_HISTORY_DUNGEON",
        "Cave of Discipline (Fortress Instance Dungeon)",
    ),
    ("UIIT_STT_FORTRESS_GP_HISTORY_ETC", "Misc."),
];

/// 0xB501 opens the box, and so does the answer of the manager of a fortress, if the NPC is still
/// the one the player talks to. The entries stand in the order they come in.
pub fn show_history(
    mut answers: MessageReader<GuildGpHistoryResponse>,
    mut of_managers: MessageReader<SiegeResponse>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    boxes: BoxBuilder,
    mut refusals: MessageWriter<Refusal>,
    mut commands: Commands,
) {
    let mut histories = Vec::new();
    for answer in answers.read() {
        match answer.error_code {
            Some(code) => {
                refusals.write(Refusal::Guild(code));
            }
            None => histories.push(&answer.entries),
        }
    }
    for answer in of_managers.read() {
        if let SiegeResponse::Done(SiegeDone::PointHistory { rows }) = answer {
            histories.push(rows);
        }
    }
    for entries in histories {
        let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) else {
            continue;
        };
        let lines = entries.iter().map(|entry| line(entry, &boxes));
        let lines = Vec::from_iter(lines).join("\n\n");
        let root = (AtNpc(id.0), Name::from("Guild Point History"));
        boxes.open(&mut commands, root, &PLAN, close_box, |plate| {
            let ground = BackgroundColor(Color::BLACK);
            plate.spawn((plate_node(PLATE), ground, Pickable::IGNORE));
            spawn_blacksquare(plate, &boxes.asset_server, PLATE, boxes.scale());
            spawn_scroll_list(
                plate,
                &boxes.asset_server,
                LIST,
                BAR,
                ROW_PITCH,
                boxes.scale(),
            )
            .with_child(boxes.words(lines, Color::WHITE, Justify::Left));
        });
    }
}

fn line(entry: &GuildGpHistoryEntry, boxes: &BoxBuilder) -> String {
    let reason = REASONS.get(usize::from(entry.reason));
    let reason = reason.map(|(key, english)| boxes.text(key, english));
    let minutes = u64::from(entry.timestamp / 60);
    let [year, month, day] = civil(minutes / 1440);
    let when = [year, month, day, minutes / 60 % 24, minutes % 60];
    let mut values = vec![
        entry.member_name.clone(),
        entry.gp.to_string(),
        reason.unwrap_or_default(),
    ];
    values.extend(when.map(|number| number.to_string()));
    let values = Vec::from_iter(values.iter().map(String::as_str));
    let template = boxes.text(
        "UIIT_MSG_GUILD_GP_HISTORY",
        "[%s] has spent [%d] GP for [%s]. (%d/%d/%d %d:%d)",
    );
    format_template(&template, &values)
}

#[cfg(test)]
mod tests {
    use packets::agent::guild_leadership::GP_FOR_LEVEL;

    use super::*;
    use crate::plugins::hud::modal_dialog::{box_app, press};
    use crate::plugins::hud::npc_dialog::model::DialogPage;

    /// The guild that holds a fortress is told the same by its manager.
    #[test]
    fn the_box_has_a_line_for_every_entry() {
        let mut app = box_app();
        app.add_message::<GuildGpHistoryResponse>()
            .add_message::<SiegeResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, show_history);
        let world = app.world_mut();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![],
        });
        let entry = |member_name: &str, gp| GuildGpHistoryEntry {
            timestamp: 1_798_455_900,
            member_name: member_name.into(),
            gp,
            reason: GP_FOR_LEVEL,
        };
        let rows = vec![entry("Ann", 300), entry("Bob", 20)];
        for by_manager in [false, true] {
            let world = app.world_mut();
            if by_manager {
                let rows = rows.clone();
                let told = SiegeResponse::Done(SiegeDone::PointHistory { rows });
                world.write_message(told);
            } else {
                world.write_message(GuildGpHistoryResponse::of(Ok(rows.clone())));
            }
            app.update();

            let world = app.world_mut();
            let mut texts = world.query::<&Text>();
            let texts = Vec::from_iter(texts.iter(world).map(|text| text.0.clone()));
            let expected = "[Ann] has spent [300] GP for [Guild Growth]. (2026/12/28 11:5)\n\n\
                            [Bob] has spent [20] GP for [Guild Growth]. (2026/12/28 11:5)";
            assert!(texts.iter().any(|text| text == expected), "{texts:?}");
            press(world, true);
            let mut open = world.query::<&AtNpc>();
            assert_eq!(open.iter(world).count(), 0);
        }
    }
}
