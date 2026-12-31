//! What a skill lets go of: it stands where it was put, or it flies [F OpenVSRO, e404152d5].

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI};
use std::iter;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::cast::{spawn_impact_effect, AimedBoneEffect, OneShotCastEffect, SRO_MIRROR};
use super::hold::{HeldFor, HeldFrom, OverHead};
use super::size::Sizes;
use super::sounds::sound_in;
use crate::assets::efp::JMXVEFF;
use crate::assets::textdata::skilleffect::{Away, Cut, SkillEmission};
use crate::commands::{SkeletonBinding, SpawnedFromResource};
use crate::plugins::camera::shake::shake_in;
use crate::plugins::combat::{Blow, TimedEffect};
use crate::plugins::effects::components::{EffectFade, EffectInstance, EndingEffect};
use crate::plugins::effects::spawn::{effect_oneshot_secs, DelayedEffect};

/// A place on a character or beside it.
#[derive(Clone, Copy)]
pub struct Place {
    /// Its model, or a bone of it.
    pub on: Entity,
    /// So far off that, in the directions of the original.
    pub offset: Vec3,
    /// The model whose directions and size the offset has, if not those of the world.
    pub of: Option<Entity>,
    /// And so far up.
    pub lifted: f32,
}

impl Place {
    pub(super) fn now(&self, places: &Query<&GlobalTransform>) -> Option<Vec3> {
        let mut offset = self.offset * SRO_MIRROR + Vec3::Y * self.lifted;
        if let Some(body) = self.of {
            let (size, rotation, _) = places.get(body).ok()?.to_scale_rotation_translation();
            offset = rotation * (offset * size.abs());
        }
        Some(places.get(self.on).ok()?.translation() + offset)
    }
}

/// Where an object goes when it leaves its caster.
#[derive(Clone, Copy)]
pub enum Goal {
    /// It stands where it begins.
    Stays,
    To(Place),
    /// It falls there, with its nose down.
    Down(Place),
    Away(Away),
}

/// An object of a skill that is to leave its caster. Until then it is with him, and in sight
/// only if he held it before.
#[derive(Component)]
pub struct Shot {
    pub wait: Timer,
    /// The model of who sends it.
    pub caster: Entity,
    pub from: Place,
    pub goal: Goal,
    /// Where it flies on to from there, one after the other.
    pub then: VecDeque<Place>,
    /// Set if it is one of many or for many: it goes at those whom this strikes.
    pub among: Option<Blow>,
    /// Which it is of those that leave together.
    pub nth: usize,
    pub row: SkillEmission,
    /// What the row puts on it as it leaves.
    pub arrow: Option<Arrow>,
    pub shakes_view: bool,
}

/// An object of a skill on its way.
#[derive(Component)]
pub struct Flight {
    row: SkillEmission,
    caster: Entity,
    shakes_view: bool,
    from: Vec3,
    to: Vec3,
    then: VecDeque<Place>,
    speed: f32,
    flown: f32,
    /// How far it is off the straight line in the middle of its way.
    bow: Vec3,
    /// Its nose follows its way, which only an object that leans to one side does.
    turns: bool,
    swing: Option<Swing>,
    /// The ones of it that stand on its way.
    left: Vec<Entity>,
}

/// The way of what a skill draws out of its victim: first away from the caster, then round to
/// him.
struct Swing {
    at: Vec3,
    velocity: Vec3,
    /// How strongly it is drawn, 1 on the average.
    drawn: f32,
    /// In seconds, below 0 while it has not left.
    age: f32,
    /// It heads for him.
    homing: bool,
}

impl Swing {
    fn new(from: Vec3, to: Vec3) -> Self {
        let aside = Quat::from_rotation_y(between([-60.0, 60.0]).to_radians());
        let away = aside * (from - to).with_y(0.0).normalize_or_zero();
        let away = (away + Vec3::Y * between([0.1, 0.5])).normalize();
        Self {
            at: from,
            velocity: away * between([50.0, 74.0]),
            drawn: between([0.9, 1.3]),
            age: between([-0.8, 0.0]),
            homing: false,
        }
    }

    /// Where it is so many seconds later, `None` once it is at `to`.
    fn goes(&mut self, to: Vec3, seconds: f32) -> Option<Vec3> {
        self.age += seconds;
        if self.age < 0.0 {
            return Some(self.at);
        }
        let way = to - self.at;
        let home = way.try_normalize().filter(|_| self.age < 3.5)?;
        if self.age > 2.2 {
            self.velocity = home * self.velocity.length();
            self.homing = true;
        }
        let ahead = self.velocity.normalize_or_zero().dot(home);
        let pull = if self.homing { 392.0 } else { 78.4 };
        self.velocity += home * self.drawn * pull * seconds;
        if self.homing {
            let speed = self.velocity.length();
            let round = (self.velocity / speed + home).normalize_or(home);
            let straight = round.dot(home) > 0.93;
            if straight && speed * seconds >= way.length() {
                return None;
            }
            let heading = if straight { home } else { round };
            self.velocity = heading * speed;
        }
        self.homing |= ahead > self.drawn / 2.0;
        self.at += self.velocity * seconds;
        Some(self.at)
    }
}

