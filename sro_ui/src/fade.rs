//! Fading UI: one factor laid over the alpha of every colour in a subtree.
//!
//! Bevy 0.20 has no opacity for a subtree; each node draws its own colours
//! (`bevy_ui_render` `extract_uinode_images`: `color: image.color`), and the
//! shadow of a text its own (`extract_text_shadows`: `color: shadow.color`). So
//! a fade walks the subtree each frame and lays its factor over the alpha of the
//! background, border, image, text and text shadow of every node, nodes that
//! come in during the fade included. It keeps the alpha it found and the one it
//! wrote; a colour another system wrote since (a hover, a disabled button)
//! becomes the new found alpha, and at the end only an alpha that is still the
//! fade's is put back. RGB it never touches.
//!
//! [`FadeOut`] fades any UI root out and despawns it, [`FadeTo`] fades one in
//! or out and keeps it; the windows fade in and out on the same walk
//! (`crate::windows`).

use bevy::color::Alpha as _;
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::system::SystemParam;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;

/// Fades a UI root out over `secs` and despawns it at the end. On a root that
/// is still fading in by [`FadeTo`], it starts from where that stands.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(Left)]
#[component(on_add = take_over)]
pub struct FadeOut {
    pub secs: f32,
}

fn take_over(mut world: DeferredWorld, ctx: HookContext) {
    let Some(&Shown(shown)) = world.get::<Shown>(ctx.entity) else {
        return;
    };
    if let Some(mut left) = world.get_mut::<Left>(ctx.entity) {
        left.0 = shown;
    }
}

/// How much of a [`FadeOut`] is still shown, from 1 down to 0.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Left(f32);

impl Default for Left {
    fn default() -> Self {
        Self(1.0)
    }
}

/// Fades a UI root in or out over `secs` and keeps it: hidden at the end of the
/// way out, shown again on the way in. Turned around in the middle, it runs
/// back from where it stands. For roots that come and go often, as in a pool.
/// With no `secs` it is at its end in the next frame.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(Shown, Visibility)]
pub struct FadeTo {
    pub shown: bool,
    pub secs: f32,
}

impl FadeTo {
    /// A root just built, unseen at first, fading in over `secs`.
    pub fn appear(secs: f32) -> impl Bundle {
        Self::appear_after(0.0, secs)
    }

    /// As [`appear`](Self::appear), once `wait` seconds are over: less than nothing of it is shown
    /// until then.
    pub fn appear_after(wait: f32, secs: f32) -> impl Bundle {
        let shown = -wait / secs.max(f32::EPSILON);
        (Self { shown: true, secs }, Shown(shown))
    }
}

/// How much of a [`FadeTo`] root is shown, from 0 to 1; below 0 it waits.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Shown(f32);

impl Default for Shown {
    fn default() -> Self {
        Self(1.0)
    }
}

/// Runs [`FadeOut`] and [`FadeTo`]; the window service brings its own fades.
pub struct FadePlugin;

impl Plugin for FadePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                fade_out.run_if(any_with_component::<FadeOut>),
                fade_to.run_if(any_with_component::<FadeTo>),
            )
                .before(bevy::ui::UiSystems::Prepare),
        );
    }
}

/// How far a fade shows at `shown` (0 to 1): decelerating on the way in, so
/// accelerating on the way out, the same curve run back ([F Material Design 2,
/// "Easing"]).
pub(crate) fn amount(shown: f32) -> f32 {
    EaseFunction::CubicOut.sample_clamped(shown)
}

fn fade_out(
    time: Res<Time>,
    mut roots: Query<(Entity, &FadeOut, &mut Left)>,
    mut subtrees: Subtrees,
    mut commands: Commands,
) {
    for (root, fade, mut left) in &mut roots {
        left.0 = (left.0 - time.delta_secs() / fade.secs).max(0.0);
        if left.0 == 0.0 {
            commands.entity(root).despawn();
        } else {
            subtrees.lay(root, Some(amount(left.0)), &mut commands);
        }
    }
}

