//! Windows fade in when they open and out when they close (KONZEPT/06 §6.2.5).
//!
//! A deviation from the original (ADR 0009): its windows appear and vanish at
//! once. [`WindowFades`] off gives that back, and it is off unless the client
//! turns it on (`hud.window_fades`), so a test that opens a window and reads it
//! at once sees no fade.
//!
//! Idea: Bevy 0.20 has no opacity for a subtree, each node draws its own
//! colours (`bevy_ui_render` `extract_uinode_images`: `color: image.color`),
//! but a root's `UiTransform` scales all of it. So while a window fades,
//! [`fade_windows`] scales its root and lays one factor over the alpha of every
//! colour in it, nodes that come in during the fade included. It keeps the
//! alpha it found and the one it wrote; a colour another system wrote since
//! (a hover, a disabled button) becomes the new found alpha, and at the end
//! only an alpha that is still ours is put back. RGB it never touches. Once no
//! window fades it runs over nothing and writes nothing.

use bevy::prelude::*;

use super::WindowStack;

/// Whether windows fade; off is the original's behaviour.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WindowFades(pub bool);

/// Opening takes 150 ms, closing 100 ms: an element that enters takes longer
/// than one that leaves, and on a desktop both stay short [F Material Design 2,
/// "Speed"]; a reply under 0.1 s reads as instant [F Nielsen 1993, "Response
/// Times"], so the closing window is out of the way before the player looks
/// for what lies under it.
const OPEN_SECS: f32 = 0.15;
const CLOSE_SECS: f32 = 0.10;
/// "Slightly": the window grows the last 4 % of its size while it shows.
const SCALE_FROM: f32 = 0.96;

/// On the root of a window that fades. `shown` runs from 0 to 1 while it opens
/// and back while it closes, so a window reopened halfway turns round where it
/// is.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Fading {
    shown: f32,
}

impl Fading {
    /// How far it shows: decelerating while it opens, so accelerating while it
    /// closes, the same curve run back ([F Material Design 2, "Easing"]).
    pub fn amount(self) -> f32 {
        EaseFunction::CubicOut.sample_clamped(self.shown)
    }

    pub fn scale(self) -> f32 {
        SCALE_FROM + (1.0 - SCALE_FROM) * self.amount()
    }
}

/// On a window that fades out: it is closed already, its cover takes the
/// clicks, and Escape and Enter go past it (`crate::focus`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowClosing {
    cover: Entity,
}

/// The alpha a colour had and the one the fade wrote over it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Alpha {
    found: f32,
    written: f32,
}

/// What the fade wrote on one node.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq)]
struct Faded {
    background: Option<Alpha>,
    border: [Option<Alpha>; 4],
    image: Option<Alpha>,
    text: Option<Alpha>,
}

/// A freshly built window starts unseen.
pub(super) fn open(commands: &mut Commands, root: Entity) {
    commands.entity(root).insert(Fading { shown: 0.0 });
}

/// A window starts closing where it is: shown, or halfway in.
pub(super) fn close(commands: &mut Commands, root: Entity) {
    // the last child, above the window's own controls: a node without
    // `Pickable` blocks what lies under it
    let cover = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            ZIndex(i32::MAX),
            ChildOf(root),
        ))
        .id();
    commands
        .entity(root)
        .insert(WindowClosing { cover })
        .entry::<Fading>()
        .or_insert(Fading { shown: 1.0 });
}

/// A closing window opened again turns round.
pub(super) fn reopen(commands: &mut Commands, root: Entity, closing: WindowClosing) {
    commands.entity(closing.cover).despawn();
    commands.entity(root).remove::<WindowClosing>();
}

type Colours = (
    Option<&'static mut BackgroundColor>,
    Option<&'static mut BorderColor>,
    Option<&'static mut ImageNode>,
    Option<&'static mut TextColor>,
    Option<&'static Faded>,
);

