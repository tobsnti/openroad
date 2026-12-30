//! The row of marks at the edge of the screen, under the minimap: a new letter, a hint for a new
//! player. A press on one opens what it stands for. The first that comes stands at the right end,
//! the next one to its left [F OpenVSRO, e404152d5].

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::Button;

use crate::plugins::hud::layer;
use crate::plugins::hud::scale::hud_scale;
use crate::scenes::SceneState;

/// From the top right corner of the screen [F OpenVSRO, e404152d5].
const RIGHT: f32 = 8.0;
const TOP: f32 = 180.0;
const SIDE: f32 = 40.0;
const GAP: f32 = 2.0;

fn scaled(length: f32) -> Val {
    px(length * hud_scale())
}

/// The row. A mark is a child of it.
#[derive(Component)]
pub struct EdgeMarks;

/// Lies over a mark, and comes and goes.
#[derive(Component)]
struct Glow;

/// A mark with this has nothing new, and does not glow.
#[derive(Component)]
pub struct Calm;

pub struct EdgeMarksPlugin;

impl Plugin for EdgeMarksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(SceneState::GameWorld), spawn_edge_marks)
            .add_systems(OnExit(SceneState::GameWorld), despawn_edge_marks)
            .add_systems(Update, pulse_glows.run_if(in_state(SceneState::GameWorld)));
    }
}

fn spawn_edge_marks(mut commands: Commands, cameras: Query<Entity, With<Camera2d>>) {
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    commands.spawn((
        EdgeMarks,
        Name::from("Edge Marks"),
        Node {
            position_type: PositionType::Absolute,
            right: scaled(RIGHT),
            top: scaled(TOP),
            flex_direction: FlexDirection::RowReverse,
            column_gap: scaled(GAP),
            ..default()
        },
        layer::STANDING,
        UiTargetCamera(camera),
        Pickable::IGNORE,
    ));
}

fn despawn_edge_marks(mut commands: Commands, rows: Query<Entity, With<EdgeMarks>>) {
    for row in &rows {
        commands.entity(row).despawn();
    }
}

/// A mark: its picture, and the one that glows over it.
pub fn mark(asset_server: &AssetServer, [picture, glow]: [&'static str; 2]) -> impl Bundle {
    let pictures = children![
        drawn(asset_server, picture),
        (Glow, drawn(asset_server, glow))
    ];
    (Button, Hovered::default(), square(), pictures)
}

/// A mark that has its picture and nothing over it: not every one glows [F OpenVSRO, e404152d5].
pub fn plain_mark(asset_server: &AssetServer, picture: &'static str) -> impl Bundle {
    (
        Button,
        Hovered::default(),
        square(),
        children![drawn(asset_server, picture)],
    )
}

fn square() -> Node {
    Node {
        width: scaled(SIDE),
        height: scaled(SIDE),
        ..default()
    }
}

fn drawn(asset_server: &AssetServer, path: &'static str) -> impl Bundle {
    (
        ImageNode::new(asset_server.load(path)).with_mode(NodeImageMode::Stretch),
        Node {
            position_type: PositionType::Absolute,
            ..square()
        },
        Pickable::IGNORE,
    )
}

fn pulse_glows(
    time: Res<Time>,
    calm: Query<(), With<Calm>>,
    mut glows: Query<(&ChildOf, &mut ImageNode), With<Glow>>,
) {
    for (mark, mut glow) in &mut glows {
        let alpha = match calm.contains(mark.parent()) {
            true => 0.0,
            false => pulse(time.elapsed_secs()),
        };
        glow.color.set_alpha(alpha);
    }
}

/// The glow comes within half a second and goes within another
/// [F OpenVSRO, e404152d5].
fn pulse(seconds: f32) -> f32 {
    1.0 - (seconds.fract() * 2.0 - 1.0).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glow_comes_and_goes_within_a_second() {
        let glow = [0.0, 0.25, 0.5, 0.75, 7.0].map(pulse);
        assert_eq!(glow, [0.0, 0.5, 1.0, 0.5, 0.0]);
    }
}
