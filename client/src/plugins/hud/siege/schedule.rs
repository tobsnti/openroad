//! The window of the manager of a fortress that tells the times of its wars, the last and the
//! next, and whether anybody has applied to attack it (0x705E 5).
//!
//! Idea: he is asked anew each time, so his answer goes into the controls of the player's own
//! `iffortressbusiness.txt` before they are drawn, and nothing of it is kept. The window goes with
//! the talk to him.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::siege_request::{PlanDate, SiegeDone, SiegeResponse};

use super::UiText;
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::plugins::hud::layout::{spawn_controls, HudLayouts};
use crate::plugins::hud::layout_window::{open_layout_window, LayoutWindow};
use crate::plugins::hud::message_box::change;
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::textdata::{ClientUiStrings, Tables};

const WINDOW_FILE: &str = "iffortressbusiness.txt";

/// `GDR_FORTRESS_BUSINESS` in `ginterface.txt`.
const SIZE: (f32, f32) = (359.0, 340.0);

/// The controls that he fills, by their `ID`: whether anybody attacks, in words and as a picture,
/// and the two wars.
const ATTACK: i32 = 510;
const ATTACK_SIGN: i32 = 513;
const PREVIOUS: i32 = 520;
const NEXT: i32 = 521;

/// The line of the manager that asks for all this.
pub const LINE: UiText = ("SN_FORTRESS_MANAGER_SERVICE", "Jobs for Fortress War");

const TITLE: UiText = (
    "UIIT_PAG_FORT_MANAGER_WAR",
    "Fortress Administrator \u{2013} Fortress war",
);

const DATE: UiText = ("UIIT_STT_SCHEDULE_WEEKDAY", "%02d-%02d %s %02d:%02d");

const WEEKDAYS: [UiText; 7] = [
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_SUN", "Sunday"),
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_MON", "Monday"),
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_TUS", "Tuesday"),
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_WED", "Wednesday"),
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_THU", "Thursday"),
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_FRI", "Friday"),
    ("UIIT_STT_FORT_MANAGER_WAR_SCHEDULE_SAT", "Saturday"),
];

/// Whether anybody attacks: the picture and the words. In `textuisystem.txt` the two sentences are
/// the wrong way round for the names of their keys, so the original says that there is nobody when
/// there is [F OpenVSRO, e404152d5]. Ours says what is true.
const NOBODY: (&str, UiText) = (
    "interface\\guild\\gil_application_off.ddj",
    (
        "UIIT_STT_FORT_MANAGER_WAR_APPLYGUILD_EXIST",
        "No guild is signed up for the fortress war",
    ),
);
const SOMEBODY: (&str, UiText) = (
    "interface\\guild\\gil_application_on.ddj",
    (
        "UIIT_STT_FORT_MANAGER_WAR_APPLYGUILD_NONEXIST",
        "A guild is signed up for the fortress war",
    ),
);

/// On the root of the window: the NPC that it is of.
#[derive(Component)]
pub struct ScheduleWindow(Entity);

/// `11-14 Saturday 21:00`, and nothing where there is no plan.
fn day_and_time(ui: &ClientUiStrings, date: &PlanDate) -> String {
    let Some((key, english)) = WEEKDAYS.get(usize::from(date.weekday)) else {
        return String::new();
    };
    if date.month == 0 {
        return String::new();
    }
    let numbers = [date.month, date.day, date.hour, date.minute];
    let [month, day, hour, minute] = numbers.map(|number| format!("{number:02}"));
    let weekday = ui.get_or(key, english);
    let row = ui.get_or(DATE.0, DATE.1).replace("%02d", "%s");
    format_template(&row, &[&month, &day, weekday, &hour, &minute])
}

pub fn request_layout(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, WINDOW_FILE);
}

fn press_close(
    _: On<Activate>,
    windows: Query<Entity, With<ScheduleWindow>>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).despawn();
    }
}

