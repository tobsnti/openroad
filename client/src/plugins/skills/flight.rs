//! What a skill sends from one character to another [F OpenVSRO, e404152d5].

use std::f32::consts::PI;

use bevy::prelude::*;

use super::cast::{spawn_impact_effect, SRO_MIRROR};
use super::sounds::sound_in;
use crate::assets::efp::JMXVEFF;
use crate::assets::textdata::skilleffect::SkillEmission;
use crate::plugins::camera::shake::shake_in;
use crate::plugins::combat::TimedEffect;
use crate::plugins::effects::components::{EffectInstance, EndingEffect};
use crate::plugins::effects::spawn::{effect_oneshot_secs, DelayedEffect};

/// A place on a character: its bone, else its feet, and so far off that in the directions of
/// its body.
#[derive(Clone, Copy)]
pub struct Place {
    pub body: Entity,
    pub bone: Option<Entity>,
    pub offset: Vec3,
}

impl Place {
    fn now(&self, places: &Query<&GlobalTransform>) -> Option<Vec3> {
        let body = places.get(self.body).ok()?;
        let on = places.get(self.bone.unwrap_or(self.body)).ok()?;
        Some(on.translation() + body.affine().transform_vector3(self.offset))
    }
}

/// Where a flying object goes.
#[derive(Clone, Copy)]
pub enum Goal {
    To(Place),
    /// So far from the feet of its caster, and so many radians off where he looks.
    Away {
        turned: f32,
        distance: f32,
    },
}

/// An object of a skill that is to fly. Until then it is with its caster, and in sight only
/// if he held it before.
#[derive(Component)]
pub struct Shot {
    pub row: SkillEmission,
    pub wait: Timer,
    pub from: Place,
    pub to: Goal,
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
    speed: f32,
    flown: f32,
    /// How far it is off the straight line in the middle of its way.
    bow: Vec3,
    /// Its nose follows its way, which only an object that leans to one side does.
    turns: bool,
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

impl Flight {
    /// And how the object is turned as it starts: a model along its way, an effect as its
    /// caster.
    fn of(shot: &Shot, places: &Query<&GlobalTransform>) -> Option<(Flight, Quat)> {
        let caster = places.get(shot.from.body).ok()?;
        let from = shot.from.now(places)?;
        let looks = caster.rotation();
        let (looks, to) = match shot.to {
            Goal::To(place) => (looks, place.now(places)?),
            Goal::Away { turned, distance } => {
                let looks = looks * Quat::from_rotation_y(turned);
                (looks, caster.translation() + looks * Vec3::NEG_Z * distance)
            }
        };
        let mut lean = 0.0;
        let bow = shot.row.arc.map_or(Vec3::ZERO, |arc| {
            lean = between(arc.lean);
            let height = (to - from).xz().length() * arc.height;
            looks * (Vec3::new(-lean.sin(), lean.cos(), 0.0) * SRO_MIRROR) * height
        });
        let is_model = shot.row.efp_path.ends_with(".bsr");
        let flight = Flight {
            row: shot.row.clone(),
            caster: shot.from.body,
            shakes_view: shot.shakes_view,
            from,
            to,
            speed: between(shot.row.speed),
            flown: 0.0,
            bow,
            turns: is_model && lean != 0.0,
        };
        Some((flight, if is_model { facing(to - from) } else { looks }))
    }

    /// Where it is, `None` once it is there.
    fn at(&self) -> Option<Vec3> {
        let way = self.to - self.from;
        let part = self.flown / way.length();
        let up = (PI * (self.flown / way.xz().length()).min(1.0)).sin();
        (part < 1.0).then(|| self.from + way * part + self.bow * up)
    }
}

/// Sends off what is due, from where it is then to where its target is then.
pub(super) fn launch(
    time: Res<Time>,
    places: Query<&GlobalTransform>,
    mut shots: Query<(Entity, &mut Shot, Has<DelayedEffect>)>,
    mut commands: Commands,
) {
    for (object, mut shot, _) in &mut shots {
        if !shot.wait.tick(time.delta()).is_finished() {
            continue;
        }
        let mut object = commands.entity(object);
        let Some((flight, rotation)) = Flight::of(&shot, &places) else {
            object.despawn();
            continue;
        };
        let place = Transform::from_translation(flight.from)
            .with_rotation(rotation)
            .with_scale(SRO_MIRROR);
        object.remove::<(ChildOf, Shot, TimedEffect)>().insert((
            place,
            flight,
            Visibility::Visible,
        ));
    }
}

/// Moves what flies. Where it lands it bursts, sounds and shakes the view, and stays until
/// what glows on it has ended.
pub(super) fn fly(
    time: Res<Time>,
    mut flights: Query<(Entity, &mut Flight, &mut Transform)>,
    children: Query<&Children>,
    glowing: Query<&EffectInstance>,
    effects: Res<Assets<JMXVEFF>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (object, mut flight, mut place) in &mut flights {
        flight.flown += flight.speed * time.delta_secs();
        if let Some(at) = flight.at() {
            if flight.turns {
                place.rotation = facing(at - place.translation);
            }
            place.translation = at;
            continue;
        }
        place.translation = flight.to;
        let row = &flight.row;
        if let Some(sound) = &row.arrival_sound {
            sound_in(0.0, flight.caster, sound, &mut commands);
        }
        if let Some(shake) = row.arrival_shake.filter(|_| flight.shakes_view) {
            shake_in(0.0, flight.caster, shake, &mut commands);
        }
        if let Some(burst) = &row.impact_efp {
            let [from, to] = [flight.from, flight.to];
            spawn_impact_effect(&mut commands, &asset_server, burst, from, to, 0.0);
        }
        let mut rest = 0.0_f32;
        let on_it = children.iter_descendants(object);
        for on_it in std::iter::once(object).chain(on_it) {
            let Ok(glow) = glowing.get(on_it) else {
                continue;
            };
            rest = rest.max(effects.get(&glow.handle).map_or(0.0, effect_oneshot_secs));
            commands.entity(on_it).insert(EndingEffect);
        }
        let mut object = commands.entity(object);
        if rest > 0.0 && row.fade[1] >= 0 {
            object.remove::<Flight>().insert(TimedEffect::new(rest));
        } else {
            object.despawn();
        }
    }
}
