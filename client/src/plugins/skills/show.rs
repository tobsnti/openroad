//! What a skill shows and sounds like from its cast on: what the caster holds, what stands
//! somewhere, and what flies [F OpenVSRO, e404152d5].

use std::collections::VecDeque;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::cast::{
    wind_up, OneShotCastEffect, SkillSwingStarted, EMISSION_LINGER_SECS, SRO_MIRROR,
};
use super::cut::swung;
use super::flight::{Arrow, Goal, Place, Shot};
use super::hold::{hold, HeldFor, HeldFrom, OffBone, OverHead};
use super::sounds::sound_in;
use crate::assets::bsr::resource::SroResource;
use crate::assets::efp::JMXVEFF;
use crate::assets::textdata::skilleffect::{EffectPhase, SkillEmission, SkillEntry};
use crate::commands::attach::WornBy;
use crate::commands::{SkeletonBinding, SpawnedFromResource};
use crate::plugins::camera::shake::shake_in;
use crate::plugins::combat::hit_sounds::Fighter;
use crate::plugins::combat::{Blow, DamagePopup, TimedEffect};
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
pub(super) struct Bodies<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    skeletons: Query<'w, 's, &'static SkeletonBinding>,
    heads: Query<'w, 's, Head>,
    fighters: Query<'w, 's, Fighter>,
    worn: Query<
        'w,
        's,
        (
            &'static WornBy,
            &'static SpawnedFromResource,
            &'static ChildOf,
        ),
    >,
    names: Query<'w, 's, &'static Name>,
}

impl Bodies<'_, '_> {
    /// The place `offset` off the bone `name` of `character`, in the directions of its model.
    pub(super) fn place(&self, character: Entity, name: &Option<String>, offset: Vec3) -> Place {
        let model = self.model(character);
        Place {
            on: self.part(model, name),
            offset,
            of: Some(model),
            lifted: 0.0,
        }
    }

    /// Where at `target` the object of `row` lands.
    pub(super) fn aim(&self, target: Entity, row: &SkillEmission) -> Place {
        let mut aim = self.place(target, &row.target_bone, row.target_offset);
        if let (true, Ok(target)) = (row.over_target, self.heads.get(target)) {
            aim.lifted = target.top();
        }
        aim
    }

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

