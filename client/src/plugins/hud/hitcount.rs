//! The numbers that rise from whoever is hit.
//!
//! Size, way and time are the original's [F OpenVSRO, e404152d5]. It gives them for a screen of
//! 1600 by 1200 and stretches them with the window, each side by itself. A number stays where
//! the blow landed; who was hit walks on without it.
//!
//! The pictures are the `_player` ones, white with a black shadow: a tint colours the white and
//! leaves the shadow, so they serve for every colour. The `_enemy` ones are the same in red, and
//! those without a suffix lack the shadow. "Resist" has no such picture, but its shadow alone.

use bevy::prelude::*;
use bevy::ui::{UiTargetCamera, UiTransform};
use bevy::window::PrimaryWindow;
use sro_ui::screen::UiScreen;

use crate::plugins::camera::PlayerCamera;
use crate::plugins::combat::{DamagePopup, HitcountSet};
use crate::plugins::hud::layer;
use crate::plugins::hud::world_anchor::{move_ui_node, WorldAnchorRoot};
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::player::Player;
use crate::scenes::SceneState;

/// The screen the original measures its numbers on.
const SCREEN: Vec2 = Vec2::new(1600.0, 1200.0);
/// A number starts this far over the feet of who was hit, however tall.
const OVER_FEET: f32 = 20.0;
/// And one of points, which is about the middle of a body.
const MIDDLE: f32 = 10.0;
const POINTS: Color = Color::srgb(0.227, 0.227, 1.0);
/// It rises so far in the second it lives.
const RISE: f32 = 50.0;
/// The blows of others show this near to the own figure.
const NEAR: f32 = 200.0;
/// So many numbers from the fights of others at once. Ours: the original draws them all.
const MOST_OF_OTHERS: usize = 64;

/// The player earned points in a fight of two teams. They come from the middle of its body and go
/// down, in blue [F OpenVSRO, e404152d5].
#[derive(Message, Clone, Copy, Debug)]
pub struct PointsEarned(pub u32);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Normal,
    Critical,
    Blocked,
    Resisted,
}

impl Kind {
    fn of(popup: &DamagePopup) -> Self {
        match popup {
            DamagePopup { resisted: true, .. } => Kind::Resisted,
            DamagePopup { blocked: true, .. } => Kind::Blocked,
            DamagePopup { critical: true, .. } => Kind::Critical,
            _ => Kind::Normal,
        }
    }