/// Steps every fading window. A contained window's scale is written by
/// `scale_contained`, which multiplies [`Fading::scale`] in.
#[allow(clippy::type_complexity)]
pub(super) fn fade_windows(
    time: Res<Time>,
    mut stack: ResMut<WindowStack>,
    mut windows: Query<(
        Entity,
        &mut Fading,
        &mut UiTransform,
        Has<WindowClosing>,
        Has<super::Contained>,
    )>,
    children: Query<&Children>,
    mut colours: Query<Colours>,
    mut commands: Commands,
) {
    for (root, mut fading, mut transform, closing, contained) in &mut windows {
        let step = match closing {
            false => time.delta_secs() / OPEN_SECS,
            true => -time.delta_secs() / CLOSE_SECS,
        };
        fading.shown = (fading.shown + step).clamp(0.0, 1.0);
        let arrived = fading.shown == if closing { 0.0 } else { 1.0 };
        if closing && arrived {
            commands.entity(root).despawn();
            stack.built.retain(|_, built| *built != root);
            continue;
        }
        let scale = Vec2::splat(fading.scale());
        if !contained && transform.scale != scale {
            transform.scale = scale;
        }
        let factor = fading.amount();
        for node in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((background, border, image, text, faded)) = colours.get_mut(node) else {
                continue;
            };
            let mut now = faded.copied().unwrap_or_default();
            let lay = |slot: &mut Option<Alpha>, mut colour: Color| {
                match arrived {
                    false => lay_over(slot, &mut colour, factor),
                    true => give_back(*slot, &mut colour),
                }
                colour
            };
            // written only when it differs: every write marks the node for the
            // renderer to take again
            if let Some(mut c) = background {
                let next = lay(&mut now.background, c.0);
                if next != c.0 {
                    c.0 = next;
                }
            }
            if let Some(mut c) = border {
                let [top, right, bottom, left] = &mut now.border;
                let next = BorderColor {
                    top: lay(top, c.top),
                    right: lay(right, c.right),
                    bottom: lay(bottom, c.bottom),
                    left: lay(left, c.left),
                };
                if next != *c {
                    *c = next;
                }
            }
            if let Some(mut c) = image {
                let next = lay(&mut now.image, c.color);
                if next != c.color {
                    c.color = next;
                }
            }
            if let Some(mut c) = text {
                let next = lay(&mut now.text, c.0);
                if next != c.0 {
                    c.0 = next;
                }
            }
            match arrived {
                true if faded.is_some() => {
                    commands.entity(node).remove::<Faded>();
                }
                false if faded != Some(&now) => {
                    commands.entity(node).insert(now);
                }
                _ => {}
            }
        }
        if arrived {
            commands.entity(root).remove::<Fading>();
        }
    }
}

fn lay_over(slot: &mut Option<Alpha>, colour: &mut Color, factor: f32) {
    let now = colour.alpha();
    let found = match *slot {
        Some(alpha) if alpha.written == now => alpha.found,
        _ => now,
    };
    let written = found * factor;
    colour.set_alpha(written);
    *slot = Some(Alpha { found, written });
}

