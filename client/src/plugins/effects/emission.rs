//! Emission of effect particles. A node with a StaticEmit gets its particles
//! from those of its parent node, the root node from the effect itself, on the
//! frames of the one that emits. A whole cascade comes out in one step: a new
//! particle runs the first frame of its program at once and emits from where
//! that takes it. A node without a StaticEmit never gets any.
//!
//! [F OpenVSRO, e404152d5]

use bevy::asset::{AssetServer, LoadState, RecursiveDependencyLoadState};
use bevy::ecs::hierarchy::ChildOf;
use bevy::math::{Affine3A, Quat, Vec3};
use bevy::prelude::{
    warn, Children, Commands, Entity, Has, Name, Query, Res, Time, Transform, Visibility, With,
    Without,
};

use crate::assets::efp::JMXVEFF;
use crate::plugins::effects::components::*;
use crate::plugins::effects::instanced::EffectInstanced;
use crate::plugins::effects::spawn::{
    dress, emit_params, lifespan_of, EffectSpawnAssets, EffectSpawnParams,
};
use crate::plugins::effects::systems::run_program;
use crate::plugins::effects::trail::BandPoint;
use crate::plugins::effects::{EffectPlaybackSpeed, EffectQualityScale};

/// Starts pending effects once their asset (including dependencies) finished
/// loading.
pub fn instantiate_effects(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut params: EffectSpawnParams,
    quality: Res<EffectQualityScale>,
    pending: Query<(Entity, &EffectInstance, Has<OneShotEffect>), With<EffectPendingInit>>,
) {
    for (entity, instance, one_shot) in &pending {
        // Missing files (dangling references in game data) or parse failures
        // (the few odd-version .efp) must not leave pending wrappers around.
        if matches!(
            asset_server.get_load_state(&instance.handle),
            Some(LoadState::Failed(_))
        ) || matches!(
            asset_server.get_recursive_dependency_load_state(&instance.handle),
            Some(RecursiveDependencyLoadState::Failed(_))
        ) {
            warn!(
                "effect failed to load, dropping instance: {:?}",
                instance.handle.path()
            );
            commands.entity(entity).despawn();
            continue;
        }
        if !asset_server.is_loaded_with_dependencies(&instance.handle) {
            continue;
        }
        let Some(effect) = params.effects.get(&instance.handle) else {
            continue;
        };
        let node = EffectNode {
            handle: instance.handle.clone(),
            node: effect.effect.root,
            step: 0,
            rest: 0.0,
            due: 1,
            born: 0,
            lifespan: Lifespan::WhileRootLives,
            root: entity,
        };
        let mut emitter = EffectEmitter::of(effect, &[effect.effect.root]);
        Births {
            commands: &mut commands,
            assets: &mut params.assets,
            effect,
            pool: &mut EffectPool::default(),
            loops: !one_shot,
            quality: quality.0,
        }
        .emit_due(&node, &mut emitter, || vec![Link::effect(entity)]);
        commands
            .entity(entity)
            .remove::<EffectPendingInit>()
            .insert((node, emitter, EffectPool::default()));
    }
}

/// Lets effects play out: what starts over does so no more, and the effect itself emits nothing.
pub fn end_effects(
    ending: Query<(Entity, Option<&Children>), With<EndingEffect>>,
    mut particles: Query<(&mut EffectNode, &EmittedBy)>,
    mut commands: Commands,
) {
    for (effect, children) in &ending {
        let mut ended = commands.entity(effect);
        ended.remove::<(EndingEffect, EffectEmitter)>();
        ended.insert(OneShotEffect);
        for &particle in children.into_iter().flatten() {
            let Ok((mut node, by)) = particles.get_mut(particle) else {
                continue;
            };
            let Lifespan::Loop(length) = node.lifespan else {
                continue;
            };
            if by.emitter == effect {
                node.step %= length;
                node.lifespan = Lifespan::Once(length);
            }
        }
    }
}

