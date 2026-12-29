use std::collections::HashMap;
use std::time::Duration;

use bevy::animation::graph::AnimationNodeIndex;
use bevy::animation::AnimationPlayer;
use bevy::asset::{AssetId, AssetServer, Assets, Handle, RenderAssetUsages};
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::system::{EntityCommands, SystemParam};
use bevy::image::Image;
use bevy::mesh::{Mesh, MeshTag};
use bevy::prelude::{
    Commands, Component, Entity, FromWorld, Name, Query, Rectangle, Res, ResMut, Resource, Time,
    Timer, TimerMode, Transform, Visibility, World,
};

use crate::commands::{AnimationEffects, AnimationLibrary, SkeletonBinding};

use crate::assets::ban::BanAsset;
use crate::assets::bms::BmsAsset;
use crate::assets::efp::format::{
    EeResource, EfController, EfStaticEmit, EfStoredEffect, EfStoredObject, EffectCommand,
    RenderShape, ViewMode,
};
use crate::assets::efp::{normalize_effect_path, JMXVEFF};
use crate::plugins::effects::components::*;
use crate::plugins::effects::instanced::EffectInstanced;
use crate::plugins::effects::material::SroEffectMaterial;
use crate::plugins::effects::trail::BandPoint;

/// Shared 1x1 quad in the XY plane used by every RenderPlate node.
#[derive(Resource)]
pub struct EffectQuad(pub Handle<Mesh>);

impl FromWorld for EffectQuad {
    fn from_world(world: &mut World) -> Self {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        Self(meshes.add(Rectangle::new(1.0, 1.0)))
    }
}

/// Converted RenderMesh meshes, cached per source .bms id (effect meshes
/// are never skinned or winding-reversed, so the id alone is the key).
///
/// Entries are weak `AssetId`s: the effect entities are the only strong
/// owners, so a mesh frees once the last instance despawns instead of being
/// pinned for the session. Lookups resolve via `Assets::get_strong_handle`
/// and rebuild on a dead id; `prune_effect_caches` sweeps dead entries.
#[derive(Resource, Default)]
pub struct EffectMeshes(pub HashMap<AssetId<BmsAsset>, AssetId<Mesh>>);

/// Shared immutable materials, cached per (texture, src_blend, dst_blend).
/// Nodes animate their tint via `MeshTag`, so every node with the same
/// texture and blend state can render with one material (and batch).
/// Weak `AssetId` entries, same lifetime scheme as [`EffectMeshes`] — the
/// materials transitively pin their textures, so releasing them matters.
/// Key: (texture, src_blend, dst_blend, color_op, alpha_op, band) — the color/alpha
/// texture-stage ops select the material's brightness multiplier (MODULATE2X
/// etc.), so nodes sharing a texture+blend but a different op must not share a
/// material. Bands draw last, so theirs is another.
#[derive(Resource, Default)]
pub struct EffectMaterials(
    pub HashMap<(Option<AssetId<Image>>, u32, u32, u32, u32, bool), AssetId<SroEffectMaterial>>,
);

/// Periodic sweep of the effect caches' dead entries (see [`EffectMeshes`]);
/// without it the maps themselves would grow for the whole session.
pub fn prune_effect_caches(
    meshes: Res<Assets<Mesh>>,
    materials: Res<Assets<SroEffectMaterial>>,
    mut mesh_cache: ResMut<EffectMeshes>,
    mut material_cache: ResMut<EffectMaterials>,
) {
    mesh_cache.0.retain(|_, id| meshes.contains(*id));
    material_cache.0.retain(|_, id| materials.contains(*id));
}

/// Everything a birth needs. `effects` is separate from the mutable `assets` so
/// a borrowed `&JMXVEFF` can outlive `&mut assets`.
#[derive(SystemParam)]
pub struct EffectSpawnParams<'w> {
    pub effects: Res<'w, Assets<JMXVEFF>>,
    pub assets: EffectSpawnAssets<'w>,
}

