//! Which windows are open, in the order they were opened.
//!
//! A window is open for as long as its root is shown. Some roots are built when
//! their window opens, some once and are hidden after that, and many are built anew
//! whenever what they show changes. The last opens nothing and closes nothing: it is
//! the same window, by the place in the code that builds it ([`WindowAnchor`]).

use bevy::prelude::*;

use crate::plugins::hud::game_window::WindowAnchor;

#[derive(Resource, Default)]
pub struct WindowOrder {
    /// The open windows, the one that was opened last at the end.
    open: Vec<WindowAnchor>,
    /// Those that were open when [`WindowToggled`] was told last.
    told: Vec<WindowAnchor>,
}

/// Windows have opened or closed, however many at once. Where one gives way to
/// another, that other one has opened.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowToggled {
    Opened,
    Closed,
}

pub struct WindowOrderPlugin;

impl Plugin for WindowOrderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowOrder>()
            .add_message::<WindowToggled>()
            .add_systems(PostUpdate, order_windows);
    }
}

impl WindowOrder {
    /// Take over which windows are open now. What changes together may take two frames
    /// to do so, each window has its own systems: it is told once nothing changes any
    /// more.
    fn update(&mut self, now: &[WindowAnchor]) -> Option<WindowToggled> {
        let before = self.open.len();
        self.open.retain(|window| now.contains(window));
        let kept = self.open.len();
        for window in now {
            if !self.open.contains(window) {
                self.open.push(*window);
            }
        }
        if kept < before || kept < self.open.len() {
            return None;
        }
        let opened = self.open.iter().any(|window| !self.told.contains(window));
        let closed = self.told.iter().any(|window| !self.open.contains(window));
        self.told.clone_from(&self.open);
        if opened {
            Some(WindowToggled::Opened)
        } else if closed {
            Some(WindowToggled::Closed)
        } else {
            None
        }
    }
}

/// Whether the window with this root is on the screen.
pub fn is_open(node: &Node, visibility: &Visibility) -> bool {
    node.display != Display::None && *visibility != Visibility::Hidden
}

fn order_windows(
    mut order: ResMut<WindowOrder>,
    windows: Query<(&WindowAnchor, &Node, &Visibility)>,
    mut toggled: MessageWriter<WindowToggled>,
) {
    let open: Vec<_> = windows
        .iter()
        .filter(|(_, node, visibility)| is_open(node, visibility))
        .map(|(window, ..)| *window)
        .collect();
    toggled.write_batch(order.update(&open));
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_window_built_anew_has_not_opened() {
        let mut app = App::new();
        app.add_plugins(WindowOrderPlugin);
        let toggled = |app: &mut App| {
            app.update();
            app.update();
            let mut messages = app.world_mut().resource_mut::<Messages<WindowToggled>>();
            messages.drain().collect::<Vec<_>>()
        };
        let show = |app: &mut App, window: Entity, display| {
            app.world_mut().get_mut::<Node>(window).unwrap().display = display;
        };
        let shop = WindowAnchor::here();
        let bag = app
            .world_mut()
            .spawn((WindowAnchor::here(), Node::default()))
            .id();
        show(&mut app, bag, Display::None);
        assert_eq!(toggled(&mut app), []);

        // a shop and the bag beside it are one opening
        let built = app.world_mut().spawn((shop, Node::default())).id();
        app.update();
        show(&mut app, bag, Display::Flex);
        assert_eq!(toggled(&mut app), [WindowToggled::Opened]);

        app.world_mut().despawn(built);
        let built = app.world_mut().spawn((shop, Node::default())).id();
        assert_eq!(toggled(&mut app), []);

        app.world_mut().despawn(built);
        assert_eq!(toggled(&mut app), [WindowToggled::Closed]);

        // one gives way to another
        show(&mut app, bag, Display::None);
        app.update();
        app.world_mut().spawn((shop, Node::default()));
        assert_eq!(toggled(&mut app), [WindowToggled::Opened]);
    }
}