fn fade_to(
    time: Res<Time>,
    mut roots: Query<(Entity, &FadeTo, &mut Shown, &mut Visibility), Without<FadeOut>>,
    mut subtrees: Subtrees,
    mut commands: Commands,
) {
    for (root, fade, mut shown, mut visibility) in &mut roots {
        let goal = if fade.shown { 1.0 } else { 0.0 };
        if shown.0 == goal {
            continue;
        }
        let step = if fade.secs > 0.0 {
            time.delta_secs() / fade.secs
        } else {
            f32::INFINITY
        };
        shown.0 += step.copysign(goal - shown.0);
        if fade.shown && *visibility == Visibility::Hidden {
            *visibility = Visibility::Inherited;
        }
        let past = if fade.shown {
            shown.0 >= goal
        } else {
            shown.0 <= goal
        };
        if past {
            shown.0 = goal;
            subtrees.lay(root, None, &mut commands);
            if !fade.shown {
                *visibility = Visibility::Hidden;
            }
        } else {
            subtrees.lay(root, Some(amount(shown.0)), &mut commands);
        }
    }
}

/// The alpha a colour had and the one the fade wrote over it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Alpha {
    found: f32,
    written: f32,
}

/// What a fade wrote on one node.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Faded {
    background: Option<Alpha>,
    border: [Option<Alpha>; 4],
    image: Option<Alpha>,
    text: Option<Alpha>,
    shadow: Option<Alpha>,
}

type Colours = (
    Option<&'static mut BackgroundColor>,
    Option<&'static mut BorderColor>,
    Option<&'static mut ImageNode>,
    Option<&'static mut TextColor>,
    Option<&'static mut TextShadow>,
    Option<&'static Faded>,
);

/// The colours of a subtree, for a fade to lay its factor over.
#[derive(SystemParam)]
pub(crate) struct Subtrees<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    colours: Query<'w, 's, Colours>,
}

