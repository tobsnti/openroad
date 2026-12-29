//! The window that counts along with a mission (`CNIFServerEvent`): a picture that says which one
//! it is, a gauge, and how much of how much is done. It lies in the top right corner of the
//! screen, and the player moves it by any part of it. A mark at the edge of the screen closes it
//! and opens it again [F OpenVSRO, e404152d5].

use bevy::picking::events::PointerDrag;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};
use sro_layout::tree::LayoutDoc;
use sro_ui::gauge::Gauge;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use super::{name_key, Missions};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::edge_marks::{mark, EdgeMarks};
use crate::plugins::hud::game_window::anchor_of;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const LAYOUT: &str = "media://res_ui/nifserverevent.2dt";
const PICTURE: i32 = 8;
const CLOSE: i32 = 9;
const GAUGE: i32 = 464;
const COUNT: i32 = 586;
/// Its top right corner, from that of the screen [F OpenVSRO, e404152d5].
const RIGHT: f32 = 124.0;
const TOP: f32 = 65.0;

const MARK: [&str; 2] = [
    "media://icon/etc/eventwinter_1.ddj",
    "media://icon/etc/eventwinter_2.ddj",
];

#[derive(Resource)]
pub struct Layout(Handle<TwoDtAsset>);

/// The window, and what in it changes with the count.
#[derive(Component)]
pub struct MissionWindow {
    count: Entity,
    gauge: Entity,
}

#[derive(Component)]
pub struct MissionMark;

pub fn load(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(Layout(asset_server.load(LAYOUT)));
}

/// Opens the window for the mission that is counted, and closes it.
pub fn open(
    missions: Res<Missions>,
    windows: Query<Entity, With<MissionWindow>>,
    cameras: Query<Entity, With<Camera2d>>,
    (layout, layouts): (Option<Res<Layout>>, Res<Assets<TwoDtAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let Some(counted) = missions.counted.as_ref().filter(|_| !missions.closed) else {
        for window in &windows {
            commands.entity(window).despawn();
        }
        return;
    };
    if !windows.is_empty() {
        return;
    }
    let file = layout.and_then(|layout| layouts.get(&layout.0));
    let (Some(file), Ok(camera)) = (file, cameras.single()) else {
        return;
    };
    let layout = match LayoutDoc::from_2dt(LAYOUT, file) {
        Ok(layout) => layout,
        Err(error) => {
            error_once!("{LAYOUT}: {error}");
            return;
        }
    };
    let root = &layout.windows[0].root[0];

    let s = hud_scale();
    let place = Node {
        position_type: PositionType::Absolute,
        right: px(RIGHT * s),
        top: px(TOP * s),
        width: px(root.rect.w as f32 * s),
        height: px(root.rect.h as f32 * s),
        ..default()
    };
    let window = commands
        .spawn((
            Name::from("Mission Window"),
            place,
            layer::STANDING,
            UiTargetCamera(camera),
            DespawnOnExit(SceneState::GameWorld),
        ))
        .observe(on_drag)
        .id();
    let font = TextFont::from(fonts.nine.clone());
    let strings = &tables.ui_strings;
    let plate = spawn_node(
        &mut commands,
        &asset_server,
        strings,
        &font,
        root,
        window,
        s,
    )
    .0;
    let mut parts = MissionWindow {
        count: window,
        gauge: window,
    };
    for part in &root.children {
        let (entity, text) =
            spawn_node(&mut commands, &asset_server, strings, &font, part, plate, s);
        match part.id {
            PICTURE => {
                let name = strings.get_or(&name_key(counted.mission), "Mission");
                let name = TooltipSource(Tooltip::plain(name));
                let hovered = (Hovered::default(), Pickable::default());
                commands.entity(entity).insert((name, hovered));
            }
            CLOSE => {
                let button = (Button, Hovered::default(), Pickable::default());
                commands.entity(entity).insert(button).observe(
                    |_: On<Activate>, mut missions: ResMut<Missions>| missions.closed = true,
                );
            }
            GAUGE => parts.gauge = entity,
            COUNT => parts.count = text.unwrap_or(entity),
            _ => {}
        }
    }
    commands.entity(window).insert(parts);
}

fn on_drag(drag: On<PointerDrag>, mut windows: Query<&mut Node, With<MissionWindow>>) {
    let Ok(mut node) = windows.get_mut(drag.entity) else {
        return;
    };
    if let Some((right, top)) = anchor_of(&node) {
        node.right = px(right - drag.delta.x);
        node.top = px(top + drag.delta.y);
    }
}

pub fn count_along(
    missions: Res<Missions>,
    windows: Query<Ref<MissionWindow>>,
    mut texts: Query<&mut Text>,
    mut gauges: Query<&mut Gauge>,
) {
    let Some(counted) = &missions.counted else {
        return;
    };
    for window in &windows {
        if !missions.is_changed() && !window.is_added() {
            continue;
        }
        if let Ok(mut text) = texts.get_mut(window.count) {
            text.0 = format!("{}/{}", counted.count, counted.goal);
        }
        if let Ok(mut gauge) = gauges.get_mut(window.gauge) {
            gauge.0 = counted.count as f32 / counted.goal.max(1) as f32;
        }
    }
}

/// The mark stands as long as there is something to count.
pub fn set_mark(
    missions: Res<Missions>,
    marks: Query<Entity, With<MissionMark>>,
    rows: Query<Entity, With<EdgeMarks>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    if missions.counted.is_none() {
        for mark in &marks {
            commands.entity(mark).despawn();
        }
        return;
    }
    let Some(row) = rows.iter().next().filter(|_| marks.is_empty()) else {
        return;
    };
    commands
        .spawn((
            MissionMark,
            Name::from("Mission Mark"),
            mark(&asset_server, MARK),
            ChildOf(row),
        ))
        .observe(|_: On<Activate>, mut missions: ResMut<Missions>| {
            missions.closed = !missions.closed;
        });
}
