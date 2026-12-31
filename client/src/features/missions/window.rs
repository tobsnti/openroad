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
use sro_ui::screen::UiScreen;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use super::{name_key, Missions};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::edge_marks::{mark, EdgeMarks};
use crate::plugins::hud::game_window::anchor_of;
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::spawn_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::window_positions::InReach;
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
#[require(InReach)]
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

fn on_drag(
    drag: On<PointerDrag>,
    mut windows: Query<&mut Node, With<MissionWindow>>,
    screen: UiScreen,
) {
    let Ok(mut node) = windows.get_mut(drag.entity) else {
        return;
    };
    if let Some((right, top)) = anchor_of(&node) {
        let by = screen.ui(drag.delta);
        node.right = px(right - by.x);
        node.top = px(top + by.y);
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

#[cfg(test)]
mod tests {
    use packets::agent::prelude::{MissionOfGoal, MissionStands, ServerMission};

    use super::*;
    use crate::assets::twodt::testing::{record, window};
    use crate::assets::twodt::Jmxv2dtType;
    use crate::plugins::hud::window_smoke::hud_app;

    const SNOWMEN: u32 = 30002;

    fn tell(app: &mut App, news: ServerMission) {
        app.world_mut().write_message(news);
        app.update();
        app.update();
    }

    /// The window, and the mark at the edge.
    fn shown(app: &mut App) -> (Option<Entity>, Option<Entity>) {
        let world = app.world_mut();
        let mut windows = world.query_filtered::<Entity, With<MissionWindow>>();
        let mut marks = world.query_filtered::<Entity, With<MissionMark>>();
        (windows.iter(world).next(), marks.iter(world).next())
    }

    /// What the window says, and what part of its gauge is full.
    fn counted(app: &App, window: Entity) -> (String, f32) {
        let parts = app.world().get::<MissionWindow>(window).expect("a window");
        let text = app.world().get::<Text>(parts.count).expect("a text");
        let gauge = app.world().get::<Gauge>(parts.gauge).expect("a gauge");
        (text.0.clone(), gauge.0)
    }

    /// Through the whole HUD, with controls as those of the player's own file.
    #[test]
    fn the_window_counts_along_until_the_mission_ends() {
        let mut app = hud_app();
        let handle = app.world().resource::<Layout>().0.clone();
        let file = window(&[
            record(Jmxv2dtType::CNIFWnd, 180, 0, [780, 56, 120, 24], "wind.ddj"),
            record(
                Jmxv2dtType::CNIFGauge,
                464,
                180,
                [803, 59, 80, 4],
                "gage.ddj",
            ),
            record(Jmxv2dtType::CNIFTextBox, 586, 180, [802, 67, 80, 13], ""),
            record(
                Jmxv2dtType::CNIFStatic,
                8,
                180,
                [779, 56, 24, 24],
                "snow.ddj",
            ),
            record(
                Jmxv2dtType::CNIFButton,
                9,
                180,
                [885, 61, 16, 16],
                "close.ddj",
            ),
        ]);
        app.world_mut()
            .resource_mut::<Assets<TwoDtAsset>>()
            .insert(&handle, file)
            .expect("the handle is alive");
        assert_eq!(shown(&mut app), (None, None));

        let begins = ServerMission::Begins {
            mission: SNOWMEN,
            shown: 1,
            goal: Some(20),
        };
        tell(&mut app, begins);
        let (Some(window), Some(mark)) = shown(&mut app) else {
            panic!("it begins without its window or its mark");
        };
        assert_eq!(counted(&app, window), (String::from("0/20"), 0.0));

        let missions = vec![MissionOfGoal {
            mission: SNOWMEN,
            count: 5,
            goal: 20,
        }];
        let stands = MissionStands::Goals { missions };
        tell(&mut app, ServerMission::Stands { stands });
        assert_eq!(shown(&mut app), (Some(window), Some(mark)));
        assert_eq!(counted(&app, window), (String::from("5/20"), 0.25));

        // the mark closes it and opens it again
        app.world_mut().trigger(Activate { entity: mark });
        app.update();
        assert_eq!(shown(&mut app), (None, Some(mark)));
        app.world_mut().trigger(Activate { entity: mark });
        app.update();
        let (window, _) = shown(&mut app);
        let window = window.expect("it is open again");
        assert_eq!(counted(&app, window), (String::from("5/20"), 0.25));

        tell(&mut app, ServerMission::Ends { mission: 30001 });
        assert_eq!(shown(&mut app), (Some(window), Some(mark)));
        tell(&mut app, ServerMission::Ends { mission: SNOWMEN });
        assert_eq!(shown(&mut app), (None, None));
    }
}