#[derive(SystemParam)]
pub struct EffectSpawnAssets<'w> {
    pub materials: ResMut<'w, Assets<SroEffectMaterial>>,
    pub meshes: ResMut<'w, Assets<Mesh>>,
    pub bms_assets: Res<'w, Assets<BmsAsset>>,
    pub bans: Res<'w, Assets<BanAsset>>,
    pub mesh_cache: ResMut<'w, EffectMeshes>,
    pub material_cache: ResMut<'w, EffectMaterials>,
    pub quad: Res<'w, EffectQuad>,
    pub additive_intensity: Res<'w, crate::plugins::effects::EffectAdditiveIntensity>,
    pub ldr_additive: Res<'w, crate::plugins::effects::EffectLdrAdditive>,
    pub soft_fade: Res<'w, crate::plugins::effects::EffectSoftFade>,
    pub time: Res<'w, Time>,
}

impl EffectSpawnAssets<'_> {
    /// The effect frame a node that is already `age` seconds old was born on.
    pub fn birth_frame(&self, age: f32) -> u32 {
        let born = self.time.elapsed_secs_f64() - f64::from(age);
        (born * f64::from(EFFECT_FPS)).round() as u32
    }
}

pub trait EffectCommandsExt {
    /// Spawn an effect wrapper at `transform`, optionally under `parent`.
    /// The node tree is instantiated once the asset finished loading.
    fn spawn_effect(
        &mut self,
        handle: Handle<JMXVEFF>,
        transform: Transform,
        parent: Option<Entity>,
    ) -> Entity;

    /// Spawn an effect as a child of `target` (bone, weapon wrapper, ...).
    fn attach_effect(
        &mut self,
        handle: Handle<JMXVEFF>,
        target: Entity,
        transform: Transform,
    ) -> Entity;
}

/// Tracks which animation's gated effects are currently live on a wrapper
/// with [`AnimationEffects`](crate::commands::AnimationEffects).
#[derive(Component, Default)]
pub struct ActiveAnimationEffects {
    node: Option<AnimationNodeIndex>,
    spawned: Vec<Entity>,
}

/// An animation-gated effect waiting out its keytime before the node tree
/// is instantiated (e.g. death smoke 2379ms into the die animation).
#[derive(Component)]
pub struct DelayedEffect {
    pub handle: Handle<JMXVEFF>,
    pub timer: Timer,
}

/// Spawns/despawns animation-gated resource effects when the played
/// animation changes: the wrapper's playing node is mapped back to its
/// (group, type) via the AnimationLibrary and the matching AnimationEffects
/// entries are spawned as delayed children; effects of the previously
/// playing animation are removed.
pub fn sync_animation_effects(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut wrappers: Query<(
        Entity,
        &AnimationPlayer,
        &AnimationLibrary,
        &AnimationEffects,
        &mut ActiveAnimationEffects,
        Option<&SkeletonBinding>,
    )>,
) {
    for (entity, player, library, effects, mut active, skeleton) in &mut wrappers {
        let playing = library.showing(player);
        if playing.map(|entry| entry.node) == active.node {
            continue;
        }
        for spawned in active.spawned.drain(..) {
            if let Ok(mut spawned) = commands.get_entity(spawned) {
                spawned.despawn();
            }
        }
        active.node = playing.map(|entry| entry.node);
        let Some(entry) = playing else { continue };
        let Some(mods) = effects.0.get(&(entry.group.clone(), entry.anim_type)) else {
            continue;
        };
        for entry_mod in mods {
            let handle = asset_server.load(format!("particles://{}", entry_mod.path));
            // bone-anchored entries follow their bone (e.g. transformed
            // characters' hand/spine auras); the rest sit on the wrapper
            let anchor = entry_mod
                .bone
                .as_ref()
                .and_then(|bone| skeleton.and_then(|s| s.bones.get(bone).copied()))
                .unwrap_or(entity);
            let spawned = commands
                .spawn((
                    DelayedEffect {
                        handle,
                        timer: Timer::new(
                            Duration::from_millis(entry_mod.delay_ms as u64),
                            TimerMode::Once,
                        ),
                    },
                    Transform::from_translation(entry_mod.offset),
                    Visibility::Inherited,
                    Name::new(format!("anim effect: {}", entry_mod.path)),
                    ChildOf(anchor),
                ))
                .id();
            active.spawned.push(spawned);
        }
    }
}

