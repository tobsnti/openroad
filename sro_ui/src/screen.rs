//! The screen in UI pixels.
//!
//! The pointer, the window and `Camera::world_to_viewport` give the window's
//! logical pixels. Bevy draws a `Val::Px` times `UiScale` [F bevy_ui 0.20.1,
//! `update.rs:61`: the scale factor is the target's times `UiScale`], so what
//! comes from the screen is divided by `UiScale` before it moves, sizes or
//! clamps a node. [`UiScreen`] is that division, for every such place.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::UiScale;
use bevy::window::PrimaryWindow;

/// The primary window and the pointer on it, in UI pixels.
#[derive(SystemParam)]
pub struct UiScreen<'w, 's> {
    ui_scale: Res<'w, UiScale>,
    primary: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

impl UiScreen<'_, '_> {
    /// A point or a distance in the window's logical pixels, in UI pixels.
    pub fn ui(&self, logical: Vec2) -> Vec2 {
        logical / self.ui_scale.0
    }

    /// The size of the primary window.
    pub fn size(&self) -> Option<Vec2> {
        self.primary
            .single()
            .ok()
            .map(|window| self.ui(window.size()))
    }

    /// Where the pointer is on the primary window.
    pub fn cursor(&self) -> Option<Vec2> {
        let cursor = self.primary.single().ok()?.cursor_position()?;
        Some(self.ui(cursor))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    /// At UiScale 1.5 a 1440 x 900 window is 960 x 600 UI pixels, and the
    /// pointer and a drag shrink with it.
    #[test]
    fn the_screen_is_smaller_by_the_ui_scale() {
        let mut app = App::new();
        app.insert_resource(UiScale(1.5));
        let mut window = Window {
            resolution: (1440, 900).into(),
            ..default()
        };
        window.set_cursor_position(Some(Vec2::new(720.0, 450.0)));
        app.world_mut().spawn((window, PrimaryWindow));
        let seen = app
            .world_mut()
            .run_system_once(|screen: UiScreen| {
                (
                    screen.size(),
                    screen.cursor(),
                    screen.ui(Vec2::new(30.0, -12.0)),
                )
            })
            .unwrap();
        let want = (
            Some(Vec2::new(960.0, 600.0)),
            Some(Vec2::new(480.0, 300.0)),
            Vec2::new(20.0, -8.0),
        );
        assert_eq!(seen, want);
    }
}
