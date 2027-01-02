//! What a kill gives flies from the dead monster to the character as orbs: green
//! ones for EXP, yellow ones for SP-EXP and violet ones for berserk points
//! [F OpenVSRO, e404152d5].
//!
//! Idea: the packets come while the monster still falls, so it carries what it
//! owes ([`Owed`]) until its death clip has ended. Then each [`Orb`] rests for a
//! moment, swings around and is drawn into the character's chest.

use std::f32::consts::FRAC_PI_3;

use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::prelude::{CharacterPointsUpdate, ReceiveExperience};
use rand::Rng;

use super::{Dying, TimedEffect};
use crate::assets::textdata::effectsound::SoundAddress;
use crate::commands::SkeletonBinding;
use crate::plugins::audio_events;
use crate::plugins::effects::{EffectCommandsExt, OneShotEffect};
use crate::plugins::hud::player_mini_info::{on_points_update, PlayerVitals};
use crate::plugins::net::entities::{NetworkEntities, RemoteEntity};
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;
use crate::util::mesh::mirrored;

/// The effect that flies and the one it ends in: of EXP, SP-EXP and berserk.
const EFFECTS: [[&str; 2]; 3] = [
    [
        "particles://battle/hwan_g.efp",
        "particles://battle/hwn_blue_indraft.efp",
    ],
    [
        "particles://battle/hwan_y.efp",
        "particles://battle/hwn_red_indraft.efp",
    ],
    [
        "particles://battle/hwan_v.efp",
        "particles://battle/hwn_violet_indraft.efp",
    ],
];

/// What an orb sounds like when it arrives: `UI / SND_HYAN` -> `ui\HyanGet.wav`
/// (80), described as the sound of gaining hwan (`…/textdata/effectsound.txt:61`;
/// `resinfo/effectsound.txt:56` agrees). The original plays that row for each
/// of the three kinds [F Silkroad-Reimagined, 0caa0d1ab].
const ARRIVAL_SOUND: (&str, &str) = ("UI", "SND_HYAN");

/// How long the wrapper of an arrival lives, which ends well within.
const ARRIVAL_SECS: f32 = 2.0;

/// SP-EXP that gives as many orbs as the EXP of a usual monster.
const USUAL_SP_EXP: f32 = 100.0;

/// How long an orb rests at most before it sets out.
const LONGEST_REST: f32 = 0.8;

/// How fast an orb turns to the character, and how fast it is drawn in once it
/// does.
const TURN: f32 = 78.4;
const DRAW: f32 = 392.0;

/// An orb on its way for so long flies straight, and is there after so long.
const STRAIGHT_AFTER: f32 = 2.2;
const LATEST: f32 = 3.5;

/// The orbs a dead monster still owes, in the order of [`EFFECTS`].
#[derive(Component, Default)]
struct Owed([u8; 3]);

impl Owed {
    fn add(&mut self, orbs: [u8; 3]) {
        for (all, more) in self.0.iter_mut().zip(orbs) {
            *all = all.saturating_add(more);
        }
    }
}

/// An orb on its way to the character.
#[derive(Component, Debug)]
struct Orb {
    /// Its place in [`EFFECTS`].
    kind: usize,
    velocity: Vec3,
    rest: f32,
    age: f32,
    /// What [`TURN`] and [`DRAW`] are taken times.
    eager: f32,
    drawn: bool,
}

impl Orb {
    /// It sets out away from `target` and a little up.
    fn new(kind: usize, from: Vec3, target: Vec3, chance: &mut impl Rng) -> Self {
        let away = (from - target).with_y(0.0).normalize_or(Vec3::X);
        let away = Quat::from_rotation_y(chance.random_range(-FRAC_PI_3..FRAC_PI_3)) * away;
        let up = away.with_y(chance.random_range(0.1..0.5));
        Self {
            kind,
            velocity: up.normalize() * chance.random_range(50.0..75.0),
            rest: chance.random_range(0.0..LONGEST_REST),
            age: 0.0,
            eager: chance.random_range(0.9..1.3),
            drawn: false,
        }
    }