/// Turns [`DelayedEffect`] wrappers into live effect instances once their
/// keytime has elapsed.
pub fn start_delayed_effects(
    mut commands: Commands,
    time: Res<Time>,
    mut pending: Query<(Entity, &mut DelayedEffect)>,
) {
    for (entity, mut delayed) in &mut pending {
        if delayed.timer.tick(time.delta()).just_finished() {
            let handle = delayed.handle.clone();
            commands
                .entity(entity)
                .remove::<DelayedEffect>()
                .insert((EffectInstance { handle }, EffectPendingInit));
        }
    }
}

impl EffectCommandsExt for Commands<'_, '_> {
    fn spawn_effect(
        &mut self,
        handle: Handle<JMXVEFF>,
        transform: Transform,
        parent: Option<Entity>,
    ) -> Entity {
        let mut entity = self.spawn((
            EffectInstance { handle },
            EffectPendingInit,
            transform,
            Visibility::default(),
            Name::new("effect"),
        ));
        if let Some(parent) = parent {
            entity.insert(ChildOf(parent));
        }
        entity.id()
    }

    fn attach_effect(
        &mut self,
        handle: Handle<JMXVEFF>,
        target: Entity,
        transform: Transform,
    ) -> Entity {
        self.spawn_effect(handle, transform, Some(target))
    }
}

/// When a node is emitted and how much of it, exe-RE confirmed (worker
/// 0xc84e70): `ints = [start_frame, window_frames, period_frames, max_alive]`
/// and `spawn_rate`. The frames are those of the particle that emits.
/// See docs/formats/efp-jmxveff.md § Emission.
#[derive(Clone, Copy)]
pub struct EmitParams {
    pub start_frame: u32,
    pub window: u32,
    pub period: u32,
    pub max_alive: u32,
    /// Particles per emission tick; 0 is authored (a disabled emitter).
    pub rate: f32,
}

impl EmitParams {
    /// How many particles come on a frame of their source: inside the window
    /// `start..start+window`, on frames where `(frame - start) % period == 0`,
    /// the credit gains `rate`, clamped at the cap, and the whole numbers it
    /// crosses are the particles. `quality` is the share of the cap to use.
    pub fn burst(&self, frame: u32, quality: f32, credit: &mut f32) -> u32 {
        let Some(elapsed) = frame.checked_sub(self.start_frame) else {
            return 0;
        };
        if elapsed >= self.window || elapsed.checked_rem(self.period) != Some(0) {
            return 0;
        }
        let before = *credit;
        *credit = (before + self.rate).min((self.max_alive as f32 * quality).ceil());
        (credit.trunc() - before.trunc()).max(0.0) as u32
    }
}

impl From<&EfStaticEmit> for EmitParams {
    fn from(emit: &EfStaticEmit) -> Self {
        let [start_frame, window, period, max_alive] = emit.ints;
        Self {
            start_frame,
            window,
            period,
            max_alive,
            rate: emit.spawn_rate.max(0.0),
        }
    }
}

pub fn emit_params(node: &EfStoredObject) -> Option<EmitParams> {
    if let Some(emit) = node.static_emit() {
        return Some(emit.into());
    }
    node.emitters
        .iter()
        .find_map(|source| match &source.command {
            EffectCommand::StaticEmit(emit) => Some(emit.into()),
            _ => None,
        })
}

