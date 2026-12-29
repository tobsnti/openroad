//! The window of the official of a fortress, where the master of a guild applies for the war for
//! a fortress.
//!
//! Idea: what the official said is [`FortressApplication`], and the window draws it from the
//! player's own `iffortresswarapplywnd.txt`: two lines with the times of the war and of the
//! applications for it. The window goes with the talk to the official.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::siege_request::PlanTime;

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::layout::{spawn_controls, HudLayouts};
use crate::plugins::hud::layout_window::{open_layout_window, LayoutWindow};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::net::siege::FortressApplication;
use crate::plugins::textdata::{ClientUiStrings, Tables};

const WINDOW_FILE: &str = "iffortresswarapplywnd.txt";

/// `GDR_FORTRESS_WAR_APPLY_WND` in `ginterface.txt`.
const SIZE: (f32, f32) = (451.0, 474.0);

/// The lines of times in the window, by their `ID`.
const APPLICATION_TIMES: i32 = 504;
const WAR_TIMES: i32 = 505;

/// The key of a row of `textuisystem.txt`, and the English text of it for where none is loaded.
type UiText = (&'static str, &'static str);

const TITLE: UiText = (
    "UIIT_PAG_FORT_OFFICIAL_WARAPPLY",
    "Fortress clerk – Fortress war",
);
const APPLICATION_LABEL: UiText = (
    "UIIT_STT_FORT_OFFICAL_TEXT2",
    "Application period for Fortress War",
);
const WAR_LABEL: UiText = (
    "UIIT_STT_FORT_OFFICAL_TEXT1",
    "Date and hour of Fortress War",
);
/// The month, the day, the hour and the minute of a time, and of the time that ends the period.
const PERIOD: UiText = (
    "UIIT_STT_SCHEDULE_PERIOD",
    "%02d-%02d %02d:%02d ~ %02d-%02d  %02d:%02d",
);

/// On the root of the window: the NPC that it is for.
#[derive(Component)]
pub struct ApplyWindow(Entity);

/// `Label : 01-07 20:00 ~ 01-07  21:00`, and the label alone where there is no plan
/// [F OpenVSRO, e404152d5].
fn times_line(ui: &ClientUiStrings, label: UiText, span: Option<&[PlanTime; 2]>) -> String {
    let label = ui.get_or(label.0, label.1);
    let Some([from, to]) = span else {
        return label.to_owned();
    };
    let numbers = [from, to]
        .into_iter()
        .flat_map(|time| [time.month, time.day, time.hour, time.minute]);
    let row = ui.get_or(PERIOD.0, PERIOD.1).to_owned();
    let period = numbers.fold(row, |row, number| {
        row.replacen("%02d", &format!("{number:02}"), 1)
    });
    format!("{label} : {period}")
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, WINDOW_FILE);
}

/// What an official said is not kept for the next game.
pub fn close(mut application: ResMut<FortressApplication>) {
    application.0 = None;
}

fn press_close(_: On<Activate>, mut application: ResMut<FortressApplication>) {
    application.0 = None;
}

/// Opens the window for what an official said, and shuts it when that is dropped. It is for the
/// NPC that the player talks to, and ends with that talk.
pub fn show_window(
    mut application: ResMut<FortressApplication>,
    state: Res<NpcDialogState>,
    windows: Query<(Entity, &ApplyWindow)>,
    cameras: Query<Entity, With<Camera2d>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let npc = state.npc();
    let open = windows.iter().next();
    let talking = open.map_or(npc.is_some(), |(_, ApplyWindow(of))| Some(*of) == npc);
    if !talking {
        application.set_if_neq(FortressApplication(None));
    }
    let Some(info) = &application.0 else {
        for (window, _) in &windows {
            commands.entity(window).despawn();
        }
        return;
    };
    let (None, Some(npc), Ok(camera)) = (open, npc, cameras.single()) else {
        return;
    };
    let Some(tree) = layouts.get(WINDOW_FILE, &files) else {
        return;
    };

    let LayoutWindow { content, scale } = open_layout_window(
        &mut commands,
        (&asset_server, &fonts, &tables),
        camera,
        ApplyWindow(npc),
        SIZE,
        TITLE,
        press_close,
    );
    let controls = tree.0.iter().rev().flat_map(|section| &section.structs);
    let font = TextFont::from(fonts.two.clone());
    let ui = &tables.ui_strings;
    let parts = spawn_controls(
        &mut commands,
        &asset_server,
        ui,
        &font,
        controls,
        content,
        scale,
    );
    for (id, label, span) in [
        (
            APPLICATION_TIMES,
            APPLICATION_LABEL,
            info.applications.as_ref(),
        ),
        (WAR_TIMES, WAR_LABEL, info.war.as_ref()),
    ] {
        if let Some(line) = parts.text_by_id.get(&id) {
            let text = Text::new(times_line(ui, label, span));
            commands.entity(*line).insert(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::siege_request::{SiegeDone, SiegeResponse};

    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::entities::NetworkId;

    /// The player talks to an official, whose window has the two lines of times.
    fn hud() -> App {
        let mut app = hud_app();
        let window = [("TIMES", APPLICATION_TIMES), ("TIMES", WAR_TIMES)];
        plant_tree(&mut app, WINDOW_FILE, &window);
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        let page = DialogPage::Options;
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page,
            offers: Vec::new(),
        });
        app
    }

    /// What the official says of a plan for January.
    fn plan() -> SiegeDone {
        let at = |day, hour| PlanTime {
            month: 1,
            day,
            hour,
            minute: 0,
        };
        SiegeDone::Application {
            war_begins: at(7, 19),
            war_ends: at(7, 21),
            applications_open: at(1, 0),
            applications_close: at(6, 20),
            own: None,
        }
    }

    /// The window shows the times of the plan, and ends with the talk, and what the official
    /// said with it. Without a plan a line has its label only.
    #[test]
    fn the_window_shows_the_times_and_ends_with_the_talk() {
        let mut app = hud();
        app.world_mut().write_message(SiegeResponse::Done(plan()));
        for _ in 0..3 {
            app.update();
        }
        let windows = |app: &mut App| {
            let world = app.world_mut();
            world.query::<&ApplyWindow>().iter(world).count()
        };
        assert_eq!(windows(&mut app), 1);
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        let texts: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
        let times = |label: UiText, period| format!("{} : {period}", label.1);
        assert!(texts.contains(&times(APPLICATION_LABEL, "01-01 00:00 ~ 01-06  20:00")));
        assert!(texts.contains(&times(WAR_LABEL, "01-07 19:00 ~ 01-07  21:00")));
        let ui = ClientUiStrings::default();
        assert_eq!(times_line(&ui, WAR_LABEL, None), WAR_LABEL.1);

        app.insert_resource(NpcDialogState::Closed);
        app.update();
        assert_eq!(windows(&mut app), 0);
        assert_eq!(app.world().resource::<FortressApplication>().0, None);
    }
}
