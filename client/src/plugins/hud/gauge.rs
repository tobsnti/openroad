//! The gauge recipe lives in [`sro_ui::gauge`], which `spawn_node` builds
//! every `CIFGauge` of a layout with; here is its scene for the windows
//! built as scenes, and what makes a gauge [`Glide`].

use bevy::prelude::*;
use bevy::ui::UiSystems;
pub use sro_ui::gauge::{anchor_edges, gauge_art_node, gauge_crop_node, gauge_fill_width};

/// The art node of a gauge built by [`gauge`], so a site that repaints its art
/// (the target window swaps monster/NPC bars) can reach the `ImageNode`
/// without owning the recipe's node layout.
#[derive(Component, Default, Clone)]
pub struct GaugeArt;

/// The gauge as a BSN scene, for the `bsn!`-built windows: the returned scene's
/// root **is** the crop node, so a site adds its own fill marker next to it
/// (`MiniInfoHpFill gauge(..)`), exactly the way `label()` is used.
pub fn gauge(art: Handle<Image>, width: f32, height: f32) -> impl Scene {
    let (left, right) = anchor_edges();
    let fill = gauge_fill_width(1.0, width);
    bsn! {
        Node {
            position_type: PositionType::Absolute,
            left: {left},
            right: {right},
            top: px(0.0),
            width: {fill},
            height: px(height),
            overflow: {Overflow::clip()},
        }
        Pickable::IGNORE
        Children [
            GaugeArt
            ImageNode { image: {art}, image_mode: NodeImageMode::Stretch }
            Node {
                position_type: PositionType::Absolute,
                left: {left},
                right: {right},
                top: px(0.0),
                width: px(width),
                height: px(height),
            }
            Pickable::IGNORE
    ]
    }
}

/// The part of its way that a gauge goes in one step, and the steps in a second. The original takes
/// a step with every frame it draws [F OpenVSRO, e404152d5: CIFGauge::UpdateChildrenAndOrder]. How
/// many those are its data do not say: sixty is our choice.
const STEP: f32 = 0.1;
const STEPS_PER_SECOND: f32 = 60.0;
/// The opacity of the part between where a gauge is and where it goes
/// [F OpenVSRO, e404152d5: CIFGauge::DispatchEnabledPhases].
const BETWEEN: f32 = 96.0 / 255.0;

/// Goes on the crop of a gauge that glides to the share its window sets, instead of being there at
/// once: what was lost melts off, and what is gained shows ahead of the bar, half transparent.
///
/// Few gauges of the original do: HP and MP of the player's panel, HP and hunger of the pet under
/// it and of the pictures of the companions, the skill experience, and the player's own row in the
/// party window. The target, the other members, the bars over the heads and all others jump
/// [F OpenVSRO, e404152d5: CIFPlayerMiniInfo, CIFPetMiniInfo, CIFCOSStatus, CNIFUnderMenuBar,
/// CIFPartySlot]. With `hud.gauge_glide` the target and the other members glide too
/// ([`Glide::follow`]).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct Glide {
    target: f32,
    shown: f32,
    /// Whose share it is, on a gauge that shows one after another.
    whose: Option<u64>,
}

impl Glide {
    /// At `share` at once.
    pub fn at(share: f32) -> Self {
        let share = share.clamp(0.0, 1.0);
        Self {
            target: share,
            shown: share,
            whose: None,
        }
    }

    /// From where the gauge is on to `share`.
    pub fn to(self, share: f32) -> Self {
        Self {
            target: share.clamp(0.0, 1.0),
            ..self
        }
    }

    /// On to `share` if the gauge `glides` and showed the share of the same one before; what
    /// another had is no loss of this one, so for that the gauge is there at once.
    pub fn follow(self, whose: Option<u64>, share: f32, glides: bool) -> Self {
        let same = whose.is_some() && whose == self.whose;
        let next = match glides && same {
            true => self.to(share),
            false => Self::at(share),
        };
        Self { whose, ..next }
    }
}

/// The half-transparent bar under a gauge that glides, and the width of both when full.
#[derive(Component)]
struct Under {
    crop: Entity,
    track: f32,
}

pub struct GaugePlugin;

impl Plugin for GaugePlugin {
    fn build(&self, app: &mut App) {
        let draw = (lay_under, glide).chain().before(UiSystems::Prepare);
        app.add_systems(PostUpdate, draw);
    }
}

/// Lays the bar under each new gauge that glides: the same art, in a crop of its own.
fn lay_under(
    gauges: Query<(Entity, &Node, &ChildOf, &Children), (With<Glide>, Without<Under>)>,
    arts: Query<(&Node, &ImageNode)>,
    mut commands: Commands,
) {
    for (gauge, crop, track, parts) in &gauges {
        let Some((art, image)) = parts.iter().find_map(|part| arts.get(part).ok()) else {
            continue;
        };
        // the art of a layout has no size until its picture is there
        let Val::Px(width @ 1.0..) = art.width else {
            continue;
        };
        let image = ImageNode {
            color: Color::WHITE.with_alpha(BETWEEN),
            ..image.clone()
        };
        let under = commands
            .spawn((
                crop.clone(),
                Pickable::IGNORE,
                children![(art.clone(), image, Pickable::IGNORE)],
            ))
            .id();
        commands.entity(track.parent()).insert_child(0, under);
        commands.entity(gauge).insert(Under {
            crop: under,
            track: width,
        });
    }
}