/// The node's program length in effect frames as authored by its baked
/// per-frame rows: the Frame* graph arrays (scale/diffuse/UV cells/BAN
/// keys) carry one entry per effect frame (exe RE: the interpreter selects
/// `programs[frame]`), so the longest array IS the node's cycle length.
/// The emission window counts too — an emitter lives at least as long as
/// it emits. 0 when the node has no baked rows at all.
pub fn program_frames(node: &EfStoredObject) -> u32 {
    use EffectCommand as C;
    let mut frames = emit_params(node)
        .map(|e| e.start_frame + e.window)
        .unwrap_or(0);
    let sources = node.programs.iter().chain(node.decorations.iter()).chain(
        node.controllers.iter().flat_map(|c| match c {
            EfController::Program(list) => list.as_slice(),
            _ => &[],
        }),
    );
    for source in sources {
        let rows = match &source.command {
            C::SetGraphScale(keys) => keys.len(),
            C::SetGraphDiffuse(keys) => keys.len(),
            C::TextureSlide(slide) => slide.frames.len(),
            C::SetBanPos(keys) => keys.len(),
            C::SetBanRot(keys) => keys.len(),
            _ => 0,
        };
        frames = frames.max(rows as u32);
    }
    frames
}

/// The node's program length in effect frames — the authored `program_len`
/// (exe: node+0x7c; instance lifetime, loop modulus, and percent-schedule
/// base). The fallback for a 0 length (rare/defensive) is the longest baked
/// row array, floored at the default particle life.
pub fn node_program_len(node: &EfStoredObject) -> u32 {
    if node.program_len > 0 {
        return node.program_len;
    }
    program_frames(node).max((DEFAULT_PARTICLE_LIFE * EFFECT_FPS) as u32)
}

/// How long an effect that plays once is to be seen, in seconds: until all is
/// gone that came of its first root particles. Callers despawn it after this,
/// before its root node may be emitted anew.
pub fn effect_oneshot_secs(effect: &JMXVEFF) -> f32 {
    let effect = &effect.effect;
    let root = &effect.nodes[effect.root];
    let start = emit_params(root).map_or(0, |emit| emit.start_frame);
    let first_round = start + node_program_len(root);
    let frames = frames_until_gone(effect, effect.root, first_round);
    (frames as f32 / EFFECT_FPS).clamp(0.3, 4.0)
}

/// Frames from the birth of a source until the last particle of a node it
/// emits in its first `source_frames` is gone, and all that came of that one.
/// What never dies counts for one round of its program.
fn frames_until_gone(effect: &EfStoredEffect, node: usize, source_frames: u32) -> u32 {
    let stored = &effect.nodes[node];
    let Some(emit) = emit_params(stored) else {
        return 0;
    };
    let length = node_program_len(stored);
    let dies = matches!(lifespan_of(stored, false), Lifespan::Once(_));
    let mut credit = 0.0;
    let mut births: Vec<u32> = Vec::new();
    for frame in 0..source_frames {
        if let Some(born) = frame.checked_sub(length).filter(|_| dies) {
            credit -= births[born as usize] as f32;
        }
        births.push(emit.burst(frame, 1.0, &mut credit));
    }
    let Some(last) = births.iter().rposition(|&count| count > 0) else {
        return 0;
    };
    let children = stored.children.iter();
    let after = children.map(|&child| frames_until_gone(effect, child, length));
    last as u32 + after.fold(length, u32::max)
}

/// The lifespan of a particle by the lifetime command of its node.
/// NeverExtinct is also the serialized default. `starts_over` is the root
/// node of an effect that plays on and on: it comes anew instead of dying.
///
/// [F OpenVSRO, e404152d5]
pub fn lifespan_of(node: &EfStoredObject, starts_over: bool) -> Lifespan {
    let length = node_program_len(node);
    let mut controllers = node.controllers.iter();
    if controllers.any(|c| matches!(c, EfController::NormalTimeLoopLife)) {
        return Lifespan::Loop(length);
    }
    match node.lifetime.as_ref().map(|lifetime| &lifetime.command) {
        Some(EffectCommand::NormalTimeLoop) => Lifespan::Loop(length),
        Some(EffectCommand::NormalTimeExtinct) if starts_over => Lifespan::Loop(length),
        Some(EffectCommand::NormalTimeExtinct) => Lifespan::Once(length),
        _ => Lifespan::Endless(length),
    }
}

