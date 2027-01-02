//! The edge of the picture turns red while little is left of the own life (`hud.low_life_edge`).
//!
//! Idea: in a fight the eye is on the character and not on the bar in the corner. So the less is
//! left, the stronger the corners and the rim glow, behind the whole interface and never over the
//! middle. The glow breathes slowly and does not flash. The original has only the warning on the
//! panel of the player; its level is ours too.

use std::f32::consts::TAU;

use bevy::prelude::*;
use bevy::ui::{
    BackgroundGradient, ColorStop, RadialGradient, RadialGradientShape, UiPosition, UiTargetCamera,
};

use crate::plugins::config::ClientConfig;
use crate::plugins::hud::layer;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::scenes::SceneState;

/// The share of the life under which the original warns [F OpenVSRO, e404152d5].
const LOW: f32 = 0.3;
/// How strong the glow is right under [`LOW`], of 1: enough to be seen coming.
const WEAKEST: f32 = 0.35;
/// How opaque a corner is at the strongest: the world behind it can still be told.
const OPAQUE: f32 = 0.5;
/// Where the glow begins between the middle and a corner, in percent. The middle of a side is at
/// 71, so it has some of it too.
const BEGINS: f32 = 62.0;
/// How long the whole glow takes to come or go: a hit is felt at once, without a flash.
const FADE_SECS: f32 = 0.4;
/// One breath, and how much of the glow goes with it.
const BREATH_SECS: f32 = 2.0;
const BREATH: f32 = 0.2;

/// The glow, and how strong it is now, before its breath.
#[derive(Component, Default)]
struct LifeEdge(f32);

/// How strong the glow should be: 0 from [`LOW`] up, for the dead, and while the whole life is
/// unknown.
fn wanted(vitals: &PlayerVitals) -> f32 {
    let Some(whole) = vitals.max_hp.filter(|whole| *whole > 0) else {
        return 0.0;
    };
    let share = vitals.hp as f32 / whole as f32;
    if vitals.hp == 0 || share >= LOW {
        return 0.0;
    }
    WEAKEST + (1.0 - WEAKEST) * (1.0 - share / LOW)
}

/// The part of the glow that is there after so many seconds.
fn breath(seconds: f32) -> f32 {
    1.0 - BREATH * (0.5 - 0.5 * (seconds / BREATH_SECS * TAU).cos())
}

fn red(strength: f32) -> BackgroundGradient {
    let red = Color::srgb_u8(170, 0, 0);
    let stops = vec![
        ColorStop::percent(red.with_alpha(0.0), BEGINS),
        ColorStop::percent(red.with_alpha(OPAQUE * strength), 100.0),
    ];
    let corner = RadialGradientShape::FarthestCorner;
    RadialGradient::new(UiPosition::CENTER, corner, stops).into()
}

fn spawn(mut commands: Commands, cameras: Query<Entity, With<Camera2d>>) {
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    commands.spawn((
        LifeEdge::default(),
        Name::from("Life Edge"),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        red(0.0),
        Visibility::Hidden,
        layer::LIGHTNING,
        UiTargetCamera(camera),
        Pickable::IGNORE,
        DespawnOnExit(SceneState::GameWorld),
    ));
}

fn glow(
    time: Res<Time>,
    config: Res<ClientConfig>,
    vitals: Res<PlayerVitals>,
    mut edges: Query<(&mut LifeEdge, &mut BackgroundGradient, &mut Visibility)>,
) {
    let wanted = match config.hud.low_life_edge {
        true => wanted(&vitals),
        false => 0.0,
    };
    let step = time.delta_secs() / FADE_SECS;
    for (mut edge, mut gradient, mut visibility) in &mut edges {
        if edge.0 == 0.0 && wanted == 0.0 {
            continue;
        }
        edge.0 += (wanted - edge.0).clamp(-step, step);
        visibility.set_if_neq(match edge.0 > 0.0 {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
        *gradient = red(edge.0 * breath(time.elapsed_secs()));
    }
}

pub struct LifeEdgePlugin;

impl Plugin for LifeEdgePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(SceneState::GameWorld), spawn)
            .add_systems(Update, glow.run_if(in_state(SceneState::GameWorld)));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;

    fn with(hp: u32, max_hp: Option<u32>) -> PlayerVitals {
        PlayerVitals {
            hp,
            max_hp,
            ..default()
        }
    }

    #[test]
    fn the_less_is_left_the_stronger_it_glows() {
        let glows = [300, 299, 150, 1].map(|hp| wanted(&with(hp, Some(1000))));
        assert_eq!(glows[0], 0.0);
        assert!(glows[1] >= WEAKEST);
        assert!(glows[1] < glows[2] && glows[2] < glows[3]);
        assert!(glows[3] <= 1.0);
    }

    #[test]
    fn the_dead_and_the_unknown_do_not_glow() {
        for vitals in [with(0, Some(1000)), with(10, None), with(10, Some(0))] {
            assert_eq!(wanted(&vitals), 0.0);
        }
    }

    #[test]
    fn it_comes_with_the_wound_and_goes_with_the_potion() {
        let mut app = hud_app();
        let step = Duration::from_millis(100);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
        let mut shown = |hp: u32, low_life_edge: bool| {
            let world = app.world_mut();
            *world.resource_mut::<PlayerVitals>() = with(hp, Some(1000));
            world.resource_mut::<ClientConfig>().hud.low_life_edge = low_life_edge;
            for _ in 0..6 {
                app.update();
            }
            let world = app.world_mut();
            let mut edges = world.query_filtered::<&Visibility, With<LifeEdge>>();
            *edges.single(world).expect("one edge") == Visibility::Inherited
        };
        assert!(!shown(1000, true));
        assert!(shown(100, true));
        assert!(!shown(100, false), "switched off");
        assert!(shown(100, true));
        assert!(!shown(900, true));
    }
}