impl Subtrees<'_, '_> {
    /// Lays `factor` over `root` and everything in it; `None` ends the fade and
    /// gives back what is still the fade's.
    pub(crate) fn lay(&mut self, root: Entity, factor: Option<f32>, commands: &mut Commands) {
        for node in std::iter::once(root).chain(self.children.iter_descendants(root)) {
            let Ok((background, border, image, text, shadow, faded)) = self.colours.get_mut(node)
            else {
                continue;
            };
            let mut now = faded.copied().unwrap_or_default();
            let lay = |slot: &mut Option<Alpha>, mut colour: Color| {
                match factor {
                    Some(factor) => lay_over(slot, &mut colour, factor),
                    None => give_back(*slot, &mut colour),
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
            if let Some(mut c) = shadow {
                let next = lay(&mut now.shadow, c.color);
                if next != c.color {
                    c.color = next;
                }
            }
            match factor {
                None if faded.is_some() => {
                    commands.entity(node).remove::<Faded>();
                }
                Some(_) if faded != Some(&now) => {
                    commands.entity(node).insert(now);
                }
                _ => {}
            }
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

    use super::*;

    /// Halfway, the root and what is in it are see-through; at the end the
    /// root is gone.
    #[test]
    fn a_faded_out_root_goes_at_the_end() {
        let mut app = App::new();
        app.init_resource::<Time>().add_plugins(FadePlugin);
        let root = app
            .world_mut()
            .spawn((
                Node::default(),
                BackgroundColor(Color::WHITE),
                FadeOut { secs: 0.5 },
            ))
            .id();
        let shadow = TextShadow {
            color: Color::BLACK,
            ..default()
        };
        let text = app
            .world_mut()
            .spawn((
                Node::default(),
                TextColor(Color::WHITE),
                shadow,
                ChildOf(root),
            ))
            .id();
        let pass = |app: &mut App, secs: f32| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            app.update();
        };
        pass(&mut app, 0.25);
        let half = app.world().get::<BackgroundColor>(root).unwrap().0.alpha();
        assert!(0.0 < half && half < 1.0, "{half}");
        assert_eq!(app.world().get::<TextColor>(text).unwrap().0.alpha(), half);
        assert_eq!(
            app.world().get::<TextShadow>(text).unwrap().color.alpha(),
            half
        );

        pass(&mut app, 0.5);
        assert!(app.world().get_entity(root).is_err());
        assert!(app.world().get_entity(text).is_err());
    }

    /// The way out ends hidden with the colours given back, the way in shows
    /// the root again, and turned around halfway it runs back from there.
    #[test]
    fn a_root_faded_to_hidden_stays() {
        let mut app = App::new();
        app.init_resource::<Time>().add_plugins(FadePlugin);
        let root = app
            .world_mut()
            .spawn((
                Node::default(),
                BackgroundColor(Color::WHITE),
                FadeTo {
                    shown: false,
                    secs: 0.5,
                },
            ))
            .id();
        let pass = |app: &mut App, secs: f32| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            app.update();
        };
        let alpha = |app: &App| app.world().get::<BackgroundColor>(root).unwrap().0.alpha();
        let visibility = |app: &App| *app.world().get::<Visibility>(root).unwrap();

        pass(&mut app, 0.25);
        let half = alpha(&app);
        assert!(0.0 < half && half < 1.0, "{half}");
        pass(&mut app, 0.5);
        assert_eq!(visibility(&app), Visibility::Hidden);
        assert_eq!(alpha(&app), 1.0);

        app.world_mut().get_mut::<FadeTo>(root).unwrap().shown = true;
        pass(&mut app, 0.25);
        assert_eq!(visibility(&app), Visibility::Inherited);
        assert_eq!(alpha(&app), half);
        app.world_mut().get_mut::<FadeTo>(root).unwrap().shown = false;
        pass(&mut app, 0.125);
        assert!(alpha(&app) < half, "runs back from halfway");
    }

    /// A root that appears is unseen in its first frame already and comes in
    /// from there; faded out halfway, it goes out from where it stands.
    #[test]
    fn an_appearing_root_comes_in_from_unseen() {
        let mut app = App::new();
        app.init_resource::<Time>().add_plugins(FadePlugin);
        let root = app
            .world_mut()
            .spawn((Node::default(), BackgroundColor(Color::WHITE)))
            .insert(FadeTo::appear(0.5))
            .id();
        let pass = |app: &mut App, secs: f32| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            app.update();
        };
        let alpha = |app: &App| app.world().get::<BackgroundColor>(root).unwrap().0.alpha();

        pass(&mut app, 0.01);
        assert!(alpha(&app) < 0.1, "{}", alpha(&app));
        pass(&mut app, 0.24);
        let half = alpha(&app);
        app.world_mut()
            .entity_mut(root)
            .insert(FadeOut { secs: 0.5 });
        pass(&mut app, 0.01);
        assert!(0.0 < alpha(&app) && alpha(&app) < half, "{}", alpha(&app));
        pass(&mut app, 0.5);
        assert!(app.world().get_entity(root).is_err());
    }

    #[test]
    fn a_root_that_waits_comes_in_later() {
        let mut app = App::new();
        app.init_resource::<Time>().add_plugins(FadePlugin);
        let parts = (Node::default(), BackgroundColor(Color::WHITE));
        let appearing = FadeTo::appear_after(1.0, 0.5);
        let root = app.world_mut().spawn(parts).insert(appearing).id();
        let mut alpha_after = |secs: f32| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            app.update();
            app.world().get::<BackgroundColor>(root).unwrap().0.alpha()
        };
        assert_eq!(alpha_after(0.5), 0.0);
        assert_eq!(alpha_after(0.45), 0.0);
        let half = alpha_after(0.3);
        assert!(0.0 < half && half < 1.0, "{half}");
        assert_eq!(alpha_after(0.3), 1.0);
    }
}
