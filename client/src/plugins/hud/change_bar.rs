//! The bar under the name of a character that changes its cape or its job suit:
//! how long that still takes.
//!
//! Its place, size and colour are the original's, which shows one for every
//! character, through walls too, except for whom the player hides [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui::{UiTransform, Val2};
use sro_ui::screen::UiScreen;

use super::head::{Head, Rides};
use super::layer;
use super::nameplates::NAME_GAP;
use super::world_anchor::{
    move_ui_node, project_world_anchor, spawn_world_anchor_root, WorldAnchorRoot,
};
use crate::plugins::camera::PlayerCamera;
use crate::plugins::capes::OutfitChange;
use crate::plugins::unseen::Unseen;
use crate::scenes::SceneState;

const COLOR: Color = Color::srgb(1.0, 238.0 / 255.0, 31.0 / 255.0);
/// The bar of ten seconds, which is what a change of the cape takes.
const TEN_SECONDS: Vec2 = Vec2::new(48.0, 2.0);

/// The bar of this character's change. It hangs under a [`WorldAnchorRoot`],
/// which stands at the foot of the name.
#[derive(Component)]
struct ChangeBar(Entity);

fn bar(who: Entity, root: Entity) -> impl Bundle {
    (
        Name::from("change bar"),
        ChangeBar(who),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(-TEN_SECONDS.x / 2.0),
            width: Val::Px(TEN_SECONDS.x),
            height: Val::Px(TEN_SECONDS.y),
            ..default()
        },
        BackgroundColor(COLOR),
        layer::NAMEPLATE,
        Visibility::Hidden,
        Pickable::IGNORE,
        ChildOf(root),
    )
}

/// What makes a bar as long as `seconds` last, with its left end in place. Like
/// the root it leaves the `Node` alone (`world_anchor`).
fn cut_to(seconds: f32) -> UiTransform {
    let part = seconds / 10.0;
    UiTransform {
        translation: Val2::px((part - 1.0) * TEN_SECONDS.x / 2.0, 0.0),
        scale: Vec2::new(part, 1.0),
        ..default()
    }
}

type Bars<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChangeBar,
        &'static ChildOf,
        &'static mut UiTransform,
        &'static mut Visibility,
    ),
    Without<WorldAnchorRoot>,
>;

fn show_change_bars(
    changes: Query<(Entity, &OutfitChange, Head), Without<Unseen>>,
    rides: Rides,
    mut bars: Bars,
    mut roots: Query<&mut UiTransform, With<WorldAnchorRoot>>,
    camera: Query<(&Camera, &GlobalTransform), With<PlayerCamera>>,
    ui_camera: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
    screen: UiScreen,
) {
    let camera = camera.iter().find(|(camera, _)| camera.is_active);
    for (bar, root, mut cut, mut visibility) in bars.iter_mut() {
        let Ok((_, change, head)) = changes.get(bar.0) else {
            commands.entity(root.parent()).despawn();
            continue;
        };
        let name = rides.label(&head, NAME_GAP);
        let name = camera.and_then(|(camera, eye)| project_world_anchor(camera, eye, name));
        let (Some(name), Ok(mut root)) = (name, roots.get_mut(root.parent())) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        move_ui_node(&mut root, screen.ui(name));
        *cut = cut_to(change.left.remaining_secs());
        visibility.set_if_neq(Visibility::Inherited);
    }
    let Some(ui_camera) = ui_camera.iter().next() else {
        return;
    };
    for (who, ..) in changes.iter() {
        if !bars.iter().any(|(bar, ..)| bar.0 == who) {
            let root = spawn_world_anchor_root(&mut commands, ui_camera);
            let left_world = DespawnOnExit(SceneState::GameWorld);
            commands.entity(root).insert(left_world);
            commands.spawn(bar(who, root));
        }
    }
}

/// Self-registration, one line in the HUD registry.
pub struct ChangeBarPlugin;

impl Plugin for ChangeBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            show_change_bars.run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::window_smoke::layout_app;
    use bevy::ui::UiGlobalTransform;

    /// It gets shorter from its right end, by 4.8 px a second.
    #[test]
    fn a_bar_keeps_its_left_end() {
        let (mut app, camera) = layout_app(UVec2::new(800, 600));
        let mut commands = app.world_mut().commands();
        let root = spawn_world_anchor_root(&mut commands, camera);
        let bar = commands.spawn(bar(Entity::PLACEHOLDER, root)).id();
        app.world_mut().flush();
        for (seconds, right) in [(10.0, 24.0), (2.5, -12.0)] {
            app.world_mut().entity_mut(bar).insert(cut_to(seconds));
            app.update();
            let laid_out = app.world().get::<UiGlobalTransform>(bar);
            let laid_out = laid_out.expect("a node has one");
            let end = |x: f32| laid_out.transform_point2(Vec2::new(x, 0.0)).x;
            let ends = [end(-TEN_SECONDS.x / 2.0), end(TEN_SECONDS.x / 2.0)];
            assert_eq!(ends, [-24.0, right], "{seconds} s");
        }
    }
}