    /// Where it is `dt` seconds after `at`; `None` once it is at `target`.
    fn fly(&mut self, at: Vec3, target: Vec3, dt: f32) -> Option<Vec3> {
        self.age += dt;
        let on_its_way = self.age - self.rest;
        if on_its_way < 0.0 {
            return Some(at);
        }
        let left = at.distance(target);
        if left == 0.0 || on_its_way > LATEST {
            return None;
        }
        let toward = (target - at) / left;
        let straight = on_its_way > STRAIGHT_AFTER;
        if straight {
            self.drawn = true;
            self.velocity = toward * self.velocity.length();
        }
        if !self.drawn {
            let heading = self.velocity.normalize_or_zero();
            self.drawn = heading.dot(toward) > 0.5 * self.eager;
            self.velocity += toward * TURN * self.eager * dt;
        } else {
            self.velocity += toward * DRAW * self.eager * dt;
            let speed = self.velocity.length();
            let mut heading = (self.velocity.normalize_or_zero() + toward).normalize_or(toward);
            if straight || heading.dot(toward) > 0.93 {
                if speed * dt >= left {
                    return None;
                }
                heading = toward;
            }
            self.velocity = heading * speed;
        }
        Some(at + self.velocity * dt)
    }
}

/// How many orbs a gain of `times` the usual one gives: four, and one more each
/// time it doubles.
fn orbs(times: f32) -> u8 {
    let count = if times >= 1.0 {
        4.0 + times.log2().floor()
    } else {
        3.0 - ((1.0 - times) * 5.0).floor()
    };
    count.clamp(1.0, 10.0) as u8
}

/// A monster that gave something owes the orbs of it.
#[allow(clippy::too_many_arguments)]
fn owe(
    mut gains: MessageReader<ReceiveExperience>,
    mut points: MessageReader<CharacterPointsUpdate>,
    vitals: Res<PlayerVitals>,
    tables: Res<Tables>,
    net: Res<NetworkEntities>,
    kinds: Query<&RemoteEntity>,
    mut owed: Query<&mut Owed>,
    mut commands: Commands,
) {
    let usual = tables.level_data.mob_exp(vitals.level).unwrap_or(1).max(1) as f32;
    // By monster: the EXP and a berserk point come in the same frame.
    let mut given = EntityHashMap::<Owed>::default();
    let mut give = |source: u32, orbs: [u8; 3]| {
        let source = net.get(source);
        let monster = source.filter(|it| matches!(kinds.get(*it), Ok(RemoteEntity::Monster)));
        if let Some(monster) = monster {
            given.entry(monster).or_default().add(orbs);
        }
    };
    for gain in gains.read() {
        let exp = (gain.experience > 0).then(|| orbs(gain.experience as f32 / usual));
        let sp_exp = (gain.sp_exp > 0).then(|| orbs(gain.sp_exp as f32 / USUAL_SP_EXP));
        give(gain.exp_origin, [exp.unwrap_or(0), sp_exp.unwrap_or(0), 0]);
    }
    for update in points.read() {
        if let CharacterPointsUpdate::Berserk { amount, source } = update {
            let more = (*amount).min(5).saturating_sub(vitals.berserk_pips);
            give(*source, [0, 0, more]);
        }
    }
    for (monster, more) in given {
        if let Ok(mut owed) = owed.get_mut(monster) {
            owed.add(more.0);
        } else {
            commands.entity(monster).try_insert(more);
        }
    }
}

/// Where a character is, down to its bones.
#[derive(SystemParam)]
struct Places<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    bodies: Query<'w, 's, (&'static SkeletonBinding, &'static AnimationPlayer)>,
    places: Query<'w, 's, &'static GlobalTransform>,
}

impl Places<'_, '_> {
    fn body(&self, root: Entity) -> Option<(&SkeletonBinding, &AnimationPlayer)> {
        let mut parts = self.children.get(root).ok()?.iter();
        parts.find_map(|part| self.bodies.get(part).ok())
    }

    fn of(&self, entity: Entity) -> Option<Vec3> {
        let place = self.places.get(entity).ok();
        place.map(GlobalTransform::translation)
    }

    /// The bone `name` of the character `root`.
    fn bone(&self, root: Entity, name: &str) -> Option<Vec3> {
        let (skeleton, _) = self.body(root)?;
        self.of(*skeleton.bones.get(name)?)
    }

    /// Where the orbs go in the character `root`.
    fn chest(&self, root: Entity) -> Option<Vec3> {
        let chest = self.bone(root, "Bip01 Spine1");
        chest.or_else(|| Some(self.of(root)? + Vec3::Y * 10.0))
    }
}

