//! A structure of a fortress as a body in the world [F OpenVSRO, e404152d5]: the model it wears
//! as it is hurt, the fire and smoke on it, the sound of its breaking, and the swing of a gate.
//!
//! The idea: what a structure shows is a function of two things, its HP, which is the monster's
//! own [`EntityVitals`] (kept by the hits and by 0x3057), and its state bits (0x385F). A system
//! compares what it should show with what it shows and changes the difference only.
//! `atstructeffect.txt` says what each stage looks like (`sro_textdata::structeffect`); this
//! module says at which stage a structure stands, and which clip a gate plays.
//!
//! The body of a gate is built like a character's, but it is none: its state drives its clips, so
//! the movement and the idle moves of the player module must leave it alone. [`DeadWrapper`] is
//! how they are told. Its clips are found by their number in the body's animation table.

use bevy::prelude::*;
use packets::agent::entity_spawn::{STRUCTURE_DESTROYED, STRUCTURE_OPEN};
use packets::agent::siege::SiegeUpdate;
use rand::Rng;
use sro_textdata::structeffect::{StageSound, DAMAGE_STAGES, MODEL_STAGES};

use super::DeadWrapper;
use crate::assets::textdata::characterdata::{CharacterDataRow, StructureKind};
use crate::assets::textdata::effectsound::SoundAddress;
use crate::commands::{AnimationLibrary, SpawnedFromResource};
use crate::plugins::animation_sounds::WorldSound;
use crate::plugins::audio_events::pick_variant;
use crate::plugins::combat::{Slain, TimedEffect};
use crate::plugins::dynamic_resource_loader::UnloadedResource;
use crate::plugins::effects::{EffectCommandsExt, OneShotEffect};
use crate::plugins::net::entities::{CharacterRef, EntityVitals, NetworkEntities};
use crate::plugins::textdata::Tables;
use crate::scenes::in_playable_world;

/// Up to this share of its HP a structure wears its damaged model [F OpenVSRO, e404152d5].
const DAMAGED_SHARE: f32 = 0.6;

/// How long a burst of a stage of damage may last before it is taken away. Starting value, as
/// that of the bursts of buffs: no effect file says how long it plays.
const BURST_SECS: f32 = 6.0;

/// The clips of a gate, by their number in the animation table of its model [V PK2], and the order
/// in which it plays them [F OpenVSRO, e404152d5]: the opening and then the open pose, the
/// shutting and then the shut one.
const SHUT: u32 = 0;
const OPEN: u32 = 61;
const SHUTTING: u32 = 81;
const OPENING: u32 = 122;

/// A structure of a fortress: its place, from its spawn record, and its state, from the spawn
/// record and 0x385F.
#[derive(Component)]
#[require(Staged)]
pub struct SiegeStructure {
    /// Its number in `eventzonedata.txt`, by which the lists of 0x385F name it.
    place: u32,
    /// [`STRUCTURE_DESTROYED`], and for a gate [`STRUCTURE_OPEN`].
    state: u16,
    kind: StructureKind,
}

impl SiegeStructure {
    pub fn new(place: u32, state: u16, kind: StructureKind) -> Self {
        Self { place, state, kind }
    }

    /// What it is, by the characterdata row.
    pub fn kind(&self) -> StructureKind {
        self.kind
    }

    /// Its number in `eventzonedata.txt`.
    pub fn place(&self) -> u32 {
        self.place
    }

    /// Whether it bars the way: a gate or a barricade only in state 0, any other structure
    /// always.
    pub fn is_shut(&self) -> bool {
        match self.kind {
            StructureKind::Gate | StructureKind::Barricade => self.state == 0,
            _ => true,
        }
    }
}

/// A guard that a guild has posted in its fortress. Its guild is its [`GuildNumber`].
///
/// [`GuildNumber`]: crate::plugins::net::guild::GuildNumber
#[derive(Component)]
pub struct PostedGuard;

