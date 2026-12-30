//! What a skill shows and sounds like from its cast on: what the caster holds, what stands
//! somewhere, and what flies [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::cast::{
    wind_up, OneShotCastEffect, SkillSwingStarted, EMISSION_LINGER_SECS, SRO_MIRROR,
};
use super::flight::{Arrow, Goal, Place, Shot};
use super::hold::{hold, HeldFor, HeldFrom};
use super::sounds::sound_in;
use crate::assets::textdata::skilleffect::{Cut, EffectPhase, SkillEmission, SkillEntry};
use crate::commands::SkeletonBinding;
use crate::plugins::camera::shake::shake_in;
use crate::plugins::combat::hit_sounds::Fighter;
use crate::plugins::combat::TimedEffect;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::effects::components::{EffectFade, OneShotEffect};
use crate::plugins::effects::spawn::DelayedEffect;
use crate::plugins::hud::head::Head;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::textdata::Tables;

/// The seconds in which the trail of an arrow shows while its bow is drawn.
const TRAIL_SHOWS_SECS: f32 = 3.0;

/// The characters, down to their bones.
#[derive(SystemParam)]
pub struct Bodies<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    skeletons: Query<'w, 's, &'static SkeletonBinding>,
    heads: Query<'w, 's, Head>,
    fighters: Query<'w, 's, Fighter>,
}

impl Bodies<'_, '_> {
    /// The model of a character, or the character itself while it has none.
    fn model(&self, character: Entity) -> Entity {
        let parts = self.children.get(character).into_iter().flatten();
        let mut parts = parts.copied();
        let model = parts.find(|&part| self.skeletons.contains(part));
        model.unwrap_or(character)
    }

    /// The bone `name` of a model, or the model itself.
    fn part(&self, model: Entity, name: &Option<String>) -> Entity {
        let skeleton = self.skeletons.get(model).ok();
        let bone = skeleton.zip(name.as_ref());
        let bone = bone.and_then(|(skeleton, name)| skeleton.bones.get(name));
        bone.copied().unwrap_or(model)
    }
}

/// A skill in the making.
struct Cast<'a> {
    swing: &'a SkillSwingStarted,
    entry: &'a SkillEntry,
    tables: &'a Tables,
    bodies: &'a Bodies<'a, 'a>,
    /// Who it goes at, the caster himself if it goes at nobody.
    target: Entity,
}

impl Cast<'_> {
    /// When what a row of `phase` shows or sounds like begins, in seconds after the cast.
    /// `None` for the phases of a buff, which `spawn_buff_auras` shows.
    fn begins_at(&self, phase: EffectPhase, start_event: u32) -> Option<f32> {
        let swing = self.swing;
        match phase {
            EffectPhase::Ready => Some(0.0),
            EffectPhase::Wait => {
                let row = self.tables.skills.get(&(swing.skill_id as i32))?;
                let (whole, ready) = wind_up(row, Some(&self.entry.aniset));
                Some(swing.charge_secs * ready / whole.max(f32::EPSILON))
            }
            EffectPhase::Shot => {
                let hit = |event: u32| swing.hit_times.get(event as usize - 1);
                let event = match start_event {
                    0 => None,
                    event => hit(event).or(swing.hit_times.last()),
                };
                Some(swing.charge_secs + event.copied().unwrap_or(0.0))
            }
            _ => None,
        }
    }

    /// When the caster lets go of what `row` gave him at `begin`: as a later row says so, or
    /// with the end of the skill.
    fn ends_at(&self, row: &SkillEmission, begin: f32) -> f32 {
        let ends = self.entry.ends.iter().filter(|end| {
            let later = (end.phase, end.start_event) != (row.phase, row.start_event);
            later && row.id != 0 && end.id == row.id
        });
        let ends = ends.filter_map(|end| self.begins_at(end.phase, end.start_event));
        let over = self.swing.charge_secs + self.swing.duration_secs;
        ends.filter(|&end| end >= begin).fold(over, f32::min)
    }

    fn at_caster(&self, bone: &Option<String>, offset: Vec3) -> Place {
        let model = self.swing.wrapper;
        Place {
            on: self.bodies.part(model, bone),
            offset,
            of: Some(model),
            lifted: 0.0,
        }
    }

    fn at_target(&self, bone: &Option<String>, offset: Vec3) -> Place {
        let model = self.bodies.model(self.target);
        Place {
            on: self.bodies.part(model, bone),
            offset,
            of: Some(model),
            lifted: 0.0,
        }
    }

    /// Off the feet of the target in the directions of the world, whichever way it looks.
    fn beside_target(&self, offset: Vec3) -> Place {
        Place {
            on: self.target,
            offset,
            of: None,
            lifted: 0.0,
        }
    }

    /// Where a blow meets its target, on the side of the caster.
    fn where_hit(&self) -> Place {
        let bodies = self.bodies;
        let feet = |who| bodies.heads.get(who).map(|who| who.feet.translation());
        let way = feet(self.swing.owner).and_then(|caster| Ok(caster - feet(self.target)?));
        let way = way.unwrap_or_default().with_y(0.0).normalize_or_zero();
        let target = bodies.fighters.get(self.target).ok();
        let body = target.and_then(|target| target.effects(self.tables));
        let off = body.map_or(Vec3::ZERO, |body| {
            way * body.hit_reach + Vec3::Y * body.hit_height
        });
        self.beside_target(off * SRO_MIRROR)
    }

    /// Where the object of `row` begins and goes once it leaves the caster. `None` if he
    /// holds it.
    fn way(&self, row: &SkillEmission) -> Option<(Place, Goal)> {
        let own = self.at_caster(&row.start_bone, row.start_offset);
        let mut aim = self.at_target(&row.target_bone, row.target_offset);
        if let (true, Ok(target)) = (row.over_target, self.bodies.heads.get(self.target)) {
            aim.lifted = target.top();
        }
        Some(match row.act_type.as_str() {
            "AT_MOV_OPTION" => (own, row.away.map_or(Goal::To(aim), Goal::Away)),
            way if way.starts_with("AT_MOV") => (own, Goal::To(aim)),
            "AT_SOURCE" => {
                let from = self.at_target(&row.start_bone, row.start_offset);
                let to = self.at_caster(&row.target_bone, row.target_offset);
                (from, Goal::To(to))
            }
            "AT_TARGET" if row.speed[1] > 0.0 => {
                let [from, to] =
                    [row.start_offset, row.target_offset].map(|off| self.beside_target(off));
                (from, Goal::Down(to))
            }
            "AT_TARGET" => (aim, Goal::Stays),
            "AT_DMG_POS" => (self.where_hit(), Goal::Stays),
            "AT_STOP" => (own, Goal::Stays),
            _ => return None,
        })
    }
}