    /// How far the next number over the same victim pushes this one up, and all before it.
    fn room(self) -> f32 {
        match self {
            Kind::Normal => 40.0,
            Kind::Critical => 80.0,
            Kind::Blocked | Kind::Resisted => 50.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Picture {
    Digit(u32),
    Critical,
    Blocking,
    ResistShadow,
    Resist,
}

/// What a number shows around its middle, from the back to the front. A blow that took nothing
/// shows no digit.
fn pictures(kind: Kind, amount: u32) -> Vec<(Picture, Rect)> {
    let at = |x, y, size| Rect::from_center_size(Vec2::new(x, y), size);
    let alone = at(0.0, 0.0, Vec2::new(120.0, 56.0));
    let (digit, step) = match kind {
        Kind::Normal => (Vec2::new(24.0, 40.0), 22.0),
        Kind::Critical => (Vec2::new(36.0, 60.0), 33.0),
        Kind::Blocked => return vec![(Picture::Blocking, alone)],
        Kind::Resisted => return vec![(Picture::ResistShadow, alone), (Picture::Resist, alone)],
    };
    let word =
        (kind == Kind::Critical).then(|| (Picture::Critical, at(0.0, 45.0, Vec2::new(96.0, 24.0))));
    let last = amount.checked_ilog10();
    let right = last.map_or(0.0, |last| step * last as f32 / 2.0);
    let digits = last.into_iter().flat_map(|last| 0..=last).map(|place| {
        let value = amount / 10_u32.pow(place) % 10;
        let x = right - step * place as f32;
        (Picture::Digit(value), at(x, 0.0, digit))
    });
    word.into_iter().chain(digits).collect()
}

/// Whether somebody struck, or it only took health: a fire, a poison, a part of a hit on another.
fn is_blow(set: HitcountSet) -> bool {
    match set {
        HitcountSet::Dealt | HitcountSet::Received | HitcountSet::Other => true,
        HitcountSet::Ailment { .. } | HitcountSet::Part { .. } => false,
    }
}

/// Red and white are blows, on a player and on anybody else, whoever strikes. Yellow and orange
/// are what nobody struck.
fn colour(set: HitcountSet, on_player: bool) -> Color {
    match (is_blow(set), on_player) {
        (true, true) => Color::srgb_u8(0xFF, 0x3A, 0x3A),
        (true, false) => Color::WHITE,
        (false, true) => Color::srgb_u8(0xFF, 0xD3, 0x3A),
        (false, false) => Color::srgb_u8(0xFF, 0x71, 0x3A),
    }
}

/// A number over the world, on its [`WorldAnchorRoot`].
#[derive(Component, Debug)]
struct HitNumber {
    victim: Entity,
    at: Vec3,
    kind: Kind,
    /// The own figure struck or was struck.
    mine: bool,
    /// It goes down where the others go up.
    sinks: bool,
    age: f32,
    /// It rises from here, since that age, up to there.
    from: f32,
    since: f32,
    to: f32,
}

impl HitNumber {
    fn new(victim: Entity, at: Vec3, kind: Kind, mine: bool) -> Self {
        Self {
            victim,
            at,
            kind,
            mine,
            sinks: false,
            age: 0.0,
            from: 0.0,
            since: 0.0,
            to: RISE,
        }
    }

    fn height(&self) -> f32 {
        self.from + (self.to - self.from) * (self.age - self.since).min(1.0)
    }

    fn opacity(&self) -> f32 {
        (2.0 - 2.0 * self.age).clamp(0.0, 1.0)
    }

    /// Up at once, and on from there for another second.
    fn push(&mut self, room: f32) {
        self.from = self.height() + room;
        self.since = self.age;
        self.to += room;
    }
}

#[derive(Resource)]
struct NumberArt {
    digits: [Handle<Image>; 10],
    critical: Handle<Image>,
    blocking: Handle<Image>,
    resist_shadow: Handle<Image>,
    resist: Handle<Image>,
}

impl NumberArt {
    fn of(&self, picture: Picture) -> Handle<Image> {
        let image = match picture {
            Picture::Digit(value) => &self.digits[value as usize],
            Picture::Critical => &self.critical,
            Picture::Blocking => &self.blocking,
            Picture::ResistShadow => &self.resist_shadow,
            Picture::Resist => &self.resist,
        };
        image.clone()
    }
}

fn load_art(assets: Res<AssetServer>, mut commands: Commands) {
    let load = |name: String| assets.load(format!("media://interface/hitcount/{name}.ddj"));
    commands.insert_resource(NumberArt {
        digits: std::array::from_fn(|value| load(format!("hitcount_player_{value}"))),
        critical: load("critical_player".into()),
        blocking: load("blocking_player".into()),
        resist_shadow: load("resist_shadow".into()),
        resist: load("resist".into()),
    });
}

fn drop_art(mut commands: Commands) {
    commands.remove_resource::<NumberArt>();
}

/// Pushes what is over the `victim` already, for one more.
fn make_room<'a>(victim: Entity, numbers: impl Iterator<Item = &'a mut HitNumber>) {
    let mut earlier: Vec<_> = numbers.filter(|number| number.victim == victim).collect();
    let newest = earlier.iter().min_by(|a, b| a.age.total_cmp(&b.age));
    if let Some(room) = newest.map(|newest| newest.kind.room()) {
        earlier.iter_mut().for_each(|number| number.push(room));
    }
}

/// Raises a number for every blow that lands now, and for what the player earned.
#[allow(clippy::too_many_arguments)]
fn raise_numbers(
    time: Res<Time>,
    art: Res<NumberArt>,
    hud: Query<Entity, With<Camera2d>>,
    me: Query<(Entity, &GlobalTransform), With<Player>>,
    figures: Query<(&GlobalTransform, Option<&RemoteEntity>)>,
    mut popups: MessageReader<DamagePopup>,
    mut earned: MessageReader<PointsEarned>,
    mut coming: Local<Vec<(f32, DamagePopup)>>,
    mut numbers: Query<&mut HitNumber>,
    mut commands: Commands,
) {
    if art.is_added() {
        // Left over from the last stay in the world.
        coming.clear();
    }
    coming.extend(popups.read().map(|popup| (popup.delay, popup.clone())));
    let mut landed = Vec::new();
    coming.retain_mut(|(left, popup)| {
        *left -= time.delta_secs();
        let lands = *left <= 0.0;
        if lands {
            landed.push(popup.clone());
        }
        !lands
    });
    let Some(hud) = hud.iter().next() else {
        return;
    };

    let me = me.single().ok();
    let mut of_others = numbers.iter().filter(|number| !number.mine).count();
    let mut raised: Vec<(HitNumber, Vec<(Picture, Rect)>, Color)> = Vec::new();
    for popup in landed {
        let victim = popup.anchor;
        let (feet, figure) = figures
            .get(victim)
            .map_or((popup.world, None), |(feet, figure)| {
                (feet.translation(), figure)
            });
        let on_me = me.is_some_and(|(me, _)| me == victim);
        let mine = on_me || popup.set == HitcountSet::Dealt;
        let near = me.is_some_and(|(_, me)| me.translation().distance(feet) < NEAR);
        let in_reach = near || !is_blow(popup.set);
        let kind = Kind::of(&popup);
        let shown = pictures(kind, popup.amount);
        if shown.is_empty() || !mine && (!in_reach || of_others >= MOST_OF_OTHERS) {
            continue;
        }
        of_others += usize::from(!mine);

        let raised_now = raised.iter_mut().rev().map(|(number, ..)| number);
        make_room(
            victim,
            raised_now.chain(numbers.iter_mut().map(Mut::into_inner)),
        );
        let number = HitNumber::new(victim, feet + Vec3::Y * OVER_FEET, kind, mine);
        let on_player = on_me || figure == Some(&RemoteEntity::Player);
        raised.push((number, shown, colour(popup.set, on_player)));
    }
    for &PointsEarned(points) in earned.read() {
        let Some((me, feet)) = me else {
            continue;
        };
        let raised_now = raised.iter_mut().rev().map(|(number, ..)| number);
        make_room(
            me,
            raised_now.chain(numbers.iter_mut().map(Mut::into_inner)),
        );
        let at = feet.translation() + Vec3::Y * MIDDLE;
        let number = HitNumber {
            sinks: true,
            ..HitNumber::new(me, at, Kind::Normal, true)
        };
        raised.push((number, pictures(Kind::Normal, points), POINTS));
    }

    for (number, shown, colour) in raised {
        let root = (
            number,
            WorldAnchorRoot,
            UiTargetCamera(hud),
            layer::DAMAGE,
            Visibility::Hidden,
            DespawnOnExit(SceneState::GameWorld),
        );
        commands.spawn(root).with_children(|root| {
            for (picture, place) in shown {
                let parts = |side: Vec2| 100.0 * side / SCREEN;
                let (corner, size) = (parts(place.min), parts(place.size()));
                root.spawn((
                    ImageNode {
                        image: art.of(picture),
                        color: colour,
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        left: vw(corner.x),
                        top: vh(corner.y),
                        width: vw(size.x),
                        height: vh(size.y),
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
            }
        });
    }
}

/// Lets the numbers rise and fade, and ends them.
fn move_numbers(
    time: Res<Time>,
    window: Single<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<PlayerCamera>>,
    mut numbers: Query<(
        Entity,
        &mut HitNumber,
        &mut UiTransform,
        &mut Visibility,
        &Children,
    )>,
    mut images: Query<&mut ImageNode>,
    mut commands: Commands,
    screen: UiScreen,
) {
    let stretch = window.size().y / SCREEN.y;
    let camera = cameras.iter().find(|(camera, _)| camera.is_active);
    for (root, mut number, mut place, mut visibility, pictures) in &mut numbers {
        number.age += time.delta_secs();
        let opacity = number.opacity();
        if opacity <= 0.0 {
            commands.entity(root).despawn();
            continue;
        }
        let point = camera.and_then(|(camera, eye)| camera.world_to_viewport(eye, number.at).ok());
        let shown = point.map_or(Visibility::Hidden, |_| Visibility::Inherited);
        visibility.set_if_neq(shown);
        if let Some(point) = point {
            let up = if number.sinks { -1.0 } else { 1.0 };
            let way = Vec2::Y * up * number.height() * stretch;
            move_ui_node(&mut place, screen.ui(point - way));
        }
        for &picture in pictures {
            // Bevy lays an image out again whenever it is written.
            if let Ok(mut image) = images.get_mut(picture) {
                if image.color.alpha() != opacity {
                    image.color.set_alpha(opacity);
                }
            }
        }
    }
}

pub struct HitcountPlugin;

impl Plugin for HitcountPlugin {
    fn build(&self, app: &mut App) {
        let numbers = (raise_numbers, move_numbers).chain();
        app.add_message::<PointsEarned>()
            .add_systems(OnEnter(SceneState::GameWorld), load_art)
            .add_systems(OnExit(SceneState::GameWorld), drop_art)
            .add_systems(Update, numbers.run_if(in_state(SceneState::GameWorld)));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_pictures_stand_around_the_middle() {
        let places = |kind, amount| {
            let shown = pictures(kind, amount).into_iter();
            Vec::from_iter(shown.map(|(picture, place)| (picture, place.center(), place.size())))
        };
        let digit = |value, x| (Picture::Digit(value), Vec2::new(x, 0.0));

        let normal = places(Kind::Normal, 1803);
        assert!(normal
            .iter()
            .all(|(.., size)| *size == Vec2::new(24.0, 40.0)));
        let normal = Vec::from_iter(normal.into_iter().map(|(what, at, _)| (what, at)));
        let digits = [
            digit(3, 33.0),
            digit(0, 11.0),
            digit(8, -11.0),
            digit(1, -33.0),
        ];
        assert_eq!(normal, digits);

        let critical = places(Kind::Critical, 25);
        let word = (
            Picture::Critical,
            Vec2::new(0.0, 45.0),
            Vec2::new(96.0, 24.0),
        );
        assert_eq!(critical[0], word);
        assert!(critical[1..]
            .iter()
            .all(|(.., size)| *size == Vec2::new(36.0, 60.0)));
        let critical = Vec::from_iter(critical[1..].iter().map(|&(what, at, _)| (what, at)));
        assert_eq!(critical, [digit(5, 16.5), digit(2, -16.5)]);

        let word = |picture| (picture, Vec2::ZERO, Vec2::new(120.0, 56.0));
        assert_eq!(places(Kind::Blocked, 0), [word(Picture::Blocking)]);
        let resist = [Picture::ResistShadow, Picture::Resist].map(word);
        assert_eq!(places(Kind::Resisted, 0), resist);
    }

    #[test]
    fn a_blow_that_took_nothing_shows_no_digit() {
        assert!(pictures(Kind::Normal, 0).is_empty());
        let critical = pictures(Kind::Critical, 0);
        assert_eq!(critical.len(), 1);
        assert_eq!(critical[0].0, Picture::Critical);
    }

    fn number(age: f32) -> HitNumber {
        HitNumber {
            age,
            ..HitNumber::new(Entity::PLACEHOLDER, Vec3::ZERO, Kind::Normal, true)
        }
    }

    #[test]
    fn a_number_rises_for_a_second_and_fades_in_its_second_half() {
        let seen = |age| (number(age).height(), number(age).opacity());
        assert_eq!(seen(0.0), (0.0, 1.0));
        assert_eq!(seen(0.5), (25.0, 1.0));
        assert_eq!(seen(0.75), (37.5, 0.5));
        assert_eq!(seen(1.0), (50.0, 0.0));
    }

    #[test]
    fn a_pushed_number_jumps_up_and_rises_on() {
        let mut number = number(0.5);
        number.push(40.0);
        assert_eq!(number.height(), 65.0);
        number.age = 1.0;
        assert_eq!(number.height(), 77.5, "from 65 to 90, half the way");
        assert_eq!(number.opacity(), 0.0, "it lives no longer for that");
    }

    #[test]
    fn who_was_hit_gives_the_colour() {
        let shade = |set, on_player| {
            let Srgba {
                red, green, blue, ..
            } = colour(set, on_player).to_srgba();
            [red, green, blue].map(|part| (part * 255.0).round() as u8)
        };
        for set in [HitcountSet::Dealt, HitcountSet::Other] {
            assert_eq!(shade(set, false), [0xFF, 0xFF, 0xFF]);
            assert_eq!(shade(set, true), [0xFF, 0x3A, 0x3A]);
        }
        let burns = HitcountSet::Ailment { on_monster: true };
        for set in [burns, HitcountSet::Part { own: false }] {
            assert_eq!(shade(set, false), [0xFF, 0x71, 0x3A]);
            assert_eq!(shade(set, true), [0xFF, 0xD3, 0x3A]);
        }
    }

    /// The own figure in the middle of the world.
    fn arena() -> (App, Entity) {
        let mut app = App::new();
        let image = Handle::<Image>::default;
        app.add_plugins(TaskPoolPlugin::default())
            .init_resource::<Time>()
            .insert_resource(NumberArt {
                digits: std::array::from_fn(|_| image()),
                critical: image(),
                blocking: image(),
                resist_shadow: image(),
                resist: image(),
            })
            .add_message::<DamagePopup>()
            .add_message::<PointsEarned>()
            .add_systems(Update, raise_numbers);
        app.world_mut().spawn(Camera2d);
        let me = (Player, GlobalTransform::default());
        let me = app.world_mut().spawn(me).id();
        (app, me)
    }

    fn victim(app: &mut App, x: f32) -> Entity {
        let monster = (
            RemoteEntity::Monster,
            GlobalTransform::from_xyz(x, 5.0, 0.0),
        );
        app.world_mut().spawn(monster).id()
    }

    fn strike(app: &mut App, anchor: Entity, set: HitcountSet, delay: f32) {
        app.world_mut().write_message(DamagePopup {
            anchor,
            world: Vec3::ZERO,
            delay,
            amount: 7,
            critical: false,
            blocked: false,
            resisted: false,
            killing_blow: false,
            set,
            knockdown: None,
            blow: None,
        });
    }

    /// Whose numbers there are after so many seconds more.
    fn hit_after(app: &mut App, seconds: f32) -> Vec<Entity> {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(seconds));
        app.update();
        let mut numbers = app.world_mut().query::<&HitNumber>();
        numbers
            .iter(app.world())
            .map(|number| number.victim)
            .collect()
    }

    #[test]
    fn a_number_comes_when_the_blow_lands_and_grows_with_the_window() {
        let (mut app, _) = arena();
        let foe = victim(&mut app, 50.0);
        strike(&mut app, foe, HitcountSet::Dealt, 0.3);
        assert!(hit_after(&mut app, 0.2).is_empty());
        assert_eq!(hit_after(&mut app, 0.2), [foe]);

        let mut numbers = app.world_mut().query::<(&HitNumber, &Children)>();
        let (number, digits) = numbers.single(app.world()).expect("one number");
        assert_eq!(number.at, Vec3::new(50.0, 25.0, 0.0));
        let digit = app.world().get::<Node>(digits[0]).expect("a digit");
        assert_eq!((digit.width, digit.height), (vw(1.5), vh(40.0 / 12.0)));
        assert_eq!((digit.left, digit.top), (vw(-0.75), vh(-20.0 / 12.0)));
    }

    #[test]
    fn far_from_the_own_figure_only_its_own_blows_show() {
        let (mut app, _) = arena();
        let [near, far] = [199.0, 201.0].map(|x| victim(&mut app, x));
        for foe in [near, far] {
            strike(&mut app, foe, HitcountSet::Other, 0.0);
        }
        assert_eq!(hit_after(&mut app, 0.0), [near]);
        strike(&mut app, far, HitcountSet::Dealt, 0.0);
        assert_eq!(hit_after(&mut app, 0.0), [near, far]);
        let burns = HitcountSet::Ailment { on_monster: true };
        strike(&mut app, far, burns, 0.0);
        assert_eq!(hit_after(&mut app, 0.0), [near, far, far]);
    }

    #[test]
    fn earned_points_go_down_from_the_player() {
        let (mut app, me) = arena();
        strike(&mut app, me, HitcountSet::Received, 0.0);
        hit_after(&mut app, 0.0);
        app.world_mut().write_message(PointsEarned(6));
        assert_eq!(hit_after(&mut app, 0.0), [me, me]);
        let mut numbers = app.world_mut().query::<&HitNumber>();
        let ways = numbers
            .iter(app.world())
            .map(|number| (number.sinks, number.height()));
        assert_eq!(Vec::from_iter(ways), [(false, 40.0), (true, 0.0)]);
    }

    #[test]
    fn the_fights_of_others_leave_room_for_the_own_numbers() {
        let (mut app, me) = arena();
        let foe = victim(&mut app, 10.0);
        for _ in 0..MOST_OF_OTHERS + 5 {
            strike(&mut app, foe, HitcountSet::Other, 0.0);
        }
        strike(&mut app, me, HitcountSet::Received, 0.0);
        strike(&mut app, foe, HitcountSet::Dealt, 0.0);
        assert_eq!(hit_after(&mut app, 0.0).len(), MOST_OF_OTHERS + 2);
        strike(&mut app, foe, HitcountSet::Other, 0.0);
        assert_eq!(hit_after(&mut app, 0.0).len(), MOST_OF_OTHERS + 2);
    }

    #[test]
    fn a_new_number_pushes_those_before_it_over_the_same_victim() {
        let (mut app, _) = arena();
        let [foe, other] = [10.0, 20.0].map(|x| victim(&mut app, x));
        for anchor in [foe, other, foe, foe] {
            strike(&mut app, anchor, HitcountSet::Dealt, 0.0);
        }
        hit_after(&mut app, 0.0);
        strike(&mut app, foe, HitcountSet::Dealt, 0.0);
        hit_after(&mut app, 0.0);
        let mut numbers = app.world_mut().query::<&HitNumber>();
        let numbers = numbers.iter(app.world());
        let heights = numbers.map(|number| (number.victim, number.height()));
        let expected = [
            (foe, 120.0),
            (other, 0.0),
            (foe, 80.0),
            (foe, 40.0),
            (foe, 0.0),
        ];
        assert_eq!(Vec::from_iter(heights), expected);
    }
}