fn give_back(slot: Option<Alpha>, colour: &mut Color) {
    if let Some(alpha) = slot.filter(|alpha| alpha.written == colour.alpha()) {
        colour.set_alpha(alpha.found);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::{close_windows, WindowStack};
    use super::*;
    use crate::command::WindowId;

    const ID: WindowId = WindowId("faded");

    /// A built window with fades on: a white root, and an image and a text in it.
    fn window() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<WindowStack>()
            .insert_resource(WindowFades(true))
            .add_systems(Update, close_windows)
            .add_systems(PostUpdate, fade_windows);
        let root = app
            .world_mut()
            .spawn((Node::default(), BackgroundColor(Color::WHITE)))
            .id();
        let image = app
            .world_mut()
            .spawn((
                Node::default(),
                ImageNode::default(),
                TextColor(Color::WHITE),
                ChildOf(root),
            ))
            .id();
        let mut stack = app.world_mut().resource_mut::<WindowStack>();
        stack.wanted.insert(ID);
        stack.built.insert(ID, root);
        (app, root, image)
    }

    /// Lets `secs` pass in one frame.
    fn pass(app: &mut App, secs: f32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(secs));
        app.update();
    }

    fn alpha(app: &App, node: Entity) -> f32 {
        app.world().get::<BackgroundColor>(node).unwrap().0.alpha()
    }

    fn image_colour(app: &App, node: Entity) -> Color {
        app.world().get::<ImageNode>(node).unwrap().color
    }

    fn set_open(app: &mut App, open: bool) {
        let mut stack = app.world_mut().resource_mut::<WindowStack>();
        match open {
            true => stack.wanted.insert(ID),
            false => stack.wanted.remove(&ID),
        };
    }

    /// Halfway in, the window is see-through and slightly small; once shown it
    /// is as built, and the next frame writes nothing on it.
    #[test]
    fn an_opened_window_fades_in_and_is_then_left_alone() {
        let (mut app, root, image) = window();
        app.world_mut()
            .entity_mut(root)
            .insert(Fading { shown: 0.0 });
        pass(&mut app, OPEN_SECS / 2.0);
        let half = alpha(&app, root);
        assert!(0.0 < half && half < 1.0, "{half}");
        assert_eq!(image_colour(&app, image).alpha(), half);
        let scale = app.world().get::<UiTransform>(root).unwrap().scale.x;
        assert!(SCALE_FROM < scale && scale < 1.0, "{scale}");

        pass(&mut app, 5.0);
        assert_eq!(alpha(&app, root), 1.0);
        assert_eq!(image_colour(&app, image), Color::WHITE);
        assert_eq!(
            app.world().get::<UiTransform>(root).unwrap().scale,
            Vec2::ONE
        );
        assert!(app.world().get::<Fading>(root).is_none());
        assert!(app.world().get::<Faded>(image).is_none());

        #[derive(Resource, Default)]
        struct Written(usize);
        app.init_resource::<Written>().add_systems(
            Last,
            |nodes: Query<
                (),
                Or<(
                    Changed<BackgroundColor>,
                    Changed<ImageNode>,
                    Changed<TextColor>,
                    Changed<UiTransform>,
                )>,
            >,
             mut written: ResMut<Written>| {
                written.0 = nodes.iter().count();
            },
        );
        // a new system sees everything as changed on its first run
        pass(&mut app, 0.1);
        pass(&mut app, 0.1);
        assert_eq!(app.world().resource::<Written>().0, 0);
    }

    /// A colour another system writes during the fade (a hover, a disabled
    /// button) keeps its RGB and its own alpha: the fade lays its factor over
    /// that alpha and gives back only that one.
    #[test]
    fn a_colour_written_during_the_fade_keeps_its_own() {
        let (mut app, root, image) = window();
        app.world_mut()
            .entity_mut(root)
            .insert(Fading { shown: 0.0 });
        pass(&mut app, OPEN_SECS / 2.0);
        let disabled = Color::srgba(1.0, 0.0, 0.0, 0.5);
        app.world_mut().get_mut::<ImageNode>(image).unwrap().color = disabled;
        pass(&mut app, OPEN_SECS / 4.0);
        let laid = image_colour(&app, image);
        assert_eq!(laid.with_alpha(0.5), disabled);
        assert_eq!(laid.alpha(), 0.5 * alpha(&app, root));

        pass(&mut app, 5.0);
        assert_eq!(image_colour(&app, image), disabled);
    }

    /// A node that comes into the window during the fade (a list row that
    /// arrives late) fades with it rather than standing out at full colour.
    #[test]
    fn a_node_that_comes_in_during_the_fade_fades_with_the_window() {
        let (mut app, root, _) = window();
        app.world_mut()
            .entity_mut(root)
            .insert(Fading { shown: 0.0 });
        pass(&mut app, OPEN_SECS / 4.0);
        let row = app
            .world_mut()
            .spawn((
                Node::default(),
                BackgroundColor(Color::WHITE),
                ChildOf(root),
            ))
            .id();
        pass(&mut app, OPEN_SECS / 4.0);
        assert_eq!(alpha(&app, row), alpha(&app, root));
        assert!(alpha(&app, row) < 1.0);

        pass(&mut app, 5.0);
        assert_eq!(alpha(&app, row), 1.0);
    }

    /// Closing: the window is closed at once, a cover above its controls takes
    /// the clicks while it fades out, and it goes at the end.
    #[test]
    fn a_closed_window_fades_out_under_a_cover_and_goes_at_the_end() {
        let (mut app, root, _) = window();
        set_open(&mut app, false);
        pass(&mut app, CLOSE_SECS / 2.0);
        let closing = *app.world().get::<WindowClosing>(root).unwrap();
        let children = app.world().get::<Children>(root).unwrap();
        assert_eq!(children.last(), Some(&closing.cover));
        assert_eq!(
            app.world().get::<ZIndex>(closing.cover),
            Some(&ZIndex(i32::MAX))
        );
        assert!(app.world().get::<Pickable>(closing.cover).is_none());
        assert!(alpha(&app, root) < 1.0);
        assert!(app
            .world()
            .resource::<WindowStack>()
            .built
            .contains_key(&ID));

        pass(&mut app, 5.0);
        assert!(app.world().get_entity(root).is_err());
        assert!(app.world().resource::<WindowStack>().built.is_empty());
    }

    /// Opened again halfway out, the window turns round where it is, loses
    /// its cover and ends as built.
    #[test]
    fn a_window_opened_while_it_fades_out_turns_round() {
        let (mut app, root, image) = window();
        set_open(&mut app, false);
        pass(&mut app, CLOSE_SECS / 2.0);
        let cover = app.world().get::<WindowClosing>(root).unwrap().cover;
        let out = alpha(&app, root);

        set_open(&mut app, true);
        pass(&mut app, 0.01);
        assert!(app.world().get::<WindowClosing>(root).is_none());
        assert!(app.world().get_entity(cover).is_err());
        assert!(alpha(&app, root) > out);

        pass(&mut app, 5.0);
        assert_eq!(alpha(&app, root), 1.0);
        assert_eq!(image_colour(&app, image), Color::WHITE);
        assert!(app.world().get::<Fading>(root).is_none());
    }

    /// With fades off, a closed window goes at once, as in the original.
    #[test]
    fn without_fades_a_closed_window_goes_at_once() {
        let (mut app, root, _) = window();
        app.insert_resource(WindowFades(false));
        set_open(&mut app, false);
        app.update();
        assert!(app.world().get_entity(root).is_err());
    }
}
