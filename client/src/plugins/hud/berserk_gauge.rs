//! The gauge of the berserk around the portrait: an orb for each point, and what burns there
//! while the player's own character is in berserk [F OpenVSRO, e404152d5].
//!
//! Idea: the points are gone as soon as the berserk begins, yet the orbs stay, each with a flame,
//! and go out one after the other over the time of it. A light on the portrait and a glow around
//! the panel last as long as all of it. So each part only has to know whether it shines now, and
//! glides there. A character with a level of the berserk has all of it in another colour.

use bevy::prelude::*;
use packets::agent::prelude::{BERSERK_SECONDS, BODY_STATE_BERSERK};

use super::flipbook::Flipbook;
use super::game_window::scaled;
use super::player_mini_info::{
    PlayerMiniInfoRoot, PlayerVitals, BERSERK_FULL_GAUGE, JAHWAN_GLOW_RECT, JAHWAN_GLOW_SHEET,
};
use super::scale::hud_scale;
use crate::plugins::net::berserk::BerserkLevel;
use crate::plugins::net::entities::BodyState;
use crate::plugins::player::Player;

type PanelRect = (f32, f32, f32, f32);

const COUNT: usize = BERSERK_FULL_GAUGE as usize;
/// `ifplayerminiinfo.txt` ids 7 to 11, from the orb that goes out first. The points light them
/// from the last one.
const ORBS: [PanelRect; COUNT] = [
    (7.0, 13.0, 8.0, 8.0),
    (4.0, 28.0, 8.0, 8.0),
    (7.0, 43.0, 8.0, 8.0),
    (17.0, 54.0, 8.0, 8.0),
    (31.0, 60.0, 8.0, 8.0),
];
/// Ids 40 to 44, the flames of the orbs.
const FLAMES: [PanelRect; COUNT] = [
    (2.0, -6.0, 16.0, 28.0),
    (-1.0, 9.0, 16.0, 28.0),
    (2.0, 24.0, 16.0, 28.0),
    (12.0, 35.0, 16.0, 28.0),
    (26.0, 41.0, 16.0, 28.0),
];
/// Id 45, the light on the portrait.
const FACE: PanelRect = (15.0, 7.0, 48.0, 48.0);

/// The pictures of a flame. The sheet is eight pixels higher than its two rows.
const BURN: Flipbook = Flipbook {
    frame_count: 12,
    cols: 8,
    rows: 2,
    frame_ms: 50.0,
    sheet: (128.0, 56.0),
};
/// How many pictures each flame is ahead of the one before, so that no two look alike. In the
/// original chance decides.
const AHEAD: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Glow,
    Orb(usize),
    Flame(usize),
    Face,
}

impl Part {
    /// The end of its picture's name, its place on the panel, and the piece of the picture that
    /// it shows.
    fn look(self) -> (&'static str, PanelRect, Option<Rect>) {
        match self {
            Part::Glow => {
                let (width, height) = JAHWAN_GLOW_SHEET;
                let piece = Rect::new(0.0, 0.0, width, height);
                ("_glow", JAHWAN_GLOW_RECT, Some(piece))
            }
            Part::Orb(orb) => ("", ORBS[orb], None),
            Part::Flame(orb) => ("_burn", FLAMES[orb], Some(BURN.frame_rect(0))),
            Part::Face => ("_face", FACE, None),
        }
    }

    /// Whether it shines with so many `points`, and so many seconds after a berserk began.
    fn shines(self, points: u8, raging: Option<f32>) -> bool {
        let lasts = BERSERK_SECONDS as f32;
        let burns = |until: f32| raging.is_some_and(|seconds| seconds < until);
        let is_left = |orb: usize| burns(lasts / COUNT as f32 * (orb + 1) as f32);
        match self {
            Part::Glow | Part::Face => burns(lasts),
            Part::Orb(orb) => is_left(orb) || orb + usize::from(points) >= COUNT,
            Part::Flame(orb) => is_left(orb),
        }
    }

    /// How many seconds it takes to go out. All but the orbs also take them to light up.
    fn fade(self) -> f32 {
        match self {
            Part::Glow | Part::Face => 3.0,
            Part::Orb(_) | Part::Flame(_) => 1.0,
        }
    }
}

/// A part on the panel, with its picture for a character without a level of the berserk and for
/// one with a level.
#[derive(Component)]
struct GaugePart {
    part: Part,
    pictures: [Handle<Image>; 2],
}

/// Puts the parts on a new panel, dark: the glow under all that is there, the others over it.
fn build(
    panels: Query<Entity, Added<PlayerMiniInfoRoot>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for panel in &panels {
        let mut spawn = |part: Part| {
            let (end, rect, piece) = part.look();
            let pictures = ["", "_02"].map(|set| {
                let name = format!("pmi_jahwan{set}{end}.ddj");
                asset_server.load(format!("media://interface/playerminiinfo/{name}"))
            });
            let picture = ImageNode {
                image: pictures[0].clone(),
                image_mode: NodeImageMode::Stretch,
                rect: piece,
                color: Color::WHITE.with_alpha(0.0),
                ..default()
            };
            let (left, top, width, height) = scaled(rect, hud_scale());
            let place = Node {
                position_type: PositionType::Absolute,
                left: px(left),
                top: px(top),
                width: px(width),
                height: px(height),
                ..default()
            };
            let part = GaugePart { part, pictures };
            commands
                .spawn((part, picture, place, Pickable::IGNORE))
                .id()
        };
        let glow = spawn(Part::Glow);
        let orbs = (0..COUNT).map(Part::Orb);
        let flames = (0..COUNT).map(Part::Flame);
        let others = orbs.chain(flames).chain([Part::Face]);
        let others: Vec<Entity> = others.map(&mut spawn).collect();
        let mut panel = commands.entity(panel);
        panel.insert_children(0, &[glow]).add_children(&others);
    }
}

