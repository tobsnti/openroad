//! Windows fade in when they open and out when they close (KONZEPT/06 §6.2.5).
//!
//! A deviation from the original (ADR 0009): its windows appear and vanish at
//! once. [`WindowFades`] off gives that back, and it is off unless the client
//! turns it on (`hud.window_fades`), so a test that opens a window and reads it
//! at once sees no fade.
//!
//! While a window fades, [`fade_windows`] scales its root (a root's
//! `UiTransform` scales all of it) and lays the fade over its colours
//! ([`crate::fade`]). Once no window fades it runs over nothing and writes
//! nothing.

use bevy::prelude::*;

use super::WindowStack;
use crate::fade::{amount, FadeOut, FadeTo, Subtrees};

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
    pub fn scale(self) -> f32 {
        SCALE_FROM + (1.0 - SCALE_FROM) * amount(self.shown)
    }
}

/// On the root of a window with a fade of its own (`WindowSpec::FADE_SECS`): the
/// seconds it takes either way.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) struct OwnFade(pub(super) f32);

/// On a window that fades out: it is closed already, its cover takes the
/// clicks, and Escape and Enter go past it (`crate::focus`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowClosing {
    cover: Entity,
}

/// A freshly built window starts unseen.
pub(super) fn open(commands: &mut Commands, root: Entity) {
    commands.entity(root).insert(Fading { shown: 0.0 });
}

/// The last child of a closing root, above its own controls: a node without
/// `Pickable` blocks what lies under it.
fn cover(root: Entity) -> impl Bundle {
    let node = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    (node, ZIndex(i32::MAX), ChildOf(root))
}

/// A window starts closing where it is: shown, or halfway in.
pub(super) fn close(commands: &mut Commands, root: Entity) {
    let cover = commands.spawn(cover(root)).id();
    commands
        .entity(root)
        .insert(WindowClosing { cover })
        .entry::<Fading>()
        .or_insert(Fading { shown: 1.0 });
}

/// A popup the window service does not build (a menu, a question box) fades in
/// as a window does, for `commands.entity(root).queue(popup_opens)`. One built
/// hidden is shown later by its owner and does not fade.
pub fn popup_opens(mut root: EntityWorldMut) {
    if fades(&root) {
        root.insert(FadeTo::appear(OPEN_SECS));
    }
}

/// And fades out as a window does, under a cover, past Escape and Enter
/// (`crate::focus`); without fades it goes at once.
pub fn popup_closes(mut root: EntityWorldMut) {
    if !fades(&root) {
        root.despawn();
        return;
    }
    let id = root.id();
    root.insert(FadeOut { secs: CLOSE_SECS })
        .world_scope(|world| {
            world.spawn(cover(id));
        });
}

fn fades(root: &EntityWorldMut) -> bool {
    let on = root
        .world()
        .get_resource::<WindowFades>()
        .is_some_and(|f| f.0);
    on && root.get::<Visibility>() != Some(&Visibility::Hidden)
}

/// A closing window opened again turns round.
pub(super) fn reopen(commands: &mut Commands, root: Entity, closing: WindowClosing) {
    commands.entity(closing.cover).despawn();
    commands.entity(root).remove::<WindowClosing>();
}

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
        Option<&OwnFade>,
    )>,
    mut subtrees: Subtrees,
    mut commands: Commands,
) {
    for (root, mut fading, mut transform, closing, contained, own) in &mut windows {
        let (open_secs, close_secs) = own.map_or((OPEN_SECS, CLOSE_SECS), |own| (own.0, own.0));
        let step = match closing {
            false => time.delta_secs() / open_secs,
            true => -time.delta_secs() / close_secs,
        };
        fading.shown = (fading.shown + step).clamp(0.0, 1.0);
        let arrived = fading.shown == if closing { 0.0 } else { 1.0 };
        if closing && arrived {
            commands.entity(root).despawn();
            stack.built.retain(|_, built| *built != root);
            continue;
        }
        let scale = Vec2::splat(fading.scale());
        if !contained && own.is_none() && transform.scale != scale {
            transform.scale = scale;
        }
        let factor = (!arrived).then(|| amount(fading.shown));
        subtrees.lay(root, factor, &mut commands);
        if arrived {
            commands.entity(root).remove::<Fading>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::{close_windows, WindowStack};
    use super::*;
    use crate::command::WindowId;
    use crate::fade::Faded;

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

    /// A window with a fade of its own takes its own time, at its full size, and
    /// fades with the fades off too.
    #[test]
    fn a_window_with_its_own_fade_fades_without_the_setting() {
        let (mut app, root, _) = window();
        app.insert_resource(WindowFades(false));
        app.world_mut()
            .entity_mut(root)
            .insert((OwnFade(0.5), Fading { shown: 0.0 }));
        pass(&mut app, 0.25);
        let fading = app.world().get::<Fading>(root).unwrap();
        assert!((fading.shown - 0.5).abs() < 1e-3);
        let transform = app.world().get::<UiTransform>(root).unwrap();
        assert_eq!(transform.scale, Vec2::ONE);

        app.world_mut()
            .resource_mut::<WindowStack>()
            .wanted
            .remove(&ID);
        pass(&mut app, 0.1);
        assert!(app.world().get::<WindowClosing>(root).is_some());
        pass(&mut app, 0.5);
        assert!(app.world().get_entity(root).is_err());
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