fn resolve_render_mesh(
    assets: &mut EffectSpawnAssets,
    effect: &JMXVEFF,
    resource: &EeResource,
) -> Option<Handle<Mesh>> {
    let path = resource.mesh_paths().next()?;
    let bms_handle = effect.meshes.get(&normalize_effect_path(path))?;
    // Weak cache: a dead id (all effect instances gone, asset freed) falls
    // through to a rebuild. See `EffectMeshes`.
    let cached = assets.mesh_cache.0.get(&bms_handle.id()).copied();
    if let Some(mesh) = cached.and_then(|id| assets.meshes.get_strong_handle(id)) {
        return Some(mesh);
    }
    let bms = assets.bms_assets.get(bms_handle)?;
    // Never skinned: effect nodes spawn plain `Mesh3d` entities, so the mesh
    // must not carry joint attributes (see `BmsAsset::to_mesh`). RENDER_WORLD
    // only: nothing on the CPU reads effect geometry (they are
    // `NotShadowCaster`, so nameplate occlusion skips them too).
    let mesh = assets
        .meshes
        .add(bms.to_mesh(false, false, RenderAssetUsages::RENDER_WORLD));
    assets.mesh_cache.0.insert(bms_handle.id(), mesh.id());
    Some(mesh)
}

/// The shared material of a node's particles, or of the bands through them.
/// Their tint and TextureSlide UV travel per instance.
fn effect_material(
    assets: &mut EffectSpawnAssets,
    resource: &EeResource,
    texture: Option<Handle<Image>>,
    band: bool,
) -> Handle<SroEffectMaterial> {
    // weak cache, resolve-or-rebuild (see EffectMaterials)
    let key = (
        texture.as_ref().map(Handle::id),
        resource.src_blend,
        resource.dst_blend,
        resource.texture_stage[2], // color op
        resource.texture_stage[5], // alpha op
        band,
    );
    let cached = assets.material_cache.0.get(&key).copied();
    if let Some(material) = cached.and_then(|id| assets.materials.get_strong_handle(id)) {
        return material;
    }
    let mut material = SroEffectMaterial::from_resource(resource, texture);
    if material.dst_blend == 2 {
        material.params.x = material.base_color_scale * assets.additive_intensity.0;
    }
    material.set_ldr_additive(assets.ldr_additive.0);
    material.set_soft_fade(assets.soft_fade.0);
    material.last = band;
    let material = assets.materials.add(material);
    assets.material_cache.0.insert(key, material.id());
    material
}

