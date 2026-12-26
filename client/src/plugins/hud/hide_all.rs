//! `F12` takes the HUD away for a clear view, and brings it back
//! [F OpenVSRO, e404152d5].
//!
//! Idea: every window keeps its own `Visibility`, so one that opens or closes
//! meanwhile is right when the HUD is back. What is taken is only what bevy
//! hands down from it: a UI node that inherits "hidden" is neither drawn nor
//! under the pointer. The names over the heads go too, which the original
//! leaves: here they are UI.

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;

use crate::plugins::settings::keymap::text_field_focused;
use crate::scenes::SceneState;

/// Whether the HUD is away.
#[derive(Resource, Default)]
struct Away(bool);

fn away(away: Res<Away>) -> bool {
    away.0
}

fn toggle(keys: Res<ButtonInput<KeyCode>>, mut away: ResMut<Away>) {
    if keys.just_pressed(KeyCode::F12) {
        away.0 = !away.0;
    }
}

fn bring_back(mut away: ResMut<Away>) {
    away.0 = false;
}

fn hide(mut nodes: Query<&mut InheritedVisibility, With<Node>>) {
    for mut visibility in &mut nodes {
        visibility.set_if_neq(InheritedVisibility::HIDDEN);
    }
}

/// Bevy hands a visibility down again only where one changed.
fn show(mut nodes: Query<&mut Visibility, With<Node>>) {
    for mut visibility in &mut nodes {
        visibility.set_changed();
    }
}

pub struct HideAllPlugin;

impl Plugin for HideAllPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Away>()
            .add_systems(
                Update,
                toggle.run_if(in_state(SceneState::GameWorld).and_then(not(text_field_focused))),
            )
            .add_systems(OnExit(SceneState::GameWorld), bring_back)
            .add_systems(
                PostUpdate,
                (
                    show.before(VisibilitySystems::VisibilityPropagate)
                        .run_if(resource_changed::<Away>.and_then(not(away))),
                    hide.after(VisibilitySystems::VisibilityPropagate)
                        .run_if(away),
                ),
            );
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::plugins::hud::window_smoke::{key, layout_app};

    /// A window opened meanwhile is there with the HUD.
    #[test]
    fn f12_takes_the_hud_away_and_brings_it_back() {
        let (mut app, _) = layout_app(UVec2::new(800, 600));
        app.add_plugins((StatesPlugin, HideAllPlugin))
            .insert_state(SceneState::GameWorld);
        let windows = [Visibility::Inherited, Visibility::Hidden].map(|visibility| {
            let window = app.world_mut().spawn((Node::default(), visibility)).id();
            let picture = app.world_mut().spawn((Node::default(), ChildOf(window)));
            [window, picture.id()]
        });
        app.update();
        let shown = |app: &App| {
            windows.map(|nodes| {
                nodes.map(|node| {
                    let inherited = app.world().get::<InheritedVisibility>(node);
                    inherited.expect("a node has one").get()
                })
            })
        };
        let f12 = |app: &mut App| {
            key(app, KeyCode::F12, ButtonState::Pressed);
            key(app, KeyCode::F12, ButtonState::Released);
        };
        assert_eq!(shown(&app), [[true; 2], [false; 2]]);
        f12(&mut app);
        assert_eq!(shown(&app), [[false; 2]; 2]);
        let [_, [closed, _]] = windows;
        app.world_mut()
            .entity_mut(closed)
            .insert(Visibility::Inherited);
        app.update();
        assert_eq!(shown(&app), [[false; 2]; 2]);
        f12(&mut app);
        assert_eq!(shown(&app), [[true; 2]; 2]);
    }
}