/// Turned so that -Z, the front of all that the original draws, points along `way`.
pub(super) fn facing(way: Vec3) -> Quat {
    let way = way.normalize_or(Vec3::X);
    let upright = way.y.abs() > 0.999_999;
    let way = if upright { Vec3::X } else { way };
    Transform::default().looking_to(way, Vec3::Y).rotation
}

fn between([from, to]: [f32; 2]) -> f32 {
    from + (to - from) * rand::random::<f32>()
}

impl Shot {
    /// Where it begins, how it is turned there, and its way if it has one. `None` if who it
    /// begins at or goes to has gone.
    fn leaves(
        &self,
        places: &Query<&GlobalTransform>,
        sizes: &Sizes,
    ) -> Option<(Transform, Option<Flight>)> {
        let caster = places.get(self.caster).ok()?;
        let from = self.from.now(places)?;
        let mut looks = caster.rotation();
        let to = match self.goal {
            Goal::Stays => None,
            Goal::To(place) | Goal::Down(place) => Some(place.now(places)?),
            Goal::Away(Away {
                turned, distance, ..
            }) => {
                looks *= Quat::from_rotation_y(turned);
                Some(caster.translation() + looks * Vec3::NEG_Z * distance)
            }
        };
        let way = to.map_or(Vec3::ZERO, |to| to - from);
        let rotation = match (self.goal, self.row.cut) {
            _ if self.row.is_model() => facing(way),
            (Goal::Down(_), _) => Quat::from_rotation_x(-FRAC_PI_2),
            (_, Some(Cut::Rolled(cut))) => looks * Quat::from_xyzw(cut.x, -cut.y, -cut.z, cut.w),
            _ => looks,
        };
        let flight = to.map(|to| {
            let mut lean = 0.0;
            let bow = self.row.arc.map_or(Vec3::ZERO, |arc| {
                lean = between(arc.lean);
                let height = way.xz().length() * arc.height;
                looks * (Vec3::new(-lean.sin(), lean.cos(), 0.0) * SRO_MIRROR) * height
            });
            Flight {
                row: self.row.clone(),
                caster: self.caster,
                shakes_view: self.shakes_view,
                from,
                to,
                then: self.then.clone(),
                speed: between(self.row.speed),
                flown: 0.0,
                bow,
                turns: self.row.is_model() && lean != 0.0,
                swing: self.row.swings.then(|| Swing::new(from, to)),
                left: Vec::new(),
            }
        });
        // A cut goes by who has it, all else by who cast it.
        let body = match self.row.act_type.as_str() {
            "AT_DMG_POS" => self.from.on,
            _ => self.caster,
        };
        let (size, _) = sizes.on(body, self.row.size);
        let place = Transform::from_translation(from).with_rotation(rotation);
        Some((place.with_scale(SRO_MIRROR * size), flight))
    }
}

impl Flight {
    /// Where it is so many seconds later, `None` once it is there.
    fn goes(&mut self, seconds: f32) -> Option<Vec3> {
        if let Some(swing) = &mut self.swing {
            return swing.goes(self.to, seconds);
        }
        self.flown += self.speed * seconds;
        let way = self.to - self.from;
        let part = self.flown / way.length();
        let up = (PI * (self.flown / way.xz().length()).min(1.0)).sin();
        (part < 1.0).then(|| self.from + way * part + self.bow * up)
    }

    /// Where the next one of it is to stand, if it has passed that place.
    fn leaves_one(&self) -> Option<Vec3> {
        let next = self.row.away?.apart * (self.left.len() + 1) as f32;
        let way = (self.to - self.from).normalize_or_zero();
        (next < self.flown).then(|| self.from + way * next)
    }
}

/// Lets go of what is due, from where it is then to where its target is then.
pub(super) fn launch(
    time: Res<Time>,
    places: Query<&GlobalTransform>,
    sizes: Sizes,
    mut shots: Query<(Entity, &mut Shot)>,
    mut commands: Commands,
) {
    for (object, mut shot) in &mut shots {
        if !shot.wait.tick(time.delta()).is_finished() {
            continue;
        }
        let mut object = commands.entity(object);
        let Some((place, flight)) = shot.leaves(&places, &sizes) else {
            object.despawn();
            continue;
        };
        object.remove::<(ChildOf, Shot)>();
        object.insert((place, Visibility::Visible));
        if let Some(arrow) = shot.arrow.take() {
            object.insert(arrow);
        }
        if shot.row.fade_secs() > 0.0 {
            object.insert(EffectFade::into_sight(shot.row.fade_secs()));
        }
        if let Some(flight) = flight {
            object.remove::<(HeldFrom, HeldFor, OverHead, AimedBoneEffect)>();
            object.remove::<(TimedEffect, OneShotCastEffect)>();
            object.insert(flight);
        }
    }
}

