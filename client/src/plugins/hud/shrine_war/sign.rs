//! The sign at the edge of the screen that asks how both sides stand `[F OpenVSRO, e404152d5]`.
//!
//! Idea: the sign is a mark of the row under the minimap, and the server alone lights it and puts
//! it out ([`ShrineWar::sign`]). A press on it asks what an NPC of the guilds is asked, so the
//! answer that opens the window is the same.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::shrine::ShrineWarRequest;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use super::ShrineWar;
use crate::net::out::NetOut;
use crate::plugins::hud::edge_marks::{plain_mark, EdgeMarks};
use crate::plugins::textdata::Tables;

const ART: &str = "media://interface/ifcommon/com_grad_icon.ddj";

#[derive(Component)]
pub(super) struct ShrineSign;

/// The sign is there for as long as the server shows it.
pub(super) fn sync_sign(
    mut commands: Commands,
    war: Res<ShrineWar>,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    signs: Query<Entity, With<ShrineSign>>,
    rows: Query<Entity, With<EdgeMarks>>,
) {
    if !war.sign {
        for sign in &signs {
            commands.entity(sign).despawn();
        }
        return;
    }
    let Some(row) = rows.iter().next().filter(|_| signs.is_empty()) else {
        return;
    };
    let key = "UIIT_STT_EGYPT_REPUTATION_ICON_TOOLTIP";
    let tip = TooltipSource(Tooltip::plain(tables.ui_strings.get_or(key, "AP confirm")));
    commands
        .spawn((
            ShrineSign,
            Name::from("Shrine Sign"),
            plain_mark(&asset_server, ART),
            tip,
            ChildOf(row),
        ))
        .observe(|_: On<Activate>, out: NetOut| {
            out.send(ShrineWarRequest::Sign);
        });
}