/// A monster that has fallen lets go of what it owes.
fn let_go(
    owing: Query<(Entity, &Owed, &Dying)>,
    players: Query<Entity, With<Player>>,
    places: Places,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let Some(chest) = players.single().ok().and_then(|it| places.chest(it)) else {
        return;
    };
    for (monster, owed, dying) in &owing {
        // One without a death clip keeps standing until its corpse goes.
        let body = places.body(monster);
        let falls = body.is_some_and(|(_, it)| !it.all_finished());
        if falls && dying.timer.remaining_secs() > 0.5 {
            continue;
        }
        commands.entity(monster).try_remove::<Owed>();
        let from = places.bone(monster, "Bip01");
        let Some(from) = from.or_else(|| places.of(monster)) else {
            continue;
        };
        for (kind, count) in owed.0.into_iter().enumerate() {
            for _ in 0..count {
                let orb = Orb::new(kind, from, chest, &mut rand::rng());
                let effect = asset_server.load(EFFECTS[kind][0]);
                let place = mirrored(Transform::from_translation(from));
                let effect = commands.spawn_effect(effect, place, None);
                commands.entity(effect).insert(orb);
            }
        }
    }
}

/// The orbs fly, and those that arrive are drawn in.
#[allow(clippy::too_many_arguments)]
fn fly(
    time: Res<Time>,
    options: Res<GameOptions>,
    players: Query<Entity, With<Player>>,
    places: Places,
    mut orbs: Query<(Entity, &mut Orb, &mut Transform)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let Some(chest) = players.single().ok().and_then(|it| places.chest(it)) else {
        return;
    };
    for (entity, mut orb, mut place) in &mut orbs {
        if let Some(next) = orb.fly(place.translation, chest, time.delta_secs()) {
            place.translation = next;
            continue;
        }
        commands.entity(entity).try_despawn();
        let effect = asset_server.load(EFFECTS[orb.kind][1]);
        let place = mirrored(Transform::from_translation(chest));
        let arrival = commands.spawn_effect(effect, place, None);
        let once = (TimedEffect::new(ARRIVAL_SECS), OneShotEffect);
        commands.entity(arrival).insert(once);
        audio_events::play(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &SoundAddress::new(ARRIVAL_SOUND.0, ARRIVAL_SOUND.1),
        );
    }
}

/// None is left when the character leaves the world.
fn clear(orbs: Query<Entity, With<Orb>>, mut commands: Commands) {
    for orb in &orbs {
        commands.entity(orb).despawn();
    }
}

pub(super) struct OrbsPlugin;

impl Plugin for OrbsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (owe.before(on_points_update), let_go, fly)
                .chain()
                .run_if(in_state(SceneState::GameWorld)),
        )
        .add_systems(OnExit(SceneState::GameWorld), clear);
    }
}

#[cfg(test)]
mod tests {
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    use super::*;

    #[test]
    fn a_gain_gives_one_orb_more_each_time_it_doubles() {
        let gains = [
            (0.1, 1),
            (0.5, 1),
            (0.7, 2),
            (0.9, 3),
            (1.0, 4),
            (1.9, 4),
            (2.0, 5),
            (63.0, 9),
            (64.0, 10),
            (5_000.0, 10),
        ];
        for (times, count) in gains {
            assert_eq!(orbs(times), count, "{times}");
        }
    }

    /// Each rests, sets out away from the character, and is there in time, also
    /// if the character walks on.
    #[test]
    fn an_orb_swings_around_and_arrives() {
        let mut chance = StdRng::seed_from_u64(7);
        let from = Vec3::new(120.0, 5.0, 0.0);
        for _ in 0..200 {
            let mut chest = Vec3::new(0.0, 12.0, 0.0);
            let mut orb = Orb::new(0, from, chest, &mut chance);
            assert!(orb.velocity.x > 0.0, "{orb:?}");
            let (mut at, mut farthest, mut secs) = (from, 0.0_f32, 0.0);
            while let Some(next) = orb.fly(at, chest, 0.016) {
                chest.z += 50.0 * 0.016;
                at = next;
                farthest = farthest.max(at.x);
                secs += 0.016;
                assert!(secs < LONGEST_REST + LATEST + 0.1, "{orb:?}");
            }
            assert!(farthest > from.x, "{orb:?}");
            assert!(at.distance(chest) < 40.0, "{orb:?} at {at}");
        }
    }
}