/// Another answer of the manager opens the window anew.
pub fn show_window(
    mut answers: MessageReader<SiegeResponse>,
    mut told: Local<Option<SiegeDone>>,
    state: Res<NpcDialogState>,
    windows: Query<(Entity, &ScheduleWindow)>,
    cameras: Query<Entity, With<Camera2d>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    for answer in answers.read() {
        if let SiegeResponse::Done(done @ SiegeDone::Schedule { .. }) = answer {
            *told = Some(done.clone());
        }
    }
    let npc = state.npc();
    for (window, ScheduleWindow(of)) in &windows {
        if told.is_some() || Some(*of) != npc {
            commands.entity(window).despawn();
        }
    }
    let Some(npc) = npc else {
        *told = None;
        return;
    };
    let tree = layouts.get(WINDOW_FILE, &files);
    let (Some(tree), Ok(camera)) = (tree, cameras.single()) else {
        return;
    };
    let Some(SiegeDone::Schedule {
        previous,
        next,
        attack_applied,
    }) = told.take()
    else {
        return;
    };

    let ui = &tables.ui_strings;
    let (sign, words) = match attack_applied {
        0 => NOBODY,
        _ => SOMEBODY,
    };
    let controls = tree.0.iter().flat_map(|section| &section.structs);
    let mut controls: Vec<Element> = controls.cloned().collect();
    for (id, entry, text) in [
        (PREVIOUS, "Text", day_and_time(ui, &previous)),
        (NEXT, "Text", day_and_time(ui, &next)),
        (ATTACK, "Text", ui.get_or(words.0, words.1).to_owned()),
        (ATTACK_SIGN, "DDJ", sign.to_owned()),
    ] {
        change(&mut controls, id, entry, Value::Str(text));
    }
    // The file has the two wars in fields, which the player could write in.
    for field in controls.iter_mut().filter(|one| one.typ == "CIFEdit") {
        field.typ = "CIFStatic".to_owned();
    }
    let LayoutWindow { content, scale } = open_layout_window(
        &mut commands,
        (&asset_server, &fonts, &tables),
        camera,
        ScheduleWindow(npc),
        SIZE,
        TITLE,
        press_close,
    );
    let font = TextFont::from(fonts.two.clone());
    spawn_controls(
        &mut commands,
        &asset_server,
        ui,
        &font,
        controls.iter(),
        content,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::siege::test::hear;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::entities::NetworkId;

    /// The manager of a fortress says that its first war is to come.
    fn talk(attack_applied: u8) -> App {
        let mut app = hud_app();
        let controls = [
            ("ATTACK", ATTACK),
            ("ATTACK_SIGN", ATTACK_SIGN),
            ("PREVIOUS", PREVIOUS),
            ("NEXT", NEXT),
        ];
        plant_tree(&mut app, WINDOW_FILE, &controls);
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        let next = PlanDate {
            month: 11,
            day: 14,
            weekday: 6,
            hour: 21,
            minute: 0,
        };
        let said = SiegeDone::Schedule {
            previous: PlanDate::default(),
            next,
            attack_applied,
        };
        hear(&mut app, said);
        app
    }

    /// What the window says, and the files of its pictures.
    fn shown(app: &mut App) -> [Vec<String>; 2] {
        let world = app.world_mut();
        let mut windows = world.query_filtered::<Entity, With<ScheduleWindow>>();
        let window = windows.single(world).expect("the window");
        let mut children = world.query::<&Children>();
        let parts = Vec::from_iter(children.query(world).iter_descendants(window));
        let words = parts.iter().filter_map(|part| world.get::<Text>(*part));
        let pictures = parts
            .iter()
            .filter_map(|part| world.get::<ImageNode>(*part));
        let paths = pictures.filter_map(|picture| picture.image.path());
        [
            words.map(|text| text.0.clone()).collect(),
            paths.map(ToString::to_string).collect(),
        ]
    }

    #[test]
    fn the_manager_tells_when_the_next_war_is_and_whether_anybody_attacks() {
        for (attack_applied, sign, says) in [
            (0, "_off.ddj", "No guild is signed up for the fortress war"),
            (1, "_on.ddj", "A guild is signed up for the fortress war"),
        ] {
            let mut app = talk(attack_applied);
            let [words, pictures] = shown(&mut app);
            assert!(words.iter().any(|text| text == says), "{words:?}");
            assert!(pictures.iter().any(|path| path.ends_with(sign)));
            // No war was before.
            let dates = words.iter().filter(|text| text.contains("day "));
            assert_eq!(Vec::from_iter(dates), ["11-14 Saturday 21:00"]);

            app.insert_resource(NpcDialogState::Closed);
            app.update();
            let world = app.world_mut();
            let windows = world.query::<&ScheduleWindow>().iter(world).count();
            assert_eq!(windows, 0, "it goes with the talk");
        }
    }
}
