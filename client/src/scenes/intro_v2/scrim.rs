//! The scrim under a modal window of the intro: it dims the screen and takes
//! the clicks meant for what is behind, as long as its window is open. It is
//! a root of its own, so the order comes from the layers: the scrim below,
//! the window above it.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_ui::command::WindowId;
use sro_ui::fade::FadeTo;
use sro_ui::windows::{WindowClosing, WindowRoot};

use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::modal_scrim_node;

/// The scrim of window `.0`.
#[derive(Component)]
pub struct Scrim(pub WindowId);

/// Lays window `id`'s root (`root`) over a scrim, on `camera`, and gives the
/// scrim.
pub fn cover_with_scrim(
    commands: &mut Commands,
    root: Entity,
    id: WindowId,
    camera: Option<Entity>,
) -> Entity {
    commands.entity(root).insert(layer::NOTICE);
    let mut scrim = commands.spawn((Scrim(id), modal_scrim_node(), layer::QUESTION));
    if let Some(camera) = camera {
        scrim.insert(UiTargetCamera(camera));
    }
    scrim.id()
}

/// A scrim that fades does so with its window, both ways.
pub fn fade_scrims(
    windows: Query<(&WindowRoot, Has<WindowClosing>)>,
    mut scrims: Query<(&Scrim, &mut FadeTo)>,
) {
    for (Scrim(of), mut fade) in &mut scrims {
        let window = windows.iter().find(|(root, _)| root.0 == *of);
        let shown = window.is_some_and(|(_, closing)| !closing);
        if fade.shown != shown {
            fade.shown = shown;
        }
    }
}

/// A scrim goes with its window.
pub fn remove_scrim(
    remove: On<Remove<WindowRoot>>,
    roots: Query<&WindowRoot>,
    scrims: Query<(Entity, &Scrim)>,
    mut commands: Commands,
) {
    let Ok(WindowRoot(id)) = roots.get(remove.entity) else {
        return;
    };
    for (entity, Scrim(of)) in &scrims {
        if of == id {
            commands.entity(entity).despawn();
        }
    }
}