/// Gives a new particle its looks: a plate or a mesh of its own (instanced.rs)
/// or a place in a band (trail.rs).
pub fn dress(
    particle: &mut EntityCommands,
    assets: &mut EffectSpawnAssets,
    effect: &JMXVEFF,
    node: usize,
) {
    let stored = &effect.effect.nodes[node];
    let (shape, resource) = stored.shape();
    let mesh = match shape {
        RenderShape::None => return,
        RenderShape::Plate => Some(assets.quad.0.clone()),
        RenderShape::Mesh => {
            let Some(mesh) = resolve_render_mesh(assets, effect, resource) else {
                return;
            };
            Some(mesh)
        }
        RenderShape::LinkPipe | RenderShape::LinkDPipe | RenderShape::LinkObj => None,
    };
    let path = resource.texture_paths().next();
    let texture = path.and_then(|path| effect.textures.get(&normalize_effect_path(path)));
    let material = effect_material(assets, resource, texture.cloned(), mesh.is_none());
    particle.insert((MeshTag::new(u32::MAX), EffectVisual::default()));
    match mesh {
        Some(mesh) => particle.insert(EffectInstanced {
            mesh,
            material,
            slot: effect.draw_slots[node],
        }),
        None => particle.insert(BandPoint {
            material,
            shape,
            stays: stored.timeline.anchor_depth() == 0,
            left: None,
        }),
    };
    if shape == RenderShape::Plate && stored.view_mode != ViewMode::None {
        particle.insert(EffectBillboard(stored.view_mode));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::efp::format::EeSourceData;

    /// `[start, window, period, cap]` at one particle per tick.
    fn emits(ints: [u32; 4]) -> EmitParams {
        let spawn_rate = 1.0;
        EmitParams::from(&EfStaticEmit { ints, spawn_rate })
    }

    /// The exe-traced emission model: a `[0, 20, 1, 20]` emitter is a steady
    /// one-per-frame stream up to the cap, `[0, 30, 2, 15]` (the rare-aura
    /// ribbons) emits every other frame, and 0 is never.
    #[test]
    fn emission_follows_the_frame_accumulator_model() {
        let count = |ints, frames| -> u32 {
            let mut credit = 0.0;
            let bursts = 0..frames;
            bursts
                .map(|frame| emits(ints).burst(frame, 1.0, &mut credit))
                .sum()
        };
        assert_eq!(count([0, 20, 1, 20], 10), 10);
        assert_eq!(count([0, 20, 1, 7], 40), 7);
        assert_eq!(count([5, 20, 1, 20], 10), 5);
        assert_eq!(count([0, 1, 1, 1], 40), 1);
        assert_eq!(count([0, 30, 2, 15], 40), 15);
        for never in [[0, 0, 1, 9], [0, 9, 0, 9], [0, 9, 1, 0]] {
            assert_eq!(count(never, 40), 0);
        }
    }

    #[test]
    fn a_lower_quality_leaves_every_emitter_one_particle() {
        let burst = |cap, quality| {
            let mut credit = 0.0;
            let emitter = EmitParams {
                rate: 100.0,
                ..emits([0, 1, 1, cap])
            };
            emitter.burst(0, quality, &mut credit)
        };
        assert_eq!([10, 3, 1, 0].map(|cap| burst(cap, 0.25)), [3, 1, 1, 0]);
    }

    /// An effect of nodes that are each emitted by the one before them.
    fn oneshot_secs(line: &[([u32; 4], u32)]) -> f32 {
        let nodes = line.iter().enumerate().map(|(at, &(ints, program_len))| {
            let spawn_rate = 1.0;
            let emit = EfStaticEmit { ints, spawn_rate };
            EfStoredObject {
                program_len,
                controllers: vec![EfController::StaticEmit(emit)],
                lifetime: Some(EeSourceData {
                    command: EffectCommand::NormalTimeExtinct,
                    variant: 0,
                    mode: 0,
                    start: 0.0,
                    step: 1.0,
                    end: 0.0,
                }),
                children: (at + 1..line.len()).take(1).collect(),
                ..Default::default()
            }
        });
        effect_oneshot_secs(&JMXVEFF {
            effect: EfStoredEffect {
                nodes: nodes.collect(),
                ..Default::default()
            },
            draw_slots: Vec::new(),
            textures: HashMap::new(),
            meshes: HashMap::new(),
            animations: HashMap::new(),
        })
    }

    #[test]
    fn an_effect_that_plays_once_lasts_until_its_last_particle_is_gone() {
        let once = [0, 1, 1, 1];
        // What is emitted last outlives the one that emitted it.
        assert_eq!(oneshot_secs(&[(once, 20), ([15, 1, 1, 1], 10)]), 1.25);
        // Its first node would be emitted anew after 20 frames.
        assert_eq!(oneshot_secs(&[([0, 100, 1, 1], 20)]), 1.0);
        // The last of these comes after the first is dead.
        assert_eq!(oneshot_secs(&[(once, 20), ([0, 20, 6, 2], 8)]), 1.3);
    }
}