/// Starts all that a skill shows and sounds like, each row of it at its time.
pub fn spawn_cast_effects(
    mut started: MessageReader<SkillSwingStarted>,
    tables: Res<Tables>,
    bodies: Bodies,
    others: Query<&RemoteEntity>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for swing in started.read() {
        let Some(entry) = tables.skill_effects.get(&swing.codename) else {
            warn_once!(
                "skills: no skilleffect row for codename {} — this cast plays no effects",
                swing.codename
            );
            continue;
        };
        let target = swing.target.filter(|&target| bodies.heads.contains(target));
        let cast = Cast {
            swing,
            entry,
            tables: &tables,
            bodies: &bodies,
            target: target.unwrap_or(swing.owner),
        };

        for sound in &entry.sounds {
            if let Some(begin) = cast.begins_at(sound.phase, sound.start_event) {
                let delay = begin + sound.delay_ms as f32 / 1000.0;
                sound_in(delay, swing.wrapper, &sound.path, &mut commands);
            }
        }
        // The skills of other players do not shake the view.
        let shakes_view = others.get(swing.owner) != Ok(&RemoteEntity::Player);
        for shake in entry.shakes.iter().filter(|_| shakes_view) {
            if let Some(delay) = cast.begins_at(shake.phase, shake.start_event) {
                shake_in(delay, swing.wrapper, shake.shake, &mut commands);
            }
        }

        // What the caster holds that a later row can send off.
        let mut held: Vec<(u8, Entity)> = Vec::new();
        for row in &entry.emissions {
            let Some(begin) = cast.begins_at(row.phase, row.start_event) else {
                continue;
            };
            let begin = begin + row.mov_delay_ms as f32 / 1000.0;
            // The cut of a blow that names no angle does not show.
            if row.act_type == "AT_DMG_POS" && !matches!(row.cut, Some(Cut::Rolled(_))) {
                continue;
            }
            let wait = Timer::from_seconds(begin, TimerMode::Once);
            let arrow = |fades_in| Arrow {
                tail: entry.aniset.arrow_tail.clone(),
                force: entry.aniset.arrow_force.clone(),
                fades_in,
            };
            let way = cast.way(row);
            let shot = way.map(|(from, goal)| Shot {
                wait: wait.clone(),
                caster: swing.wrapper,
                from,
                goal,
                row: row.clone(),
                arrow: row.arrow.then(|| arrow(0.0)),
                shakes_view,
            });

            let sent = held.iter().position(|&(id, _)| row.sends != 0 && id == row.sends);
            if let (Some(sent), Some(shot)) = (sent, shot.as_ref()) {
                let mut sent = commands.entity(held.remove(sent).1);
                sent.remove::<(HeldFor, TimedEffect)>();
                sent.insert(shot_again(shot));
                continue;
            }

            let is_model = row.efp_path.ends_with(".bsr");
            let mut object = commands.spawn(Name::new(format!("skill effect: {}", row.efp_path)));
            let effect = asset_server.load(format!("particles://{}", row.efp_path));
            if is_model {
                let model = asset_server.load(format!("data://{}", row.efp_path));
                object.insert((UnloadedResource(model), MirroredResource, Visibility::Hidden));
            } else {
                object.insert(DelayedEffect {
                    handle: effect.clone(),
                    timer: wait.clone(),
                });
            }
        }
    }
}