/// Takes every gauge that is on its way a step further. The smaller of the share it is at and the
/// one it goes to is drawn full, the larger half transparent under it. A gauge that has arrived is
/// left alone, so the layout of the window runs only for one that moves.
fn glide(
    time: Res<Time>,
    mut gauges: Query<(&mut Glide, Ref<Under>, &mut Node)>,
    mut bars: Query<&mut Node, Without<Under>>,
) {
    let left = (1.0 - STEP).powf(time.delta_secs() * STEPS_PER_SECOND);
    for (mut gauge, under, mut crop) in &mut gauges {
        if gauge.shown == gauge.target && !gauge.is_changed() && !under.is_added() {
            continue;
        }
        let target = gauge.target;
        let mut shown = target + (gauge.shown - target) * left;
        if (shown - target).abs() * under.track < 0.5 {
            shown = target;
        }
        gauge.shown = shown;
        let larger = if shown == target {
            0.0
        } else {
            shown.max(target)
        };
        fill(&mut crop, shown.min(target), under.track);
        if let Ok(mut bar) = bars.get_mut(under.crop) {
            fill(&mut bar, larger, under.track);
        }
    }
}

/// Written only when it differs: every write to a `Node` lays its window out again.
fn fill(crop: &mut Mut<Node>, share: f32, track: f32) {
    let width = gauge_fill_width(share, track);
    if crop.width != width {
        crop.width = width;
    }
}

/// Lets the gauges of a test arrive: it reads where they go without waiting for them.
#[cfg(test)]
pub(super) fn arrive(app: &mut App) {
    let mut time = app.world_mut().resource_mut::<Time>();
    time.advance_by(std::time::Duration::from_secs(5));
    app.update();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A gauge 100 wide whose window has just set it full, drawn once.
    fn full_gauge() -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<Time>().add_plugins(GaugePlugin);
        let gauge = app
            .world_mut()
            .spawn((
                Glide::at(1.0),
                gauge_crop_node(Val::Px(0.0), 8.0),
                children![(gauge_art_node(100.0, 8.0), ImageNode::default())],
            ))
            .id();
        app.world_mut().spawn(Node::default()).add_child(gauge);
        app.update();
        (app, gauge)
    }

    fn set(app: &mut App, gauge: Entity, share: f32) {
        let mut gauge = app.world_mut().get_mut::<Glide>(gauge).unwrap();
        *gauge = gauge.to(share);
    }

    /// Lets `steps` sixtieths of a second pass in one frame.
    fn pass(app: &mut App, steps: f32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(steps / 60.0));
        app.update();
    }

    /// The widths of the bar and of the one under it, which its track holds first.
    fn widths(app: &App, gauge: Entity) -> (Val, Val) {
        let world = app.world();
        let track = world.get::<ChildOf>(gauge).unwrap().parent();
        let under = world.get::<Children>(track).unwrap()[0];
        let width = |crop| world.get::<Node>(crop).unwrap().width;
        assert_ne!(
            under, gauge,
            "the half-transparent bar lies under the gauge"
        );
        (width(gauge), width(under))
    }

    /// Damage: the bar is at once where it goes, and what is lost melts off half transparent, a
    /// tenth of the way per step. Healing: what is gained shows at once, and the bar grows into it.
    #[test]
    fn a_gauge_glides_to_the_share_its_window_sets() {
        let (mut app, gauge) = full_gauge();
        assert_eq!(widths(&app, gauge), (px(100), px(0)));

        set(&mut app, gauge, 0.5);
        pass(&mut app, 1.0);
        assert_eq!(widths(&app, gauge), (px(50), px(95)));
        // Two steps in one long frame go as far as in two short ones.
        pass(&mut app, 2.0);
        assert_eq!(widths(&app, gauge), (px(50), px(86)));
        arrive(&mut app);
        assert_eq!(widths(&app, gauge), (px(50), px(0)));

        set(&mut app, gauge, 1.0);
        pass(&mut app, 1.0);
        assert_eq!(widths(&app, gauge), (px(55), px(100)));
        arrive(&mut app);
        assert_eq!(widths(&app, gauge), (px(100), px(0)));
    }

    #[test]
    fn a_gauge_jumps_to_the_share_of_another() {
        let full = Glide::default().follow(Some(1), 1.0, true);
        assert_eq!((full.shown, full.target), (1.0, 1.0));
        let hit = full.follow(Some(1), 0.4, true);
        assert_eq!((hit.shown, hit.target), (1.0, 0.4));
        for next in [
            hit.follow(Some(2), 0.6, true),
            hit.follow(None, 0.6, true),
            hit.follow(Some(1), 0.6, false),
        ] {
            assert_eq!((next.shown, next.target), (0.6, 0.6));
        }
    }

    /// Nothing is written for a gauge that has arrived, so no window is laid out for it.
    #[test]
    fn a_gauge_that_has_arrived_is_left_alone() {
        #[derive(Resource, Default)]
        struct Written(usize);
        let (mut app, gauge) = full_gauge();
        set(&mut app, gauge, 0.5);
        app.init_resource::<Written>().add_systems(
            Last,
            |nodes: Query<(), Changed<Node>>, mut written: ResMut<Written>| {
                written.0 = nodes.iter().count();
            },
        );
        arrive(&mut app);
        arrive(&mut app);
        assert_eq!(app.world().resource::<Written>().0, 0);
    }
}