    /// The model of the weapon in the right hand of `body`.
    fn weapon(&self, body: Entity) -> Option<Handle<SroResource>> {
        let mut worn = self.worn.iter().filter(|(by, ..)| by.0 == body);
        let weapon = worn.find(|(.., hung)| {
            let bone = self.names.get(hung.parent());
            bone.is_ok_and(|bone| bone.contains("R Hand"))
        });
        weapon.map(|(_, model, _)| model.0.clone())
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
    /// `None` for the phases of a buff, which `spawn_buff_phase` shows.
    fn begins_at(&self, phase: EffectPhase, start_event: u32) -> Option<f32> {
        let swing = self.swing;
        match phase {
            EffectPhase::Ready => Some(0.0),
            EffectPhase::Wait => {
                let row = self.tables.skill_data.get(&(swing.skill_id? as i32))?;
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

    /// Off the feet of the target in the directions of the world, whichever way it looks.
    fn beside_target(&self, offset: Vec3) -> Place {
        Place {
            on: self.target,
            offset,
            of: None,
            lifted: 0.0,
        }
    }

    /// Where a blow meets its target, on the side of the caster. In the source that is a point
    /// on the caster himself, which it seems to be by mistake.
    fn where_hit(&self) -> Place {
        let bodies = self.bodies;
        let feet = |who| bodies.heads.get(who).map(|who| who.feet.translation());
        let way = feet(self.swing.owner).and_then(|caster| Ok(caster - feet(self.target)?));
        let target = bodies.fighters.get(self.target).ok();
        let body = target.and_then(|target| target.effects(self.tables));
        let off = body.map(|body| body.hit_from(way.unwrap_or_default()));
        self.beside_target(off.unwrap_or_default() * SRO_MIRROR)
    }

    /// Where the object of `row` begins and goes once it leaves the caster. `None` if he
    /// holds it, or his target does.
    fn way(&self, row: &SkillEmission) -> Option<(Place, Goal)> {
        let Self { swing, bodies, .. } = *self;
        let own = || bodies.place(swing.owner, &row.start_bone, row.start_offset);
        let aim = || bodies.aim(self.target, row);
        Some(match row.act_type.as_str() {
            way if way.starts_with("AT_MOV") => {
                (own(), row.away.map_or_else(|| Goal::To(aim()), Goal::Away))
            }
            "AT_SOURCE" => {
                let from = bodies.place(self.target, &row.start_bone, row.start_offset);
                (from, Goal::To(bodies.aim(swing.owner, row)))
            }
            "AT_TARGET" if row.speed[1] > 0.0 => {
                let [from, to] = [row.start_offset, row.target_offset];
                (self.beside_target(from), Goal::Down(self.beside_target(to)))
            }
            "AT_TARGET" => (aim(), Goal::Stays),
            "AT_DMG_POS" => (self.where_hit(), Goal::Stays),
            "AT_STOP" => (own(), Goal::Stays),
            _ => return None,
        })
    }

    /// The object of `row`, which shows from `begin` on. It is with the caster until then.
    fn object<'a>(
        &self,
        row: &SkillEmission,
        begin: f32,
        flies: bool,
        assets: &AssetServer,
        commands: &'a mut Commands,
    ) -> EntityCommands<'a> {
        let path = &row.efp_path;
        let mut object = commands.spawn((
            Name::new(format!("skill effect: {path}")),
            Transform::default(),
            Visibility::Hidden,
            ChildOf(self.swing.wrapper),
        ));
        if row.is_model() {
            let model = if row.is_weapon() {
                self.bodies.weapon(self.swing.wrapper)
            } else {
                Some(assets.load(format!("data://{path}")))
            };
            object.insert(MirroredResource);
            if let Some(model) = model {
                object.insert(UnloadedResource(model));
            }
            if row.act_type == "AT_TARGET" && !flies {
                object.insert(TimedEffect::new(begin + EMISSION_LINGER_SECS));
            }
            return object;
        }
        let handle: Handle<JMXVEFF> = assets.load(format!("particles://{path}"));
        object.insert(DelayedEffect {
            handle: handle.clone(),
            timer: Timer::from_seconds(begin, TimerMode::Once),
        });
        if row.act_type != "AT_LOOP" && !flies {
            let once = OneShotCastEffect {
                handle,
                start_delay: begin,
            };
            object.insert((OneShotEffect, once));
            object.insert(TimedEffect::new(begin + EMISSION_LINGER_SECS));
        }
        object
    }

    /// Gives `object` to who holds it.
    fn give(&self, object: &mut EntityCommands, row: &SkillEmission, begin: f32) {
        let wait = Timer::from_seconds(begin, TimerMode::Once);
        if row.act_type == "AT_TARGET_F" {
            let model = self.bodies.model(self.target);
            object.insert((
                Transform::from_translation(row.target_offset),
                HeldFrom {
                    wait,
                    on: self.bodies.part(model, &row.target_bone),
                    size: row.size,
                },
            ));
            if row.over_target {
                object.insert(OverHead(row.target_offset.y));
            } else if row.target_bone.is_some() {
                object.insert(OffBone(row.target_offset));
            }
            return;
        }
        let on = self.bodies.part(self.swing.wrapper, &row.start_bone);
        let place = Transform::from_translation(row.start_offset).with_rotation(row.turn);
        let size = row.size;
        object.insert((place, HeldFrom { wait, on, size }));
        hold(object, row);
        if row.fade_secs() > 0.0 {
            object.insert(EffectFade::into_sight(row.fade_secs()));
        }
    }

    /// For how long the object of `row` is the caster's, `None` if it goes by itself.
    fn held_for(&self, row: &SkillEmission, begin: f32) -> Option<HeldFor> {
        let fades = (!row.is_model()).then(|| row.fade_secs());
        let is_his = match row.act_type.as_str() {
            "AT_LOOP" => true,
            "AT_ONE_FOLLOW" | "AT_STOP" | "AT_DMG_POS" => fades != Some(0.0),
            _ => false,
        };
        is_his.then(|| HeldFor::new(self.ends_at(row, begin), fades))
    }
}

pub(super) fn spawn_cast_effects(
    mut started: MessageReader<SkillSwingStarted>,
    mut effects: CastEffects,
) {
    for swing in started.read() {
        effects.start(swing);
    }
}

/// All that a skill shows and sounds like.
#[derive(SystemParam)]
pub(super) struct CastEffects<'w, 's> {
    tables: Res<'w, Tables>,
    bodies: Bodies<'w, 's>,
    others: Query<'w, 's, &'static RemoteEntity>,
    asset_server: Res<'w, AssetServer>,
    commands: Commands<'w, 's>,
}

impl CastEffects<'_, '_> {
    /// Shows that of `codename` from `owner` to `target`, though nobody casts it: `owner` goes
    /// on with what it does.
    pub(super) fn show(&mut self, codename: &str, owner: Entity, target: Entity) {
        let swing = SkillSwingStarted {
            owner,
            wrapper: self.bodies.model(owner),
            skill_id: None,
            codename: codename.to_string(),
            anim_type: None,
            charge_secs: 0.0,
            hit_times: Vec::new(),
            duration_secs: 0.0,
            waits: false,
            target: Some(target),
            flying_speed: None,
            instance: None,
            flight_secs: 0.0,
        };
        self.start(&swing);
    }

    /// Starts all of it, each row at its time.
    fn start(&mut self, swing: &SkillSwingStarted) {
        let Self {
            tables,
            bodies,
            others,
            asset_server,
            commands,
        } = self;
        let Some(entry) = tables.skill_effects.get(&swing.codename) else {
            warn_once!(
                "skills: no skilleffect row for codename {} — this cast plays no effects",
                swing.codename
            );
            return;
        };
        let target = swing.target.filter(|&target| bodies.heads.contains(target));
        let cast = Cast {
            swing,
            entry,
            tables,
            bodies,
            target: target.unwrap_or(swing.owner),
        };

        for sound in &entry.sounds {
            if let Some(begin) = cast.begins_at(sound.phase, sound.start_event) {
                let delay = begin + sound.delay_ms as f32 / 1000.0;
                sound_in(delay, swing.wrapper, &sound.path, commands);
            }
        }
        // The skills of other players do not shake the view.
        let shakes_view = others.get(swing.owner) != Ok(&RemoteEntity::Player);
        for shake in entry.shakes.iter().filter(|_| shakes_view) {
            if let Some(delay) = cast.begins_at(shake.phase, shake.start_event) {
                shake_in(delay, swing.wrapper, shake.shake, commands);
            }
        }

        let skill = swing.skill_id;
        let skill = skill.and_then(|skill| tables.skill_data.get(&(skill as i32)));
        let weapon = skill.and_then(|skill| skill.required_weapons());
        let weapon = weapon.map(|(weapon, _)| weapon);
        // What the caster holds that a later row can send off.
        let mut held: Vec<(u8, Entity)> = Vec::new();
        let rows = entry.emissions.iter();
        for row in rows.filter_map(|row| swung(row, weapon, swing.anim_type)) {
            let row = &*row;
            let Some(begin) = cast.begins_at(row.phase, row.start_event) else {
                continue;
            };
            let begin = begin + row.mov_delay_ms as f32 / 1000.0;
            let arrow = |fades_in| Arrow {
                tail: entry.aniset.arrow_tail.clone(),
                force: entry.aniset.arrow_force.clone(),
                fades_in,
            };
            let way = cast.way(row);
            let flies = way.is_some_and(|(_, goal)| !matches!(goal, Goal::Stays));
            let copies = match row.act_type.as_str() {
                "AT_TARGET" | "AT_MOV_1TAR" => row.times,
                _ => 1,
            };
            let for_many = row.goes_on || flies && copies > 1;
            let skill = swing.skill_id.filter(|_| for_many);
            let among = skill.map(|skill| Blow {
                attacker: swing.owner,
                skill,
            });
            for nth in 0..copies as usize {
                let sent = held.iter().position(|&(id, _)| id == row.sends);
                let mut object = match sent.filter(|_| way.is_some()) {
                    Some(sent) => commands.entity(held.remove(sent).1),
                    None => cast.object(row, begin, flies, asset_server, commands),
                };
                match cast.held_for(row, begin) {
                    Some(held) => object.insert(held),
                    None => object.remove::<HeldFor>(),
                };
                if let Some((from, goal)) = way {
                    object.insert(Shot {
                        wait: Timer::from_seconds(begin, TimerMode::Once),
                        caster: swing.wrapper,
                        from,
                        goal,
                        then: VecDeque::new(),
                        among,
                        nth,
                        row: row.clone(),
                        arrow: row.arrow.then(|| arrow(0.0)),
                        shakes_view,
                    });
                    continue;
                }
                cast.give(&mut object, row, begin);
                if row.arrow {
                    object.insert(arrow(TRAIL_SHOWS_SECS));
                }
                if row.id != 0 {
                    held.push((row.id, object.id()));
                }
            }
        }
    }
}

/// A skill can strike many, whom the server names after the cast has begun. Of what leaves
/// together each flies at another of them. What goes through them all begins with its target.
pub(super) fn share_out(
    mut popups: MessageReader<DamagePopup>,
    mut shots: Query<&mut Shot>,
    bodies: Bodies,
) {
    let mut struck: Vec<(Blow, Entity)> = Vec::new();
    for popup in popups.read() {
        let hit = popup.blow.map(|blow| (blow, popup.anchor));
        struck.extend(hit.filter(|hit| !struck.contains(hit)));
    }
    for mut shot in &mut shots {
        let Goal::To(first) = shot.goal else {
            continue;
        };
        let all = struck.iter().filter(|(blow, _)| Some(*blow) == shot.among);
        let all = all.map(|&(_, victim)| bodies.aim(victim, &shot.row));
        let all: Vec<Place> = all.collect();
        if shot.row.goes_on {
            let others = all.into_iter().filter(|place| place.of != first.of);
            shot.then.extend(others);
        } else if !all.is_empty() {
            shot.goal = Goal::To(all[shot.nth % all.len()]);
        }
    }
}