/// Moves what flies. Where it lands it bursts, sounds and shakes the view.
pub(super) fn fly(
    time: Res<Time>,
    mut flights: Query<(Entity, &mut Flight, &mut Transform)>,
    places: Query<&GlobalTransform>,
    ends: Ends,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (object, mut flight, mut place) in &mut flights {
        let flight = &mut *flight;
        if let Some(at) = flight.goes(time.delta_secs()) {
            if flight.turns {
                place.rotation = facing(at - place.translation);
            }
            place.translation = at;
            while let Some(at) = flight.leaves_one() {
                let path = &flight.row.efp_path;
                let one = commands.spawn((
                    Name::new(format!("skill effect: {path}")),
                    DelayedEffect {
                        handle: asset_server.load(format!("particles://{path}")),
                        timer: Timer::default(),
                    },
                    place.with_translation(at),
                    Visibility::default(),
                ));
                flight.left.push(one.id());
            }
            continue;
        }
        place.translation = flight.to;
        let row = &flight.row;
        // Heard at who sent it.
        if places.contains(flight.caster) {
            if let Some(sound) = &row.arrival_sound {
                sound_in(0.0, flight.caster, sound, &mut commands);
            }
            if let Some(shake) = row.arrival_shake.filter(|_| flight.shakes_view) {
                shake_in(0.0, flight.caster, shake, &mut commands);
            }
        }
        if let Some(burst) = &row.impact_efp {
            let looks = places.get(flight.caster).map(GlobalTransform::rotation);
            let looks = looks.unwrap_or(place.rotation);
            spawn_impact_effect(&mut commands, &asset_server, burst, looks, flight.to, 0.0);
        }
        // Who has gone is left out.
        let mut then = iter::from_fn(|| flight.then.pop_front());
        if let Some(next) = then.find_map(|next| next.now(&places)) {
            (flight.from, flight.to) = (flight.to, next);
            flight.flown = 0.0;
            continue;
        }
        let row = &flight.row;
        for object in flight.left.iter().copied().chain([object]) {
            let mut arrived = commands.entity(object);
            arrived.remove::<Flight>();
            match row.fade[1] {
                ..0 => arrived.despawn(),
                0 => ends.play_out(object, &mut commands),
                _ => ends.fade(object, row.fade_secs(), &mut commands),
            }
        }
    }
}

/// How an object of a skill ends.
#[derive(SystemParam)]
pub(super) struct Ends<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    glowing: Query<'w, 's, &'static EffectInstance>,
    effects: Res<'w, Assets<JMXVEFF>>,
}

impl Ends<'_, '_> {
    /// What glows on `object`, with the seconds that it takes to play out.
    fn glows(&self, object: Entity) -> Vec<(Entity, f32)> {
        let on_it = self.children.iter_descendants(object);
        let glows = iter::once(object).chain(on_it).filter_map(|glow| {
            let effect = self.effects.get(&self.glowing.get(glow).ok()?.handle);
            Some((glow, effect.map_or(0.0, effect_oneshot_secs)))
        });
        glows.collect()
    }

    /// `object` goes once everything that glows on it has played out.
    pub(super) fn play_out(&self, object: Entity, commands: &mut Commands) {
        let mut rest = 0.0_f32;
        for (glow, seconds) in self.glows(object) {
            rest = rest.max(seconds);
            commands.entity(glow).insert(EndingEffect);
        }
        commands.entity(object).insert(TimedEffect::new(rest));
    }

    /// `object` goes out of sight in so many seconds, or before that if it has played out.
    pub(super) fn fade(&self, object: Entity, seconds: f32, commands: &mut Commands) {
        for (glow, _) in self.glows(object) {
            let fade = EffectFade::out_of_sight(seconds);
            commands.entity(glow).insert(fade);
        }
        let mut object = commands.entity(object);
        let mut rest = object.entry::<TimedEffect>();
        rest.and_modify(move |mut rest| rest.go_within(seconds))
            .or_insert(TimedEffect::new(seconds));
    }
}

/// The trail and the power of its skill, which an arrow gets once its model is there.
#[derive(Component, Clone)]
pub struct Arrow {
    pub tail: Option<String>,
    pub force: Option<String>,
    /// The seconds that the trail takes to show.
    pub fades_in: f32,
}

pub(super) fn dress_arrows(
    arrows: Query<(Entity, &Arrow, Option<&SkeletonBinding>), With<SpawnedFromResource>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (model, arrow, skeleton) in &arrows {
        let tip = skeleton.and_then(|skeleton| skeleton.bones.get("Bone01"));
        for (efp, fades_in) in [(&arrow.tail, arrow.fades_in), (&arrow.force, 0.0)] {
            let Some(efp) = efp else { continue };
            let mut glow = commands.spawn((
                Name::new(format!("arrow effect: {efp}")),
                DelayedEffect {
                    handle: asset_server.load(format!("particles://{efp}")),
                    timer: Timer::default(),
                },
                Transform::default(),
                Visibility::Inherited,
                ChildOf(tip.copied().unwrap_or(model)),
            ));
            if fades_in > 0.0 {
                glow.insert(EffectFade::into_sight(fades_in));
            }
        }
        commands.entity(model).remove::<Arrow>();
    }
}

#[cfg(test)]
mod tests;