fn show(
    vitals: Res<PlayerVitals>,
    own: Query<(Ref<BodyState>, Option<&BerserkLevel>), With<Player>>,
    time: Res<Time>,
    mut parts: Query<(&GaugePart, &mut ImageNode)>,
    mut begun: Local<Option<f32>>,
) {
    let now = time.elapsed_secs();
    let own = own.single().ok();
    let raging = own.as_ref().map(|(state, _)| state);
    let raging = raging.filter(|state| state.0 == BODY_STATE_BERSERK);
    // Nobody knows how much is left of the berserk in which one comes into the game.
    let begins = raging.is_some_and(|state| state.is_changed() && !state.is_added());
    *begun = begun.filter(|_| raging.is_some());
    *begun = begun.or(begins.then_some(now));

    let level = own.as_ref().and_then(|(_, level)| *level);
    let set = usize::from(level.is_some_and(|level| level.0 > 0));
    let seconds = begun.map(|begun| now - begun);
    for (GaugePart { part, pictures }, mut node) in &mut parts {
        if node.image != pictures[set] {
            node.image = pictures[set].clone();
        }
        let step = time.delta_secs() / part.fade();
        let light = node.color.alpha();
        let light = match (part.shines(vitals.berserk_pips, seconds), part) {
            (true, Part::Orb(_)) => 1.0,
            (true, _) => (light + step).min(1.0),
            (false, _) => (light - step).max(0.0),
        };
        if node.color.alpha() != light {
            node.color.set_alpha(light);
        }
        let piece = match part {
            Part::Flame(orb) if light > 0.0 => {
                Some(BURN.frame_rect(BURN.frame_at(now) + orb * AHEAD))
            }
            _ => node.rect,
        };
        if node.rect != piece {
            node.rect = piece;
        }
    }
}

pub struct BerserkGaugePlugin;

impl Plugin for BerserkGaugePlugin {
    fn build(&self, app: &mut App) {
        let systems = (build, show).chain().run_if(super::hud_scenes);
        app.add_systems(Update, systems);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;
    use packets::agent::prelude::BODY_STATE_NONE;

    use super::*;

    /// A quarter of a second a frame, the most that the clock of the game takes at once.
    const FRAMES: f32 = 4.0;

    fn app() -> App {
        let frame = Duration::from_secs_f32(1.0 / FRAMES);
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<PlayerVitals>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .add_systems(Update, (build, show).chain());
        app.world_mut().spawn(PlayerMiniInfoRoot);
        app
    }

    /// The parts that are bright `seconds` later.
    fn bright(app: &mut App, seconds: f32) -> Vec<Part> {
        for _ in 0..(seconds * FRAMES) as usize {
            app.update();
        }
        let mut parts = app.world_mut().query::<(&GaugePart, &ImageNode)>();
        let parts = parts.iter(app.world());
        let bright = parts.filter(|(_, node)| node.color.alpha() > 0.9);
        bright.map(|(part, _)| part.part).collect()
    }

    fn rage(app: &mut App, own: Entity) {
        app.world_mut().resource_mut::<PlayerVitals>().berserk_pips = 0;
        let state = BodyState(BODY_STATE_BERSERK);
        app.world_mut().entity_mut(own).insert(state);
    }

    #[test]
    fn the_orbs_of_the_points_burn_in_a_berserk_and_go_out_one_after_the_other() {
        let mut app = app();
        app.world_mut().resource_mut::<PlayerVitals>().berserk_pips = 2;
        let own = (Player, BodyState(BODY_STATE_NONE));
        let own = app.world_mut().spawn(own).id();
        assert_eq!(bright(&mut app, 1.0), [Part::Orb(3), Part::Orb(4)]);

        rage(&mut app, own);
        let mut all = bright(&mut app, 4.0);
        assert_eq!(all.len(), 12);
        for orb in 0..COUNT {
            // 14 s after it began, then each 12 s
            let gone = bright(&mut app, if orb == 0 { 10.0 } else { 12.0 });
            all.retain(|part| ![Part::Orb(orb), Part::Flame(orb)].contains(part));
            let glows = [Part::Glow, Part::Face];
            all.retain(|part| orb < COUNT - 1 || !glows.contains(part));
            assert_eq!(gone, all);
        }
    }

    #[test]
    fn a_berserk_that_ends_early_takes_all_along() {
        let mut app = app();
        let own = (Player, BodyState(BODY_STATE_NONE));
        let own = app.world_mut().spawn(own).id();
        app.update();
        rage(&mut app, own);
        assert_eq!(bright(&mut app, 4.0).len(), 12);
        let state = BodyState(BODY_STATE_NONE);
        app.world_mut().entity_mut(own).insert(state);
        assert!(bright(&mut app, 1.0).is_empty());
    }

    #[test]
    fn a_level_changes_the_pictures() {
        let mut app = app();
        // It came into the game in berserk, so nothing burns.
        let own = (Player, BodyState(BODY_STATE_BERSERK), BerserkLevel(1));
        app.world_mut().spawn(own);
        assert!(bright(&mut app, 4.0).is_empty());
        let mut nodes = app.world_mut().query::<(&GaugePart, &ImageNode)>();
        for (part, node) in nodes.iter(app.world()) {
            let path = node.image.path().map(|path| path.to_string());
            let end = format!("pmi_jahwan_02{}.ddj", part.part.look().0);
            assert!(path.is_some_and(|path| path.ends_with(&end)));
        }
    }
}