/// Ages the particles and takes out those at the end of their program.
pub fn tick_effect_nodes(
    time: Res<Time>,
    speed: Res<EffectPlaybackSpeed>,
    mut commands: Commands,
    mut nodes: Query<
        (Entity, &mut EffectNode, Option<&EmittedBy>),
        (Without<PooledParticle>, Without<EffectSimPaused>),
    >,
    mut emitters: Query<&mut EffectEmitter>,
    mut effects: Query<(&mut EffectPool, Option<&EffectTimeScale>)>,
) {
    let seconds = time.delta_secs() * speed.0;
    for (entity, mut node, by) in &mut nodes {
        let Ok((mut pool, scale)) = effects.get_mut(node.root) else {
            // The effect went in the very frame it emitted this one.
            commands.entity(entity).try_despawn();
            continue;
        };
        // Per-effect playback rate (rare-item auras slow their loop/pulse).
        node.advance(seconds * scale.map_or(1.0, |scale| scale.0));
        let Some(by) = by else {
            continue;
        };
        if let Lifespan::Once(length) = node.lifespan {
            if node.step < length {
                continue;
            }
            // The next can be emitted at once, whatever still follows this one.
            if let Ok(mut source) = emitters.get_mut(by.emitter) {
                source.groups[by.group].give_back();
            }
            node.lifespan = Lifespan::Retired(length);
            if emitters.contains(entity) {
                commands
                    .entity(entity)
                    .try_remove::<(EffectInstanced, EffectVisual, BandPoint)>();
            }
        }
        if !matches!(node.lifespan, Lifespan::Retired(_)) {
            continue;
        }
        let leaf = match emitters.get(entity) {
            // After a long frame the dead one has yet to emit what it missed.
            Ok(emitter) if emitter.alive > 0 || !node.due_steps().is_empty() => continue,
            emitter => emitter.is_err(),
        };
        if let Ok(mut source) = emitters.get_mut(by.emitter) {
            source.alive -= 1;
        }
        if leaf {
            pool.0.entry(node.node).or_default().push(entity);
            commands.entity(entity).try_insert((
                PooledParticle,
                Visibility::Hidden,
                ChildOf(node.root),
            ));
        } else {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Emits what is due on the new steps of every particle that emits.
pub fn emit_particles(
    mut commands: Commands,
    mut params: EffectSpawnParams,
    quality: Res<EffectQualityScale>,
    mut sources: Query<(Entity, &EffectNode, &mut EffectEmitter), Without<EffectSimPaused>>,
    particles: Query<(&Transform, &EffectMotion, &ChildOf, &EmittedBy)>,
    mut effects: Query<(&mut EffectPool, Has<OneShotEffect>)>,
) {
    for (entity, node, mut emitter) in &mut sources {
        let Some(effect) = params.effects.get(&node.handle) else {
            continue;
        };
        let Ok((mut pool, one_shot)) = effects.get_mut(node.root) else {
            continue;
        };
        Births {
            commands: &mut commands,
            assets: &mut params.assets,
            effect,
            pool: &mut pool,
            loops: !one_shot,
            quality: quality.0,
        }
        .emit_due(node, &mut emitter, || {
            line_of(entity, node.root, &particles)
        });
    }
}

/// One in the line of emission: the effect, then the particle that emitted the
/// next one, down to the last. Everything is seen from the effect.
struct Link {
    entity: Entity,
    inner: Affine3A,
    /// How it is turned, without its billboard and the spin of its shape.
    turn: Quat,
    flight: Vec3,
}

impl Link {
    fn effect(root: Entity) -> Self {
        Self {
            entity: root,
            inner: Affine3A::IDENTITY,
            turn: Quat::IDENTITY,
            flight: Vec3::ZERO,
        }
    }

    fn carries(&self, entity: Entity, place: &Transform, motion: &EffectMotion) -> Self {
        Self {
            entity,
            inner: self.inner * place.compute_affine(),
            turn: self.turn * motion.origin_rotation * motion.base_rotation,
            flight: self.inner.transform_vector3(motion.velocity),
        }
    }

    /// Where a particle that `source` emits starts under this one, and its
    /// flight: it flies on with its source, less what carries it anyway.
    fn start(&self, source: &Link) -> (Transform, Vec3) {
        if self.entity == source.entity {
            return (Transform::IDENTITY, Vec3::ZERO);
        }
        let inside = self.inner.inverse();
        (
            Transform {
                translation: inside.transform_point3(source.inner.translation.into()),
                rotation: self.turn.inverse() * source.turn,
                scale: Vec3::ONE,
            },
            inside.transform_vector3(source.flight - self.flight),
        )
    }
}

fn line_of(
    source: Entity,
    root: Entity,
    particles: &Query<(&Transform, &EffectMotion, &ChildOf, &EmittedBy)>,
) -> Vec<Link> {
    let up = std::iter::successors(Some(source), |&entity| {
        particles.get(entity).ok().map(|(_, _, _, by)| by.emitter)
    });
    let up: Vec<Entity> = up.take_while(|&entity| entity != root).collect();
    let mut line = vec![Link::effect(root)];
    for entity in up.into_iter().rev() {
        let Ok((place, motion, parent, _)) = particles.get(entity) else {
            continue;
        };
        let anchor = line.iter().find(|link| link.entity == parent.parent());
        let link = anchor.unwrap_or(&line[0]).carries(entity, place, motion);
        line.push(link);
    }
    line
}

impl EffectGroup {
    fn give_back(&mut self) {
        self.credit = (self.credit - 1.0).max(0.0);
    }
}

impl EffectEmitter {
    pub fn of(effect: &JMXVEFF, nodes: &[usize]) -> Self {
        let groups = nodes.iter().filter_map(|&node| {
            Some(EffectGroup {
                node,
                params: emit_params(effect.effect.nodes.get(node)?)?,
                credit: 0.0,
            })
        });
        Self {
            groups: groups.collect(),
            alive: 0,
        }
    }

    /// Step, group and number of the particles to emit on the due steps.
    fn bursts(&mut self, node: &EffectNode, quality: f32) -> Vec<(u32, usize, u32)> {
        let mut bursts = Vec::new();
        for step in node.due_steps() {
            for (index, group) in self.groups.iter_mut().enumerate() {
                let frame = node.frame(step);
                let count = group.params.burst(frame, quality, &mut group.credit);
                if count > 0 {
                    bursts.push((step, index, count));
                }
            }
        }
        bursts
    }
}

struct Births<'a, 'w, 's, 'p> {
    commands: &'a mut Commands<'w, 's>,
    assets: &'a mut EffectSpawnAssets<'p>,
    effect: &'a JMXVEFF,
    pool: &'a mut EffectPool,
    /// The effect plays on and on: its root particles start over.
    loops: bool,
    quality: f32,
}

impl Births<'_, '_, '_, '_> {
    /// Most frames emit nothing, so the line comes only when it is needed.
    fn emit_due(
        &mut self,
        node: &EffectNode,
        emitter: &mut EffectEmitter,
        line: impl FnOnce() -> Vec<Link>,
    ) {
        let bursts = emitter.bursts(node, self.quality);
        if !bursts.is_empty() {
            self.emit(node, emitter, bursts, &mut line());
        }
    }

    fn emit(
        &mut self,
        node: &EffectNode,
        emitter: &mut EffectEmitter,
        bursts: Vec<(u32, usize, u32)>,
        line: &mut Vec<Link>,
    ) {
        for (step, group, count) in bursts {
            for _ in 0..count {
                let of = emitter.groups[group].node;
                let lifespan = self.give_birth(of, node, step, group, line);
                emitter.alive += u32::from(lifespan.is_some());
                if matches!(lifespan, None | Some(Lifespan::Retired(_))) {
                    emitter.groups[group].give_back();
                }
            }
        }
    }

    /// The particle's lifespan, or none if it is over already after a long
    /// frame and has left nothing behind.
    fn give_birth(
        &mut self,
        of: usize,
        source: &EffectNode,
        step: u32,
        group: usize,
        line: &mut Vec<Link>,
    ) -> Option<Lifespan> {
        let effect = &self.effect.effect;
        let stored = &effect.nodes[of];
        let mut node = EffectNode {
            handle: source.handle.clone(),
            node: of,
            step: source.step - step,
            rest: source.rest,
            due: source.step - step + 1,
            born: 0,
            lifespan: lifespan_of(stored, self.loops && of == effect.root),
            root: source.root,
        };
        node.born = self.assets.birth_frame(node.age());
        let mut emitter = EffectEmitter::of(self.effect, &stored.children);
        if let Lifespan::Once(length) = node.lifespan {
            if node.step >= length {
                node.lifespan = Lifespan::Retired(length);
            }
        }
        let dead = matches!(node.lifespan, Lifespan::Retired(_));
        if dead && emitter.groups.is_empty() {
            return None;
        }

        let from = &line[line.len() - 1];
        let depth = stored.timeline.anchor_depth() as usize;
        let mut anchor = match depth {
            0 => &line[0],
            _ => &line[line.len().saturating_sub(depth)],
        };
        let (mut place, mut velocity) = anchor.start(from);
        if !(place.translation.is_finite() && velocity.is_finite()) {
            anchor = &line[0];
            (place, velocity) = anchor.start(from);
        }
        if anchor.entity == node.root {
            place.scale = Vec3::splat(effect.root_scale.max(f32::EPSILON));
        }
        if depth == 0 && stored.timeline.starts_upright() {
            place.rotation = Quat::IDENTITY;
        }
        let mut motion = EffectMotion {
            origin: place.translation,
            origin_rotation: place.rotation,
            velocity,
            ..Default::default()
        };
        let cache = EffectProgramCache::build(stored, self.effect);
        let bans = &self.assets.bans;
        run_program(
            &node,
            stored,
            &cache,
            &mut motion,
            &mut place,
            bans,
            node.age(),
        );

        let by = EmittedBy {
            emitter: from.entity,
            group,
        };
        let parked = self.pool.0.get_mut(&of).and_then(Vec::pop);
        let entity = parked.unwrap_or_else(|| self.commands.spawn_empty().id());
        let parent = ChildOf(anchor.entity);
        if !emitter.groups.is_empty() {
            let link = anchor.carries(entity, &place, &motion);
            line.push(link);
            let bursts = emitter.bursts(&node, self.quality);
            self.emit(&node, &mut emitter, bursts, line);
            line.pop();
            if dead && emitter.alive == 0 {
                self.commands.entity(entity).despawn();
                return None;
            }
        }

        let lifespan = node.lifespan;
        let mut particle = self.commands.entity(entity);
        particle.try_insert((
            node,
            by,
            motion,
            cache,
            place,
            Visibility::default(),
            parent,
        ));
        if parked.is_some() {
            particle
                .remove::<PooledParticle>()
                .entry::<BandPoint>()
                .and_modify(|mut point| point.left = None);
            return Some(lifespan);
        }
        particle.insert(Name::new(stored.name.clone()));
        if !dead {
            dress(&mut particle, self.assets, self.effect, of);
        }
        if !emitter.groups.is_empty() {
            particle.insert(emitter);
        }
        Some(lifespan)
    }
}

#[cfg(test)]
pub mod tests {
    use std::collections::{HashMap, HashSet};
    use std::f32::consts::FRAC_PI_2;
    use std::time::Duration;

    use bevy::app::{App, TaskPoolPlugin, Update};
    use bevy::asset::{AssetApp, AssetPlugin, Handle};
    use bevy::ecs::bundle::Bundle;
    use bevy::ecs::schedule::IntoScheduleConfigs;
    use bevy::math::Mat4;
    use bevy::mesh::{Mesh, MeshTag};
    use bevy::prelude::{GlobalTransform, TransformPlugin};

    use super::*;
    use crate::assets::ban::BanAsset;
    use crate::assets::bms::BmsAsset;
    use crate::assets::efp::draw_order::draw_slots;
    use crate::assets::efp::format::{
        EeSourceData, EfController, EfStaticEmit, EfStoredEffect, EfStoredObject, EffectCommand,
        NodeTimeline, RenderShape,
    };
    use crate::plugins::effects::material::SroEffectMaterial;
    use crate::plugins::effects::spawn::{EffectMaterials, EffectMeshes, EffectQuad};
    use crate::plugins::effects::systems::{fade_effects, run_programs, sample_graphs};
    use crate::plugins::effects::{EffectAdditiveIntensity, EffectLdrAdditive, EffectSoftFade};

    /// An effect that plays in a world of its own.
    pub struct Stage {
        pub app: App,
        pub root: Entity,
    }

    impl Stage {
        /// Plays an effect on and on, now on its first frame.
        pub fn new(effect: EfStoredEffect) -> Self {
            Self::play(effect, ())
        }

        fn once(effect: EfStoredEffect) -> Self {
            Self::play(effect, OneShotEffect)
        }

        fn play(effect: EfStoredEffect, how: impl Bundle) -> Self {
            let mut app = App::new();
            app.add_plugins((
                TaskPoolPlugin::default(),
                AssetPlugin::default(),
                TransformPlugin,
            ))
            .init_asset::<JMXVEFF>()
            .init_asset::<BmsAsset>()
            .init_asset::<BanAsset>()
            .init_asset::<Mesh>()
            .init_asset::<SroEffectMaterial>()
            .init_resource::<EffectQuad>()
            .init_resource::<EffectMeshes>()
            .init_resource::<EffectMaterials>()
            .init_resource::<EffectAdditiveIntensity>()
            .init_resource::<EffectLdrAdditive>()
            .init_resource::<EffectSoftFade>()
            .init_resource::<EffectPlaybackSpeed>()
            .init_resource::<EffectQualityScale>()
            .init_resource::<Time>()
            .add_systems(
                Update,
                (
                    end_effects,
                    instantiate_effects,
                    tick_effect_nodes,
                    run_programs,
                    emit_particles,
                    fade_effects,
                    sample_graphs,
                )
                    .chain(),
            );
            let handle = app.world().resource::<AssetServer>().add(JMXVEFF {
                draw_slots: draw_slots(&effect),
                effect,
                textures: HashMap::new(),
                meshes: HashMap::new(),
                animations: HashMap::new(),
            });
            let effect = (EffectInstance { handle }, EffectPendingInit, how);
            let root = app.world_mut().spawn((effect, Transform::default())).id();
            app.update();
            Self { app, root }
        }

        pub fn wait(&mut self, seconds: f32) {
            let mut time = self.app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(seconds));
            self.app.update();
        }

        fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.wait(1.0 / EFFECT_FPS);
            }
        }

        /// The living particles of a node with their age in frames, the oldest first.
        fn alive(&mut self, node: usize) -> Vec<(u32, Entity)> {
            let world = self.app.world_mut();
            let mut particles = world.query_filtered::<(Entity, &EffectNode), (
                With<EmittedBy>,
                Without<PooledParticle>,
            )>();
            let alive = particles.iter(world).filter(|(_, particle)| {
                particle.node == node && !matches!(particle.lifespan, Lifespan::Retired(_))
            });
            let mut alive: Vec<_> = alive.map(|(entity, of)| (of.step, entity)).collect();
            alive.sort_unstable_by(|a, b| b.cmp(a));
            alive
        }

        fn ages(&mut self, node: usize) -> Vec<u32> {
            self.alive(node).into_iter().map(|(age, _)| age).collect()
        }

        fn only(&mut self, node: usize) -> Entity {
            let alive = self.alive(node);
            assert_eq!(alive.len(), 1);
            alive[0].1
        }

        fn is_at(&self, entity: Entity, place: Vec3) -> bool {
            let of = self.app.world().get::<GlobalTransform>(entity).unwrap();
            of.translation().abs_diff_eq(place, 1.0e-4)
        }
    }

    fn effect<const N: usize>(nodes: [EfStoredObject; N]) -> EfStoredEffect {
        EfStoredEffect {
            nodes: nodes.into(),
            root_scale: 1.0,
            ..Default::default()
        }
    }

    /// The first frame of a source to emit one on, for how many frames, on every how manieth,
    /// and how many can be alive. A particle follows its source and lives for `length` frames.
    fn node(ints: [u32; 4], length: u32, children: &[usize]) -> EfStoredObject {
        let emit = EfStaticEmit {
            ints,
            spawn_rate: 1.0,
        };
        EfStoredObject {
            controllers: vec![EfController::StaticEmit(emit)],
            program_len: length,
            lifetime: Some(at_first(EffectCommand::NormalTimeExtinct)),
            timeline: follows(1),
            children: children.into(),
            ..Default::default()
        }
    }

    fn follows(depth: u8) -> NodeTimeline {
        NodeTimeline {
            pad: vec![0, depth, 0, 0, 0, 0],
            ..Default::default()
        }
    }

    fn at_first(command: EffectCommand) -> EeSourceData {
        EeSourceData {
            command,
            variant: 0,
            mode: 0,
            start: 0.0,
            step: 1.0,
            end: 0.0,
        }
    }

    fn with<const N: usize>(commands: [EffectCommand; N], node: EfStoredObject) -> EfStoredObject {
        EfStoredObject {
            decorations: commands.map(at_first).into(),
            ..node
        }
    }

    #[test]
    fn a_whole_cascade_comes_out_with_its_effect() {
        let one = |children: &[usize]| node([0, 1, 1, 1], 20, children);
        let mut stage = Stage::new(effect([one(&[1]), one(&[2]), one(&[])]));
        assert_eq!([0, 1, 2].map(|node| stage.ages(node)), [[0]; 3]);
        stage.frames(2);
        assert_eq!([0, 1, 2].map(|node| stage.ages(node)), [[2]; 3]);
    }

    /// Every drop of blood pulls a thread of its own behind it.
    #[test]
    fn a_particle_emits_on_the_frames_of_its_own_life() {
        let drops = node([0, 2, 1, 2], 20, &[1]);
        let mut stage = Stage::new(effect([drops, node([0, 3, 1, 9], 20, &[])]));
        stage.frames(4);
        assert_eq!(stage.ages(0), [4, 3]);
        let thread = stage.alive(1);
        assert_eq!(stage.ages(1), [4, 3, 3, 2, 2, 1]);
        let world = stage.app.world();
        let by = thread.iter().map(|&(_, of)| *world.get(of).unwrap());
        assert_eq!(by.collect::<HashSet<EmittedBy>>().len(), 2);
    }

    #[test]
    fn a_node_that_nothing_emits_never_shows() {
        let silent = EfStoredObject {
            controllers: Vec::new(),
            ..node([0, 1, 1, 1], 20, &[])
        };
        let mut stage = Stage::new(effect([node([0, 1, 1, 1], 20, &[1]), silent]));
        stage.frames(2);
        assert!(stage.ages(1).is_empty());
    }

    #[test]
    fn a_death_makes_room_for_the_next() {
        let mut stage = Stage::once(effect([node([0, 100, 1, 1], 4, &[])]));
        let first = stage.only(0);
        stage.frames(3);
        assert_eq!(stage.alive(0), [(3, first)]);
        stage.frames(1);
        assert_eq!(stage.alive(0), [(0, first)]);
    }

    #[test]
    fn the_dead_fly_on_unseen_until_what_they_emitted_is_gone() {
        let drop = with(
            [EffectCommand::SetVelocity(Vec3::X)],
            EfStoredObject {
                render_shape: RenderShape::Plate,
                ..node([0, 100, 1, 1], 2, &[1])
            },
        );
        let mut stage = Stage::once(effect([drop, node([1, 1, 1, 1], 4, &[])]));
        stage.frames(1);
        let (drop, thread) = (stage.only(0), stage.only(1));
        let seen = |stage: &Stage| stage.app.world().get::<EffectInstanced>(drop).is_some();
        assert!(seen(&stage));

        stage.frames(3);
        assert_eq!(stage.ages(0), [0]);
        assert_eq!(stage.ages(1), [3, 1]);
        assert!(!seen(&stage) && stage.is_at(thread, Vec3::X * 4.0));

        stage.frames(2);
        assert!(stage.app.world().get_entity(drop).is_err());
    }

    #[test]
    fn a_particle_follows_the_one_its_depth_names() {
        let along = |x| EffectCommand::SetPosition(Vec3::X * x);
        let turned = EffectCommand::SetRotationMat(Mat4::from_rotation_z(-FRAC_PI_2));
        let one = |children: &[usize]| node([0, 1, 1, 1], 20, children);
        let line = |timeline| {
            Stage::new(effect([
                with([along(1.0), turned.clone()], one(&[1])),
                with([along(2.0)], one(&[2])),
                EfStoredObject {
                    timeline,
                    ..with([along(3.0)], one(&[]))
                },
            ]))
        };
        for (depth, followed) in [(0, None), (1, Some(1)), (2, Some(0)), (3, None), (9, None)] {
            let mut stage = line(follows(depth));
            let last = stage.only(2);
            let followed = followed.map_or(stage.root, |node| stage.only(node));
            let parent = stage.app.world().get::<ChildOf>(last).unwrap().parent();
            assert_eq!(parent, followed, "{depth}");
            assert!(stage.is_at(last, Vec3::new(1.0, 5.0, 0.0)), "{depth}");
        }
        let mut upright = line(NodeTimeline {
            ints: [0, u32::MAX, 0],
            ..follows(0)
        });
        let last = upright.only(2);
        assert!(upright.is_at(last, Vec3::new(4.0, 2.0, 0.0)));
    }

    #[test]
    fn what_an_arrow_leaves_behind_flies_on_as_fast() {
        for (depth, flight) in [(0, Vec3::X), (1, Vec3::ZERO)] {
            let flies = [EffectCommand::SetVelocity(Vec3::X)];
            let spark = EfStoredObject {
                timeline: follows(depth),
                ..node([2, 1, 1, 1], 20, &[])
            };
            let arrow = with(flies, node([0, 1, 1, 1], 20, &[1]));
            let mut stage = Stage::new(effect([arrow, spark]));
            stage.frames(2);
            let spark = stage.only(1);
            let motion = stage.app.world().get::<EffectMotion>(spark).unwrap();
            assert_eq!(motion.velocity, flight);
            assert!(stage.is_at(spark, Vec3::X * 2.0));
            stage.frames(1);
            assert!(stage.is_at(spark, Vec3::X * 3.0));
        }
    }

    #[test]
    fn of_an_effect_that_plays_on_only_the_first_node_starts_over() {
        let nodes = || effect([node([0, 1, 1, 1], 3, &[1]), node([0, 1, 1, 9], 2, &[])]);
        let (mut lasting, mut once) = (Stage::new(nodes()), Stage::once(nodes()));
        lasting.frames(2);
        assert_eq!((lasting.ages(0), lasting.ages(1)), (vec![2], vec![]));
        lasting.frames(1);
        assert_eq!((lasting.ages(0), lasting.ages(1)), (vec![3], vec![0]));
        once.frames(3);
        assert!(once.ages(0).is_empty() && once.ages(1).is_empty());
    }

    #[test]
    fn an_effect_that_ends_plays_out() {
        let sparks = node([0, 1, 1, 1], 10, &[]);
        let mut stage = Stage::new(effect([node([0, 99, 1, 1], 20, &[1]), sparks]));
        stage.frames(45);
        let root = stage.root;
        stage.app.world_mut().entity_mut(root).insert(EndingEffect);
        stage.frames(14);
        assert_eq!((stage.ages(0), stage.ages(1)), (vec![19], vec![]));
        stage.frames(3);
        assert!(stage.ages(0).is_empty() && stage.ages(1).is_empty());
    }

    #[test]
    fn an_effect_comes_into_sight_from_when_it_begins() {
        let half = EffectCommand::SetGraphDiffuse(vec![0x80ff_ffff]);
        let plate = EfStoredObject {
            render_shape: RenderShape::Plate,
            ..with([half], node([0, 1, 1, 1], 20, &[]))
        };
        let mut stage = Stage::play(effect([plate]), EffectFade::into_sight(1.0));
        let particle = stage.only(0);
        let seen = |stage: &mut Stage, seconds| {
            stage.wait(seconds);
            stage.app.world().get::<MeshTag>(particle).unwrap().value
        };
        assert_eq!(seen(&mut stage, 0.0), 0x00ff_ffff);
        assert_eq!(seen(&mut stage, 0.5), 0x40ff_ffff);
        assert_eq!(seen(&mut stage, 1.0), 0x80ff_ffff);
        let root = stage.root;
        let gone = EffectFade::out_of_sight(1.0);
        stage.app.world_mut().entity_mut(root).insert(gone);
        assert_eq!(seen(&mut stage, 0.5), 0x40ff_ffff);
        assert_eq!(seen(&mut stage, 1.0), 0x00ff_ffff);
    }

    #[test]
    fn a_long_frame_swallows_no_particle() {
        let mut stage = Stage::once(effect([node([0, 20, 1, 20], 3, &[])]));
        stage.wait(5.0 / EFFECT_FPS);
        assert_eq!(stage.ages(0), [2, 1, 0]);

        let short = node([0, 1, 1, 1], 2, &[1]);
        let mut stage = Stage::once(effect([short, node([1, 1, 1, 1], 10, &[])]));
        stage.wait(5.0 / EFFECT_FPS);
        assert!(stage.ages(0).is_empty());
        assert_eq!(stage.ages(1), [4]);
        // Nor does one that is already over keep the place of the next.
        let mut stage = Stage::once(effect([node([0, 20, 1, 1], 2, &[])]));
        stage.wait(5.0 / EFFECT_FPS);
        stage.frames(1);
        assert_eq!(stage.ages(0), [0]);
    }

    #[test]
    fn the_scale_of_an_effect_counts_once() {
        let along = EffectCommand::SetPosition(Vec3::X);
        let one = |children: &[usize]| with([along.clone()], node([0, 1, 1, 1], 20, children));
        let mut stage = Stage::new(EfStoredEffect {
            root_scale: 2.0,
            ..effect([one(&[1]), one(&[2]), one(&[])])
        });
        for (node, x) in [(0, 1.0), (1, 3.0), (2, 5.0)] {
            let particle = stage.only(node);
            assert!(stage.is_at(particle, Vec3::X * x), "{node}");
        }
    }

    /// An effect can go in the very frame in which it emits.
    #[test]
    fn a_particle_goes_after_its_effect() {
        let mut stage = Stage::new(effect([node([0, 1, 1, 1], 20, &[])]));
        let (root, world) = (stage.root, stage.app.world_mut());
        world.despawn(root);
        let late = EffectNode {
            handle: Handle::default(),
            node: 0,
            step: 0,
            rest: 0.0,
            due: 0,
            born: 0,
            lifespan: Lifespan::Loop(20),
            root,
        };
        let late = world.spawn(late).id();
        stage.frames(1);
        assert!(stage.app.world().get_entity(late).is_err());
    }
}