/// What a structure shows now, to see what is to change.
#[derive(Component, Default)]
pub struct Staged {
    /// The model stage on show, `None` before the first.
    model: Option<usize>,
    /// The model last asked for, as an asset path in lower case.
    loaded: Option<String>,
    /// The stage of damage whose effects burn, `None` while the structure is whole.
    damage: Option<usize>,
    /// The effects of that stage that go on until it changes.
    burning: Vec<Entity>,
}

/// The body of a gate and the pose it holds, `None` before the first look at it.
#[derive(Component, Default)]
struct GateBody(Option<Pose>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pose {
    Shut,
    Opening,
    Open,
    Shutting,
}

impl Pose {
    /// The clip of the pose, and whether it goes on until the pose changes.
    fn clip(self) -> (u32, bool) {
        match self {
            Pose::Shut => (SHUT, true),
            Pose::Opening => (OPENING, false),
            Pose::Open => (OPEN, true),
            Pose::Shutting => (SHUTTING, false),
        }
    }

    /// The pose to take on, if it is to change. A gate that is asked to open opens, and stands
    /// open when that is over; one that is asked to shut does the same the other way.
    fn next(self, open: bool, finished: bool) -> Option<Pose> {
        match (self, open) {
            (Pose::Shut | Pose::Shutting, true) => Some(Pose::Opening),
            (Pose::Open | Pose::Opening, false) => Some(Pose::Shutting),
            (Pose::Opening, true) if finished => Some(Pose::Open),
            (Pose::Shutting, false) if finished => Some(Pose::Shut),
            _ => None,
        }
    }
}

pub(super) fn plugin(app: &mut App) {
    let systems = (hear_structures, show_structures, settle_bodies, move_gates).chain();
    app.add_systems(Update, systems.run_if(in_playable_world));
}

/// 0x385F tells that a structure has another state (11), and of every structure of a fortress its
/// HP and state, every 30 s in a war (15). A structure that has HP again is no more slain.
fn hear_structures(
    mut updates: MessageReader<SiegeUpdate>,
    index: Res<NetworkEntities>,
    mut structures: Query<(Entity, &mut SiegeStructure, Option<&mut EntityVitals>)>,
    mut commands: Commands,
) {
    for update in updates.read() {
        match update {
            SiegeUpdate::StructureChanged { uid, state, .. } => {
                let Some(entity) = index.get(*uid) else {
                    continue;
                };
                if let Ok((_, mut structure, _)) = structures.get_mut(entity) {
                    if structure.state != *state {
                        structure.state = *state;
                    }
                }
            }
            SiegeUpdate::Structures {
                structures: listed, ..
            } => {
                for status in listed {
                    let at = structures
                        .iter_mut()
                        .find(|(_, structure, _)| structure.place == status.place);
                    let Some((entity, mut structure, vitals)) = at else {
                        continue;
                    };
                    if structure.state != status.state {
                        structure.state = status.state;
                    }
                    if let Some(mut vitals) = vitals.filter(|vitals| vitals.hp != status.hp) {
                        vitals.apply_server_hp(status.hp);
                    }
                    if status.hp > 0 {
                        commands.entity(entity).try_remove::<Slain>();
                    }
                }
            }
            _ => {}
        }
    }
}

/// The model stage and the stage of damage of a structure [F OpenVSRO, e404152d5]. One destroyed,
/// or with no HP to speak of, is at the last of both. A whole one wears the first model and has no
/// damage. Else the model is the damaged one from 60 % of the HP down, and the stage of damage
/// rises by one with each fifth of the HP lost.
fn stages(destroyed: bool, vitals: Option<&EntityVitals>) -> (usize, Option<usize>) {
    const LAST: (usize, Option<usize>) = (MODEL_STAGES - 1, Some(DAMAGE_STAGES - 1));
    const SPAN: f64 = (DAMAGE_STAGES - 1) as f64;
    let Some(vitals) = vitals.filter(|vitals| vitals.max_hp > 0) else {
        return LAST;
    };
    if destroyed {
        return LAST;
    }
    if vitals.hp >= vitals.max_hp {
        return (0, None);
    }
    // The share is a float, as in the original.
    let share = (f64::from(vitals.hp) / f64::from(vitals.max_hp)) as f32;
    let damage = (SPAN - f64::from(share) * SPAN) as usize;
    (usize::from(share <= DAMAGED_SHARE), Some(damage))
}

/// Brings what a structure shows to its stages: the model, the sound of reaching a worse one, and
/// the effects of the stage of damage.
fn show_structures(
    mut structures: Query<
        (
            Entity,
            &SiegeStructure,
            &mut Staged,
            &CharacterRef,
            Option<&EntityVitals>,
        ),
        Or<(Changed<SiegeStructure>, Changed<EntityVitals>)>,
    >,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut sounds: MessageWriter<WorldSound>,
    mut commands: Commands,
) {
    for (root, structure, mut staged, character, vitals) in &mut structures {
        let Some(row) = tables.character_data.get(&(character.0 as i32)) else {
            continue;
        };
        let Some(look) = tables.struct_effects.get(row.code_name()) else {
            continue;
        };
        let destroyed = structure.state & STRUCTURE_DESTROYED != 0;
        let (model, damage) = stages(destroyed, vitals);

        if staged.model != Some(model) {
            // What the spawn has loaded is the model of the row, which is that of the first stage.
            if staged.model.is_none() {
                let own = tables.character_data.model_path(row);
                staged.loaded = own.map(|path| path.to_ascii_lowercase());
            }
            if let Some(path) = &look.models[model] {
                let path = format!("data://{}", path.to_ascii_lowercase());
                if staged.loaded.as_ref() != Some(&path) {
                    let handle = asset_server.load(path.clone());
                    commands.entity(root).try_insert(UnloadedResource(handle));
                    staged.loaded = Some(path);
                }
            }
            if staged.model.is_some_and(|before| model > before) {
                let sound = look.sounds[model].as_ref();
                sounds.write_batch(sound.and_then(|sound| heard(root, sound, row, &tables)));
            }
            staged.model = Some(model);
        }

        if staged.damage != damage {
            let before = staged.damage;
            for burning in staged.burning.drain(..) {
                commands.entity(burning).try_despawn();
            }
            if let Some(now) = damage {
                let starting = look.effects[now].iter();
                for effect in starting.filter(|effect| effect.starts(before, now)) {
                    let handle = asset_server.load(format!("particles://{}", effect.path));
                    let at = Transform::from_translation(Vec3::from(effect.offset));
                    let spawned = commands.attach_effect(handle, root, at);
                    if effect.looping {
                        staged.burning.push(spawned);
                    } else {
                        let burst = (TimedEffect::new(BURST_SECS), OneShotEffect);
                        commands.entity(spawned).insert(burst);
                    }
                }
            }
            staged.damage = damage;
        }
    }
}

/// The sound of a stage, from the rows of the sound class of the structure. The camera does not
/// shake: the client has no such thing yet.
fn heard(
    emitter: Entity,
    sound: &StageSound,
    row: &CharacterDataRow,
    tables: &Tables,
) -> Option<WorldSound> {
    let class = &tables.skill_effects.character(Some(row))?.sound_class;
    let address = SoundAddress::new(class, &sound.handle);
    let rows = tables.effect_sounds.sounds(&address);
    let row = pick_variant(rows, rand::rng().random::<f32>())?;
    Some(WorldSound {
        emitter,
        path: row.path.clone(),
        volume: row.gain(),
        varied: false,
    })
}

/// A body that has come under a structure takes the place of those it had: the structure has
/// the model of its stage only. And the body of a gate is marked as such.
fn settle_bodies(
    new: Query<(Entity, &ChildOf, Option<&AnimationLibrary>), Added<SpawnedFromResource>>,
    structures: Query<&Children, With<SiegeStructure>>,
    bodies: Query<(), With<SpawnedFromResource>>,
    mut commands: Commands,
) {
    for (body, owner, library) in &new {
        let Ok(parts) = structures.get(owner.parent()) else {
            continue;
        };
        for old in parts
            .iter()
            .filter(|part| *part != body && bodies.contains(*part))
        {
            commands.entity(old).try_despawn();
        }
        let has = |library: &AnimationLibrary, clip: u32| {
            library.entries.iter().any(|entry| entry.anim_type == clip)
        };
        let is_gate = library.is_some_and(|library| {
            [SHUT, OPEN, SHUTTING, OPENING]
                .into_iter()
                .all(|clip| has(library, clip))
        });
        if is_gate {
            commands
                .entity(body)
                .try_insert((GateBody::default(), DeadWrapper));
        }
    }
}

/// A gate stands in the pose that its state asks for, and goes through the opening or the
/// shutting to get there. One that comes into view stands in it at once.
fn move_gates(
    mut gates: Query<(
        &ChildOf,
        &AnimationLibrary,
        &mut AnimationPlayer,
        &mut GateBody,
    )>,
    structures: Query<&SiegeStructure>,
) {
    for (owner, library, mut player, mut gate) in &mut gates {
        let Ok(structure) = structures.get(owner.parent()) else {
            continue;
        };
        let open = structure.state & STRUCTURE_OPEN != 0;
        let next = match gate.0 {
            None => Some(if open { Pose::Open } else { Pose::Shut }),
            Some(pose) => pose.next(open, player.all_finished()),
        };
        let Some(next) = next else {
            continue;
        };
        let (number, repeats) = next.clip();
        let Some(clip) = library
            .entries
            .iter()
            .find(|entry| entry.anim_type == number)
        else {
            continue;
        };
        player.stop_all();
        let playing = player.play(clip.node);
        if repeats {
            playing.repeat();
        }
        gate.0 = Some(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hurt(hp: u32) -> EntityVitals {
        EntityVitals { hp, max_hp: 1000 }
    }

    #[test]
    fn a_structure_is_whole_then_damaged_from_sixty_percent_then_broken() {
        let at = |destroyed, vitals: Option<EntityVitals>| stages(destroyed, vitals.as_ref());
        assert_eq!(at(false, Some(hurt(1000))), (0, None));
        assert_eq!(at(false, Some(hurt(900))), (0, Some(0)));
        assert_eq!(at(false, Some(hurt(500))), (1, Some(2)));
        assert_eq!(at(false, Some(hurt(0))), (1, Some(5)));
        assert_eq!(at(true, Some(hurt(500))), (2, Some(5)));
        assert_eq!(at(false, None), (2, Some(5)));
    }

    #[test]
    fn a_gate_goes_through_the_opening_and_the_shutting() {
        assert_eq!(Pose::Shut.next(true, false), Some(Pose::Opening));
        assert_eq!(Pose::Opening.next(true, false), None);
        assert_eq!(Pose::Opening.next(true, true), Some(Pose::Open));
        assert_eq!(Pose::Open.next(true, true), None);
        assert_eq!(Pose::Open.next(false, true), Some(Pose::Shutting));
        assert_eq!(Pose::Shutting.next(false, true), Some(Pose::Shut));
        // Asked the other way while it moves, it turns at once.
        assert_eq!(Pose::Opening.next(false, false), Some(Pose::Shutting));
        assert_eq!(Pose::Shutting.next(true, false), Some(Pose::Opening));
    }

    #[test]
    fn only_a_gate_and_a_barricade_ever_leave_the_way_free() {
        let shut = |kind, state| SiegeStructure::new(1, state, kind).is_shut();
        assert!(shut(StructureKind::Gate, 0));
        assert!(!shut(StructureKind::Gate, STRUCTURE_OPEN));
        assert!(!shut(StructureKind::Barricade, STRUCTURE_DESTROYED));
        assert!(shut(StructureKind::Tower, STRUCTURE_DESTROYED));
    }
}
