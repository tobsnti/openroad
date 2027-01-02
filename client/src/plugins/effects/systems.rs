use std::f32::consts::PI;

use bevy::asset::{AssetEvent, Assets};
use bevy::ecs::hierarchy::ChildOf;
use bevy::math::{EulerRot, Mat3, Quat, Vec3};
use bevy::mesh::MeshTag;
use bevy::prelude::{
    Children, Commands, DetectChangesMut, Entity, GlobalTransform, Handle, Has, MessageReader,
    Query, Res, Time, Transform, Visibility, With, Without,
};
use rand::Rng;

use crate::assets::ban::BanAsset;
use crate::assets::efp::format::{
    argb_channels, Argb, EeParameter, EfController, EfStoredObject, EffectCommand, ViewMode,
};
use crate::assets::efp::JMXVEFF;
use crate::plugins::camera::{main_world_camera, WorldCameras};
use crate::plugins::effects::components::*;
use crate::plugins::effects::spawn::emit_params;
use crate::plugins::effects::EffectPlaybackSpeed;

/// Rebuilds the spawn-time program caches of live nodes when their effect
/// asset is hot-reloaded — the cached indices would otherwise go stale
/// (they degrade to skips, never panics, but dev edits should show up).
/// Event-driven: zero cost while no asset changes.
pub fn rebuild_program_caches(
    mut events: MessageReader<AssetEvent<JMXVEFF>>,
    effects: Res<Assets<JMXVEFF>>,
    mut nodes: Query<(
        &EffectNode,
        Option<&mut EffectProgramCache>,
        Option<&mut EffectEmitter>,
    )>,
) {
    for event in events.read() {
        let AssetEvent::Modified { id } = event else {
            continue;
        };
        for (node, cache, emitter) in &mut nodes {
            if node.handle.id() != *id {
                continue;
            }
            let Some(effect) = effects.get(*id) else {
                continue;
            };
            let Some(node_data) = effect.effect.nodes.get(node.node) else {
                continue;
            };
            if let Some(mut cache) = cache {
                *cache = EffectProgramCache::build(node_data, effect);
            }
            if let Some(mut emitter) = emitter {
                for group in &mut emitter.groups {
                    let node = effect.effect.nodes.get(group.node);
                    if let Some(params) = node.and_then(emit_params) {
                        group.params = params;
                    }
                }
            }
        }
    }
}

/// Distance-culls effect *simulation*. Beyond the fully-fogged distance an
/// effect cannot be seen, but ambient emitters (torch flames, lamp glows)
/// exist on every effect-mod object out to the terrain *unload* boundary —
/// well past the fog — and their particles would keep emitting, integrating
/// motion and billboarding every frame. Roots past the fog end get
/// [`EffectSimPaused`] stamped on their whole subtree, so the sim systems
/// skip the nodes archetypally at zero per-frame cost, and are hidden; both
/// are undone with hysteresis when the camera comes back into range (the
/// frozen state simply resumes). Still-initializing roots are skipped —
/// their GlobalTransform is not propagated yet, and pausing before the node
/// tree exists would mark an incomplete subtree.
///
/// Inside a dungeon the fog reach is the *current block's* fog far plane
/// (850-1600 in Donwhang vs the overworld's 5760) and effects in
/// portal-hidden blocks pause outright — a dense cave carries a four-digit
/// torch-flame count within the overworld radius, which is exactly the
/// "15 FPS with effects on" playtest finding.
#[allow(clippy::too_many_arguments)]
pub fn cull_effect_simulation(
    mut commands: Commands,
    cameras: WorldCameras,
    view: Res<crate::plugins::map::view_range::ViewRange>,
    active_dungeon: Option<Res<crate::plugins::dungeon::ActiveDungeon>>,
    dofs: Res<Assets<crate::assets::dof::DofAsset>>,
    mut roots: Query<
        (
            Entity,
            &GlobalTransform,
            Has<EffectSimPaused>,
            &mut Visibility,
        ),
        (With<EffectInstance>, Without<EffectPendingInit>),
    >,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    block_visibility: Query<
        &Visibility,
        (
            With<crate::plugins::dungeon::DungeonBlock>,
            Without<EffectInstance>,
        ),
    >,
) {
    use crate::plugins::map::terrain::REGION_SIZE;
    let (pause_dist, resume_dist) = match &active_dungeon {
        Some(active) => {
            let fog = crate::plugins::dungeon::atmosphere::current_fog_far(active, &dofs);
            // Small hysteresis band; the dungeon fog reach is short enough
            // that a fraction of it keeps the boundary from thrashing.
            (fog + 200.0, fog + 50.0)
        }
        None => {
            // The cull distance, by default where the fog turns opaque
            // (`graphics.view`, `ViewRange::live_cull`).
            let pause = view.live_cull;
            // Resume a bit closer (~75% fogged, still virtually invisible) so
            // a camera hovering at the boundary doesn't thrash the markers.
            (pause, pause - REGION_SIZE * 0.25)
        }
    };

    let Some(camera) = main_world_camera(&cameras) else {
        return;
    };
    let camera_pos = camera.translation();

    for (root, global, paused, mut visibility) in &mut roots {
        // An effect inside a portal-hidden block is invisible whatever its
        // distance; its block root's own Visibility is the switch (never the
        // effect's inherited visibility — pausing hides the effect root
        // itself, which must not keep it paused).
        let block_hidden = active_dungeon.is_some()
            && std::iter::once(root)
                .chain(parents.iter_ancestors(root))
                .any(|entity| {
                    block_visibility
                        .get(entity)
                        .is_ok_and(|block| *block == Visibility::Hidden)
                });
        let dist_sq = global.translation().distance_squared(camera_pos);
        if !paused && (block_hidden || dist_sq > pause_dist * pause_dist) {
            *visibility = Visibility::Hidden;
            commands.entity(root).insert(EffectSimPaused);
            for descendant in children.iter_descendants(root) {
                commands.entity(descendant).insert(EffectSimPaused);
            }
        } else if paused && !block_hidden && dist_sq < resume_dist * resume_dist {
            visibility.set_if_neq(Visibility::Inherited);
            commands.entity(root).remove::<EffectSimPaused>();
            for descendant in children.iter_descendants(root) {
                commands.entity(descendant).remove::<EffectSimPaused>();
            }
        } else if paused {
            // The render-debug `render_effects` re-enable sets every wrapper
            // back to Inherited wholesale; keep paused effects hidden.
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Shows the lamp glows flagged "night only" by their model data while the sun
/// is down and hides them by day, on the world clock the sky runs on. Dungeon
/// interiors keep them lit: their lighting never follows the outdoor hour.
///
/// Runs after `cull_effect_simulation` and skips paused effects, so distance
/// culling stays the stronger switch.
pub fn toggle_night_only_effects(
    time_of_day: Res<crate::plugins::environment::TimeOfDay>,
    active_dungeon: Option<Res<crate::plugins::dungeon::ActiveDungeon>>,
    mut effects: Query<&mut Visibility, (With<NightOnlyEffect>, Without<EffectSimPaused>)>,
) {
    let lit =
        active_dungeon.is_some() || crate::plugins::environment::celestial::is_night(time_of_day.t);
    let wanted = if lit {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut effects {
        visibility.set_if_neq(wanted);
    }
}

/// SRO→Bevy handedness fix for authored rotations: every SRO resource
/// renders under the X-mirror placement (`scale.x = -1`, see
/// `MirroredResource`), and a reflection reverses rotation handedness —
/// an authored +90° yaw must visually turn the other way in the mirrored
/// hierarchy to land where the original client puts it (e.g. the Seal
/// aura's `compo` node yaws its BAN sweep onto the blade axis). Conjugating
/// by the mirror negates a quaternion's y/z components.
fn mirror_quat(q: Quat) -> Quat {
    Quat::from_xyzw(q.x, -q.y, -q.z, q.w)
}

/// Axis-angle form of [`mirror_quat`]: same angle, axis y/z negated.
/// (Rotation axes are pseudovectors — they mirror differently from plain
/// displacement vectors, see below.)
///
/// Plain displacement vectors (SetPosition/SetVelocity/Force) are NOT
/// conjugated: node transforms are descendants of the mirrored wrapper, so
/// transform propagation applies the SRO→Bevy X-negation to translations
/// exactly once — pre-negating them here double-mirrored authored
/// asymmetric motion back to the un-mirrored side (pinned by
/// `authored_vectors_mirror_exactly_once_through_the_hierarchy`).
/// Rotations keep the conjugation (BRP-verified on the Seal aura's `compo`
/// +90° yaw and its BAN blade sweep); only `billboard_effect_nodes` takes it
/// back, for the spin of a plate below a mirror.
fn mirror_axis(axis: Vec3) -> Vec3 {
    Vec3::new(axis.x, -axis.y, -axis.z)
}

fn random_in_ellipsoid(semi_axes: Vec3) -> Vec3 {
    let mut rng = rand::rng();
    loop {
        let p = Vec3::new(
            rng.random_range(-1.0..=1.0f32),
            rng.random_range(-1.0..=1.0f32),
            rng.random_range(-1.0..=1.0f32),
        );
        if p.length_squared() <= 1.0 {
            return p * semi_axes.abs();
        }
    }
}

/// Random direction within a cone of `half_angle_deg` around `axis`,
/// matching the original engine (exe RE, case 62/70 of the EasyFX command
/// interpreter): tilt = rand·half_angle about Z, then a uniform-random
/// azimuth spin about Y — uniform in *tilt angle* (biased toward the axis),
/// not area-uniform, and deliberately unclamped (authored 360° wraps).
fn random_in_cone(axis: Vec3, half_angle_deg: f32) -> Vec3 {
    let mut rng = rand::rng();
    let tilt = rng.random_range(0.0..=half_angle_deg.abs().to_radians());
    let phi = rng.random_range(0.0..std::f32::consts::TAU);
    let local = Quat::from_rotation_y(phi) * Quat::from_rotation_z(tilt) * Vec3::Y;
    Quat::from_rotation_arc(Vec3::Y, axis.try_normalize().unwrap_or(Vec3::Y)) * local
}

/// AngleVector1 (exe RE confirmed): x/y = random speed min/max
/// (`x + rand·(y−x)`), z = cone half-angle in degrees.
fn cone_speed(degrees: Vec3) -> f32 {
    degrees.x + rand::rng().random_range(0.0..=1.0f32) * (degrees.y - degrees.x)
}

/// Runs the programs of all particles and moves them on. The command sources
/// were resolved once at spawn into [`EffectProgramCache`] — only the
/// motion-relevant slots are visited, with their windows precomputed,
/// instead of re-walking and re-matching the whole source chain per frame.
pub fn run_programs(
    time: Res<Time>,
    speed: Res<EffectPlaybackSpeed>,
    effects: Res<Assets<JMXVEFF>>,
    bans: Res<Assets<BanAsset>>,
    mut nodes: Query<
        (
            &EffectNode,
            &EffectProgramCache,
            &mut EffectMotion,
            &mut Transform,
            Has<EffectBillboard>,
            Has<EffectVisual>,
        ),
        (Without<PooledParticle>, Without<EffectSimPaused>),
    >,
) {
    let dt = time.delta_secs() * speed.0;
    // Each node only touches its own components and reads shared assets, so
    // the per-node work runs across the compute pool (single-threaded it was
    // ~0.6 ms per frame at a crowded spot, trace of 2026-10-02).
    nodes.par_iter_mut().for_each(
        |(node, cache, mut motion, mut transform, is_billboard, has_visual)| {
            // Inert nodes (no motion commands, no BAN drive, nothing in flight)
            // have nothing to integrate; skipping them also keeps their
            // Transform un-Changed so transform propagation ignores them.
            if cache.motion.is_empty()
                && cache.ban.is_none()
                && motion.velocity == Vec3::ZERO
                && motion.rvel_deg == Vec3::ZERO
                && motion.spin_deg_vel == 0.0
            {
                return;
            }
            let Some(effect) = effects.get(&node.handle) else {
                return;
            };
            let stored = &effect.effect.nodes[node.node];
            let mut place = *transform;
            run_program(node, stored, cache, &mut motion, &mut place, &bans, dt);
            // Billboarded plates get their rotation from the billboard system.
            // Shape spin (SetShapeRot/Vel) is RENDER-ONLY in the original — a
            // separate shape matrix multiplied at draw time (exe ctx+0x130),
            // never part of the frame children/emitted particles inherit — so
            // it only composes for nodes that render geometry themselves.
            if is_billboard {
                place.rotation = transform.rotation;
            } else if has_visual {
                place.rotation *= motion.spin();
            }
            // Motionless nodes must not drag their subtree through propagation.
            transform.set_if_neq(place);
        },
    );
}

/// Executes the program commands of a particle's due steps, then moves it on
/// by `dt` seconds.
///
/// The original compiles one runtime command per occupied 50 ms row and runs
/// each row's list once. Forces add
/// their FULL authored magnitude per scheduled frame with no dt — that
/// per-frame impulse IS the authored unit.
pub fn run_program(
    node: &EffectNode,
    stored: &EfStoredObject,
    cache: &EffectProgramCache,
    motion: &mut EffectMotion,
    place: &mut Transform,
    bans: &Assets<BanAsset>,
    dt: f32,
) {
    use EffectCommand as C;
    if let Some(ban) = &cache.ban {
        apply_ban_controller(ban, node.time(), bans, motion, place);
    }
    for step in node.due_steps() {
        let frame = node.frame(step);
        for slot in &cache.motion {
            if !slot.schedule.contains(frame) {
                continue;
            }
            if let Some(source) = slot.source.resolve(stored) {
                execute(&source.command, motion, place);
            }
        }
    }

    // Keyframed BAN position/rotation paths: the keys are per-frame rows,
    // sampled continuously (lerped) for smooth motion at render rate.
    let frac = node.life_frac();
    for slot in &cache.motion {
        match slot.source.resolve(stored).map(|source| &source.command) {
            Some(C::SetBanPos(keys)) => {
                if let Some(pos) = sample_keyframes(keys, frac, Vec3::lerp) {
                    place.translation = motion.origin + motion.origin_rotation * pos;
                }
            }
            Some(C::SetBanRot(keys)) => {
                if let Some(rotation) = sample_mat_rotation(keys, frac) {
                    motion.base_rotation = mirror_quat(rotation);
                }
            }
            _ => {}
        }
    }

    // Integrate. Authored velocities are units-per-effect-frame (exe RE:
    // `pos += vel` once per 50 ms frame, no dt) — ×EFFECT_FPS converts
    // to per-second so the render-rate integration matches the original
    // trajectory.
    let frames = EFFECT_FPS * dt;
    place.translation += motion.velocity * frames;
    if motion.rvel_deg.length_squared() > f32::EPSILON {
        let rvel = motion.rvel_deg * frames;
        motion.base_rotation *= Quat::from_euler(
            EulerRot::XYZ,
            rvel.x.to_radians(),
            rvel.y.to_radians(),
            rvel.z.to_radians(),
        );
    }
    motion.spin_deg += motion.spin_deg_vel * frames;
    place.rotation = motion.origin_rotation * motion.base_rotation;
}

/// Executes one command of a program on its frame.
fn execute(command: &EffectCommand, motion: &mut EffectMotion, place: &mut Transform) {
    use EffectCommand as C;
    match command {
        C::SetPosition(v) => {
            let origin = motion.origin;
            place.translation = origin + motion.origin_rotation * *v;
        }
        C::SetSpherePos(v) => {
            let offset = motion.origin_rotation * random_in_ellipsoid(*v);
            place.translation = motion.origin + offset;
        }
        C::SetConePos(cone) => {
            // Spawn at a random point in a cone around local +Y —
            // the position sibling of SetConeVel (distance from
            // x/y, spread from the z half-angle).
            let dir = random_in_cone(motion.origin_rotation * Vec3::Y, cone.degrees.z);
            place.translation = motion.origin + dir * cone_speed(cone.degrees);
        }
        C::SetVelocity(v) => {
            motion.velocity = motion.origin_rotation * *v;
        }
        C::SetConeVel(cone) => {
            let dir = random_in_cone(motion.origin_rotation * Vec3::Y, cone.degrees.z);
            motion.velocity = dir * cone_speed(cone.degrees);
        }
        C::SetRotation(rot) => {
            motion.base_rotation = mirror_quat(Quat::from_euler(
                EulerRot::XYZ,
                rot.euler_degrees.x.to_radians(),
                rot.euler_degrees.y.to_radians(),
                rot.euler_degrees.z.to_radians(),
            ));
        }
        C::SetRotationAxis(axis) => {
            let a = axis.axis_angle;
            motion.base_rotation = mirror_quat(Quat::from_axis_angle(
                a.truncate().try_normalize().unwrap_or(Vec3::Y),
                a.w.to_radians(),
            ));
        }
        C::SetRotationMat(mat) => {
            motion.base_rotation = mirror_quat(Quat::from_mat3(&Mat3::from_mat4(*mat)));
        }
        C::SetRVelocity(rot) => {
            // Mirror-conjugated like the quats: rotations about
            // the mirrored X axis keep their sense, Y/Z reverse.
            let e = rot.euler_degrees;
            motion.rvel_deg = Vec3::new(e.x, -e.y, -e.z);
        }
        C::SetRVelocityAxis(axis) => {
            let a = axis.axis_angle;
            motion.spin_axis = mirror_axis(a.truncate());
            motion.spin_deg_vel = a.w;
        }
        C::SetRVelocityMat(mat) => {
            // Matrix form of rotational velocity: decompose to an
            // axis-angle spin (the sibling of SetRVelocityAxis).
            let (axis, angle) = Quat::from_mat3(&Mat3::from_mat4(*mat)).to_axis_angle();
            motion.spin_axis = mirror_axis(axis);
            motion.spin_deg_vel = angle.to_degrees();
        }
        C::SetShapeRot(axis) => {
            motion.spin_axis = mirror_axis(axis.axis_angle.truncate());
            motion.spin_deg = axis.axis_angle.w;
        }
        C::SetShapeRotVel(axis) => {
            motion.spin_axis = mirror_axis(axis.axis_angle.truncate());
            motion.spin_deg_vel = axis.axis_angle.w;
        }
        C::Force(v) => {
            let accel = motion.origin_rotation * *v;
            motion.velocity += accel;
        }
        C::ConeForce(cone) => {
            // Exe RE (case 70): identical cone construction to
            // SetConeVel but *added* to velocity, re-randomized
            // per scheduled frame.
            let dir = random_in_cone(motion.origin_rotation * Vec3::Y, cone.degrees.z);
            motion.velocity += dir * cone_speed(cone.degrees);
        }
        C::Attraction(strength) => {
            let to_origin = motion.origin - place.translation;
            let dir = to_origin.try_normalize().unwrap_or(Vec3::ZERO);
            motion.velocity += dir * *strength;
        }
        // The scale is somewhere on the effect's shared graph, elsewhere on
        // every frame of the window (exe RE, interpreter case 78).
        C::SetGraphRandomScale(_) => {
            motion.size_roll = Some(rand::rng().random());
        }
        // BAN paths are sampled in `run_program`, graphs in `sample_graphs`,
        // emission is in emission.rs.
        _ => {}
    }
}

/// Samples a SetBANRot matrix track, slerping between adjacent keys.
fn sample_mat_rotation(keys: &[bevy::math::Mat4], frac: f32) -> Option<Quat> {
    match keys.len() {
        0 => None,
        1 => Some(Quat::from_mat3(&Mat3::from_mat4(keys[0]))),
        n => {
            let pos = frac.clamp(0.0, 1.0) * (n - 1) as f32;
            let idx = (pos.floor() as usize).min(n - 2);
            let a = Quat::from_mat3(&Mat3::from_mat4(keys[idx]));
            let b = Quat::from_mat3(&Mat3::from_mat4(keys[idx + 1]));
            Some(a.slerp(b, pos - idx as f32))
        }
    }
}

/// Plays the node's BAN controller animation (first referenced .ban, first
/// animated bone) as emitter/node motion. The handle was resolved once at
/// spawn ([`EffectProgramCache::ban`]) — the controller scan and the
/// path-normalize String allocation no longer run per frame.
fn apply_ban_controller(
    ban_handle: &Handle<BanAsset>,
    age: f32,
    bans: &Assets<BanAsset>,
    motion: &mut EffectMotion,
    transform: &mut Transform,
) {
    let Some(ban) = bans.get(ban_handle) else {
        return;
    };
    let Some(bone) = ban.animated_bones.first() else {
        return;
    };
    let n = bone.keyframes.len();
    if n == 0 {
        return;
    }

    let duration = ban.duration.as_secs_f32().max(f32::EPSILON);
    let cyclic = matches!(
        ban.animation_type,
        crate::assets::ban::AnimationType::Cyclic
    );
    let t = if cyclic {
        (age / duration).fract()
    } else {
        (age / duration).clamp(0.0, 1.0)
    };
    let pos = t * (n - 1) as f32;
    let idx = (pos.floor() as usize).min(n.saturating_sub(2));
    let s = pos - idx as f32;
    let (translation, rotation) = if n == 1 {
        bone.keyframes[0]
    } else {
        let (ta, ra) = bone.keyframes[idx];
        let (tb, rb) = bone.keyframes[idx + 1];
        (ta.lerp(tb, s), ra.slerp(rb, s))
    };
    transform.translation = motion.origin + motion.origin_rotation * translation;
    motion.base_rotation = mirror_quat(rotation);
}

/// Scale the RGB channels of a packed `0xAARRGGBB` tint by `factor` (alpha and
/// the falloff shape kept); the per-effect brightness dim.
fn dim_argb_rgb(argb: u32, factor: f32) -> u32 {
    if factor >= 1.0 {
        return argb;
    }
    let chan = |shift: u32| {
        let v = ((argb >> shift) & 0xff) as f32 * factor;
        (v.round().clamp(0.0, 255.0) as u32) << shift
    };
    (argb & 0xff00_0000) | chan(16) | chan(8) | chan(0)
}

/// `argb` with its alpha times `opacity`.
fn see_through(argb: u32, opacity: f32) -> u32 {
    let alpha = (argb >> 24) as f32 * opacity;
    (argb & 0x00ff_ffff) | ((alpha as u32) << 24)
}

fn lerp_u8(a: u8, b: u8, s: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * s)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn lerp_argb(a: Argb, b: Argb, s: f32) -> Argb {
    let (ca, cb) = (argb_channels(a), argb_channels(b));
    let mut out = 0u32;
    for i in 0..4 {
        out = (out << 8) | lerp_u8(ca[i], cb[i], s) as u32;
    }
    out
}

/// (a * b) / 255, rounded — combines two u8 alpha channels.
fn mul_u8(a: u8, b: u8) -> u8 {
    ((a as u32 * b as u32 + 127) / 255) as u8
}

/// Samples an evenly-spaced keyframe array at life fraction `frac`.
fn sample_keyframes<T: Copy>(keys: &[T], frac: f32, lerp: impl Fn(T, T, f32) -> T) -> Option<T> {
    match keys.len() {
        0 => None,
        1 => Some(keys[0]),
        n => {
            let pos = frac.clamp(0.0, 1.0) * (n - 1) as f32;
            let idx = (pos.floor() as usize).min(n - 2);
            Some(lerp(keys[idx], keys[idx + 1], pos - idx as f32))
        }
    }
}

/// Samples the scale graph the node's [`GraphBinding`] resolved to at spawn
/// (priority SetGraphScale program > ScaleGraph controller > global
/// BlendScaleGraph was applied then — they typically carry the same
/// authored graph, so exactly one is sampled).
fn sample_scale(binding: &GraphBinding, node_data: &EfStoredObject, frac: f32) -> Option<Vec3> {
    match binding {
        GraphBinding::None => None,
        GraphBinding::Program(sref) => match sref.resolve(node_data).map(|s| &s.command) {
            Some(EffectCommand::SetGraphScale(keys)) => sample_keyframes(keys, frac, Vec3::lerp),
            _ => None,
        },
        GraphBinding::Controller(i) => match node_data.controllers.get(*i as usize) {
            Some(EfController::ScaleGraph { x, y, z, .. }) => {
                let lerp = |a: f32, b: f32, s: f32| a + (b - a) * s;
                Some(Vec3::new(
                    x.sample(frac, lerp).unwrap_or(1.0),
                    y.sample(frac, lerp).unwrap_or(1.0),
                    z.sample(frac, lerp).unwrap_or(1.0),
                ))
            }
            _ => None,
        },
        GraphBinding::GlobalParam(i) => match node_data.global_params.get(*i as usize) {
            Some((_, EeParameter::BlendScaleGraph(blend))) => blend.sample(frac, Vec3::lerp),
            _ => None,
        },
    }
}

/// Samples the diffuse tint as packed 0xAARRGGBB (sRGB bytes; the shader
/// converts to linear) from the node's spawn-resolved [`GraphBinding`].
fn sample_argb(binding: &GraphBinding, node_data: &EfStoredObject, frac: f32) -> Option<Argb> {
    match binding {
        GraphBinding::None => None,
        GraphBinding::Program(sref) => match sref.resolve(node_data).map(|s| &s.command) {
            Some(EffectCommand::SetGraphDiffuse(keys)) => sample_keyframes(keys, frac, lerp_argb),
            _ => None,
        },
        GraphBinding::Controller(i) => match node_data.controllers.get(*i as usize) {
            Some(EfController::DiffuseGraph { alpha, color }) => {
                let argb = color.sample(frac, lerp_argb);
                let a = alpha.sample(frac, lerp_u8);
                match (argb, a) {
                    (Some(argb), Some(a)) => {
                        let combined = mul_u8((argb >> 24) as u8, a) as u32;
                        Some((argb & 0x00ff_ffff) | (combined << 24))
                    }
                    (Some(argb), None) => Some(argb),
                    (None, Some(a)) => Some(((a as u32) << 24) | 0x00ff_ffff),
                    (None, None) => None,
                }
            }
            _ => None,
        },
        GraphBinding::GlobalParam(i) => match node_data.global_params.get(*i as usize) {
            Some((_, EeParameter::BlendDiffuseGraph(blend))) => blend.sample(frac, lerp_argb),
            _ => None,
        },
    }
}

pub fn fade_effects(time: Res<Time>, mut fades: Query<&mut EffectFade, With<EffectNode>>) {
    for mut fade in &mut fades {
        fade.pass(time.delta());
    }
}

/// Applies the scale/diffuse keyframe graphs and the texture slide to what a
/// node draws. Materials are immutable and shared.
pub fn sample_graphs(
    effects: Res<Assets<JMXVEFF>>,
    mut nodes: Query<
        (
            &EffectNode,
            &EffectProgramCache,
            &EffectMotion,
            &mut EffectVisual,
            &mut MeshTag,
        ),
        (Without<PooledParticle>, Without<EffectSimPaused>),
    >,
    intensities: Query<&EffectIntensity>,
    fades: Query<&EffectFade>,
) {
    // Everything is per node, so it runs across the compute pool:
    // single-threaded this was ~0.4 ms per frame at a crowded spot (trace of
    // 2026-10-02).
    nodes
        .par_iter_mut()
        .for_each(|(node, cache, motion, mut visual, mut tag)| {
            // Nodes without any graph binding (resolved at spawn) sample nothing.
            if cache.scale.is_none() && cache.diffuse.is_none() && cache.uv.is_none() {
                return;
            }
            let Some(effect) = effects.get(&node.handle) else {
                return;
            };
            let node_data = &effect.effect.nodes[node.node];
            let frac = node.life_frac();

            let rolled = motion.size_roll;
            let size = rolled.and_then(|at| sample_scale(&cache.random_scale, node_data, at));
            if let Some(size) = size.or_else(|| sample_scale(&cache.scale, node_data, frac)) {
                visual.size = size;
            }

            // Per-effect brightness dim (rare auras), applied to the tint RGB.
            let intensity = intensities.get(node.root).map_or(1.0, |i| i.0);
            if let Some(argb) = sample_argb(&cache.diffuse, node_data, frac) {
                let opacity = fades.get(node.root).map_or(1.0, EffectFade::opacity);
                let argb = see_through(dim_argb_rgb(argb, intensity), opacity);
                if argb != visual.last_argb {
                    tag.value = argb;
                    visual.last_argb = argb;
                }
            }
            if let Some(uv_source) = &cache.uv {
                let frame = node.frame(node.step);
                if let Some(uv) = sample_texture_slide(uv_source, node_data, frame) {
                    visual.last_uv = uv;
                }
            }
        });
}

/// TextureSlide is a flipbook (exe RE + corpus): `left` = (grid cols, grid
/// rows, cells advanced per effect frame), `frames` = a pre-baked array with
/// one (offset_u, offset_v, scale_u, scale_v) grid cell per effect frame.
/// The original indexes the baked array by the instance's age in frames with
/// no interpolation; past the end the last cell holds. The parameter-only
/// copy (empty `frames`) falls back to the original bake formula:
/// `cell = trunc(age_frames · rate)`, wrapping modulo the grid.
fn sample_texture_slide(
    source: &SourceRef,
    node_data: &EfStoredObject,
    frame: u32,
) -> Option<bevy::math::Vec4> {
    use bevy::math::Vec4;
    let EffectCommand::TextureSlide(slide) = &source.resolve(node_data)?.command else {
        return None;
    };
    let last = slide.frames.len().wrapping_sub(1);
    if let Some(cell) = slide.frames.get((frame as usize).min(last)) {
        let valid_scale = cell.z.abs() > f32::EPSILON && cell.w.abs() > f32::EPSILON;
        let (su, sv) = if valid_scale {
            (cell.z, cell.w)
        } else {
            (1.0, 1.0)
        };
        return Some(Vec4::new(cell.x, cell.y, su, sv));
    }
    let cols = slide.left.x.max(1.0);
    let rows = slide.left.y.max(1.0);
    let cell = (frame as f32 * slide.left.z).trunc().max(0.0) as u32;
    let col = cell % cols as u32;
    let row = (cell / cols as u32) % rows as u32;
    Some(Vec4::new(
        col as f32 / cols,
        row as f32 / rows,
        1.0 / cols,
        1.0 / rows,
    ))
}

/// Orients billboarded plates toward the camera (in PostUpdate, before
/// transform propagation; the camera/parent globals are one frame old, which
/// is imperceptible).
///
/// The parent compensation works on the parent's full affine, not its
/// decomposed rotation: mirrored map-object placements (negative-determinant
/// transforms, see `MirroredResource`) and scaled ancestors make
/// `GlobalTransform::rotation()` decomposition lie, and a reflection
/// surviving into the plate's world orientation tilts it out of the screen
/// plane (mirrored lamps' glow halos went edge-on at pitch/yaw-dependent
/// camera angles). Mapping the camera basis through the inverse affine and
/// re-orthonormalizing keeps the plate screen-parallel under any ancestor
/// transform.
///
/// The original's plate has X to the right, Y up and Z away from the camera: a
/// left-handed frame, which is just what a mirrored parent can give. There the
/// plate shows its back (nothing culls it), and its frame is the authored one,
/// so its spin is, too.
pub fn billboard_effect_nodes(
    cameras: WorldCameras,
    parents: Query<&GlobalTransform>,
    mut plates: Query<
        (
            &mut Transform,
            &GlobalTransform,
            &EffectBillboard,
            &ChildOf,
            Option<&EffectMotion>,
        ),
        (Without<PooledParticle>, Without<EffectSimPaused>),
    >,
) {
    let Some(camera) = main_world_camera(&cameras) else {
        return;
    };

    // Per-plate and independent (each reads the camera and its own parent),
    // so it runs across the compute pool: single-threaded it was ~0.7 ms per
    // frame with ~1,800 plates at a crowded spot (trace of 2026-10-02).
    plates
        .par_iter_mut()
        .for_each(|(mut transform, global, billboard, child_of, motion)| {
            let desired = match billboard.0 {
                // Screen-aligned: quad +Z parallel to the camera view axis.
                ViewMode::Billboard => camera.rotation(),
                // SilkroadDoc JMXVEFF: ViewVBillboard is a "vertical billboard
                // (rotates only around the Y-axis)" — i.e. a cylindrical billboard
                // upright in world space, the same constraint as YBillboard, not a
                // free screen-facing quad.
                ViewMode::VBillboard | ViewMode::YBillboard => {
                    let mut dir = camera.translation() - global.translation();
                    dir.y = 0.0;
                    match dir.try_normalize() {
                        Some(dir) => Quat::from_rotation_arc(Vec3::Z, dir),
                        None => return,
                    }
                }
                ViewMode::None => return,
            };
            let mut spin = motion.map(EffectMotion::spin).unwrap_or(Quat::IDENTITY);

            let parent_linear = parents
                .get(child_of.parent())
                .map(|p| bevy::math::Mat3::from(p.affine().matrix3))
                .unwrap_or(Mat3::IDENTITY);
            let mut facing = desired;
            if parent_linear.determinant() < 0.0 {
                facing *= Quat::from_rotation_y(PI);
                spin = mirror_quat(spin);
            }
            let Some(rotation) = aimed_local_rotation(parent_linear, facing) else {
                return;
            };
            // Exact equality suppresses idle change ticks without an angular tolerance
            // that could discard slow spin or camera motion. All inputs still run.
            let rotation = rotation * spin;
            if transform.rotation != rotation {
                transform.rotation = rotation;
            }
        });
}

/// The local rotation that makes an entity's world Y and Z equal those of `desired`
/// under a parent whose full affine linear part is `parent_linear`: map the
/// desired basis into parent-local space through the inverse affine and
/// rebuild an orthonormal frame from it (propagation applies the parent
/// affine back on top). No rotation undoes a mirror: under one, X points the
/// other way, so that what stands upright still does. Working on the full affine — not the parent's
/// decomposed rotation — is what keeps this correct under the SRO
/// `scale.x = -1` mirror and scaled ancestors (see
/// [`billboard_effect_nodes`]). Returns `None` when a basis axis
/// degenerates; falls back to `desired` for a non-invertible (zero-scale)
/// ancestor.
pub fn aimed_local_rotation(parent_linear: Mat3, desired: Quat) -> Option<Quat> {
    let inverse = parent_linear.inverse();
    if !inverse.is_finite() {
        return Some(desired);
    }
    let z = (inverse * (desired * Vec3::Z)).try_normalize()?;
    let y = (inverse * (desired * Vec3::Y)).try_normalize()?;
    let y = (y - z * y.dot(z)).try_normalize()?;
    Some(Quat::from_mat3(&Mat3::from_cols(y.cross(z), y, z)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::{Camera, Camera3d, ImageRenderTarget, RenderTarget};
    use bevy::ecs::system::RunSystemOnce;
    use bevy::math::Mat4;
    use bevy::prelude::{Image, World};

    use crate::assets::efp::format::AxisVector4;

    /// One world with a clock, a night-only effect and a plain one, both
    /// starting hidden; returns (night-only entity, plain entity).
    fn night_toggle_world(t: f32) -> (World, Entity, Entity) {
        let mut world = World::new();
        world.insert_resource(crate::plugins::environment::TimeOfDay {
            t,
            ..Default::default()
        });
        let lamp = world.spawn((NightOnlyEffect, Visibility::Hidden)).id();
        let plain = world.spawn(Visibility::Hidden).id();
        (world, lamp, plain)
    }

    fn visibility(world: &World, entity: Entity) -> Visibility {
        *world.get::<Visibility>(entity).expect("visibility")
    }

    /// A lamp effect spawned in daylight still has to light up when the night
    /// comes around — the toggle runs on the clock, not on spawn.
    #[test]
    fn night_only_effects_show_at_night() {
        let (mut world, lamp, plain) = night_toggle_world(0.5);
        world
            .run_system_once(toggle_night_only_effects)
            .expect("run");
        assert_eq!(visibility(&world, lamp), Visibility::Hidden);

        world
            .resource_mut::<crate::plugins::environment::TimeOfDay>()
            .t = 0.0;
        world
            .run_system_once(toggle_night_only_effects)
            .expect("run");
        assert_eq!(visibility(&world, lamp), Visibility::Inherited);
        // an effect without the flag is never touched
        assert_eq!(visibility(&world, plain), Visibility::Hidden);
    }

    /// Dungeon interiors have their own lighting; the outdoor hour must not
    /// put their lamps out.
    #[test]
    fn night_only_effects_stay_lit_in_a_dungeon() {
        let (mut world, lamp, _) = night_toggle_world(0.5);
        let root = world.spawn_empty().id();
        world.insert_resource(crate::plugins::dungeon::ActiveDungeon {
            region_id: 1,
            root,
            dof: Default::default(),
            current_block: None,
        });
        world
            .run_system_once(toggle_night_only_effects)
            .expect("run");
        assert_eq!(visibility(&world, lamp), Visibility::Inherited);
    }

    /// Daylight hides them again, and a paused (distance-culled) effect keeps
    /// the culling verdict.
    #[test]
    fn night_only_effects_hide_by_day() {
        let (mut world, lamp, _) = night_toggle_world(0.0);
        world
            .run_system_once(toggle_night_only_effects)
            .expect("run");
        assert_eq!(visibility(&world, lamp), Visibility::Inherited);

        world
            .resource_mut::<crate::plugins::environment::TimeOfDay>()
            .t = 0.5;
        let culled = world
            .spawn((NightOnlyEffect, EffectSimPaused, Visibility::Hidden))
            .id();
        world
            .run_system_once(toggle_night_only_effects)
            .expect("run");
        assert_eq!(visibility(&world, lamp), Visibility::Hidden);
        assert_eq!(visibility(&world, culled), Visibility::Hidden);
    }

    /// Headless pulse probe against REAL authored data (needs the user's
    /// Particles.pk2 under assets/, hence ignored): simulates the Seal-of-Star
    /// aura through the actual tick/emit/program systems at 60 fps and prints
    /// the emitted particles' life-phase distribution plus their aggregate
    /// authored-alpha over time. A steady effect shows uniform phases and a
    /// flat aggregate; a synchronized-respawn bug shows clustered phases and
    /// a sawtooth. Run: cargo test -p client probe_star -- --ignored --nocapture
    #[test]
    #[ignore = "diagnostic; needs real assets/Particles.pk2"]
    fn probe_star_aura_pulse() {
        use crate::plugins::effects::emission::tests::Stage;
        use bevy::asset::io::AssetReader;
        use futures_lite::AsyncReadExt;
        use std::path::PathBuf;

        let archive = bevy_pk2::prelude::Archive::configured(&PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../assets/Particles.pk2"
        )));
        let path = PathBuf::from(
            std::env::var("EFP_PROBE")
                .unwrap_or_else(|_| "system/system_raretype_a_step1.efp".into()),
        );
        let mut reader =
            bevy::tasks::block_on(archive.read(&path)).expect("step1.efp in Particles.pk2");
        let mut data = Vec::new();
        bevy::tasks::block_on(reader.read_to_end(&mut data)).expect("read");
        let parsed = crate::assets::efp::format::parse_efp(&data).expect("parse");

        // Authored ground truth the runtime numbers are compared against:
        // per node the program length, emission params, and every motion
        // command with its schedule window.
        println!(
            "{}: root={} root_scale={} nodes={}",
            path.display(),
            parsed.root,
            parsed.root_scale,
            parsed.nodes.len()
        );
        for (i, n) in parsed.nodes.iter().enumerate() {
            println!(
                "node {i} {:?}: program_len={} children={:?} view={:?} emit={:?}",
                n.name,
                n.program_len,
                n.children,
                n.view_mode,
                n.static_emit()
            );
            for src in n.programs.iter().chain(n.decorations.iter()) {
                use EffectCommand as C;
                if matches!(
                    &src.command,
                    C::SetPosition(_)
                        | C::SetSpherePos(_)
                        | C::SetConePos(_)
                        | C::SetVelocity(_)
                        | C::SetConeVel(_)
                        | C::SetRotation(_)
                        | C::SetRotationAxis(_)
                        | C::SetRVelocity(_)
                        | C::SetRVelocityAxis(_)
                        | C::SetShapeRot(_)
                        | C::SetShapeRotVel(_)
                        | C::Force(_)
                        | C::ConeForce(_)
                        | C::Attraction(_)
                ) {
                    println!(
                        "  {:?} window=[start {} step {} end {}]",
                        src.command, src.start, src.step, src.end
                    );
                }
            }
        }

        let effect = parsed.clone();
        let mut stage = Stage::new(parsed);
        // EFP_ROOT_SCALE emulates the scale of the model that the effect hangs
        // on, for a numeric A/B of how it propagates into spread.
        let wrapper_scale: f32 = std::env::var("EFP_ROOT_SCALE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        let root = stage.root;
        let model = Transform::from_scale(Vec3::splat(wrapper_scale));
        stage.app.world_mut().entity_mut(root).insert(model);

        // Per-node aggregate authored alpha: sample each particle's actual
        // DiffuseGraph alpha curve at its life fraction and sum per node —
        // the steadiness metric (a flat sum = a steady collective glow).
        let node_alpha = |node_idx: usize, frac: f32| -> f32 {
            effect.nodes[node_idx]
                .controllers
                .iter()
                .find_map(|c| match c {
                    EfController::DiffuseGraph { alpha, .. } => {
                        alpha.sample(frac, lerp_u8).map(|a| a as f32 / 255.0)
                    }
                    _ => None,
                })
                .unwrap_or(0.0)
        };

        let dt = 1.0 / 60.0;
        // Warm up past several loop generations (EFP_WARMUP=0 to watch
        // the effect from its very first frame).
        let warmup: usize = std::env::var("EFP_WARMUP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(360);
        for _ in 0..warmup {
            stage.wait(dt);
        }
        // Probe two authored loop periods, only what shows.
        let mut query = stage
            .app
            .world_mut()
            .query_filtered::<(Entity, &EffectNode), (Without<PooledParticle>, With<EffectVisual>)>(
            );
        // World positions are composed by walking ChildOf up to the probe
        // root. Any ancestor on
        // the way carrying a non-unit scale (other than the wrapper and the
        // particle's own billboard scale) multiplies authored offsets into
        // the cloud spread — recorded and reported at the end.
        let mut scaled_ancestors: std::collections::BTreeMap<Entity, (String, Vec3)> =
            Default::default();
        for i in 0..180 {
            stage.wait(dt);
            let world = stage.app.world();
            // (node, life fraction, world position) per visible particle.
            let mut samples: Vec<(usize, f32, Vec3)> = Vec::new();
            for (entity, node) in query.iter(world) {
                let mut chain = vec![entity];
                let mut e = entity;
                while let Some(p) = world.get::<ChildOf>(e) {
                    e = p.0;
                    chain.push(e);
                }
                let mut tf = Transform::IDENTITY;
                for &ent in chain.iter().rev() {
                    if let Some(t) = world.get::<Transform>(ent) {
                        tf = tf.mul_transform(*t);
                        if ent != root && ent != entity && (t.scale - Vec3::ONE).length() > 1e-3 {
                            let name = world
                                .get::<bevy::prelude::Name>(ent)
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            scaled_ancestors.insert(ent, (name, t.scale));
                        }
                    }
                }
                samples.push((node.node, node.life_frac(), tf.translation));
            }
            samples.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            // (node, count, aggregate authored alpha, radial distances).
            let mut agg: Vec<(usize, u32, f32, Vec<f32>)> = Vec::new();
            for &(n, f, pos) in &samples {
                let a = node_alpha(n, f);
                let r = pos.length();
                match agg.last_mut() {
                    Some((idx, count, sum, radii)) if *idx == n => {
                        *count += 1;
                        *sum += a;
                        radii.push(r);
                    }
                    _ => agg.push((n, 1, a, vec![r])),
                }
            }
            let summary: Vec<String> = agg
                .iter()
                .map(|(n, c, s, radii)| {
                    let mut r = radii.clone();
                    r.sort_by(f32::total_cmp);
                    format!(
                        "n{n}:{c}x a={s:.3} r={:.2}/{:.2}/{:.2}",
                        r[0],
                        r[r.len() / 2],
                        r[r.len() - 1]
                    )
                })
                .collect();
            println!(
                "t={:5.2}s {}",
                (warmup + i) as f32 / 60.0,
                summary.join("  ")
            );
        }
        if scaled_ancestors.is_empty() {
            println!("no non-unit ancestor scales (beyond the wrapper) on any particle path");
        } else {
            println!("non-unit ancestor scales on particle paths (spread multipliers):");
            for (ent, (name, scale)) in &scaled_ancestors {
                println!("  {ent:?} {name:?} scale={scale:?}");
            }
        }
    }

    #[test]
    fn billboards_skip_idle_writes_but_follow_changed_inputs() {
        use bevy::prelude::DetectChanges;
        let mut world = World::new();
        let camera = world
            .spawn((
                Camera3d::default(),
                Camera::default(),
                RenderTarget::default(),
                GlobalTransform::from(
                    Transform::from_xyz(5.0, 4.0, 8.0).with_rotation(Quat::from_rotation_x(0.4)),
                ),
            ))
            .id();
        let parent = world.spawn(GlobalTransform::IDENTITY).id();
        let plate = world
            .spawn((
                Transform::IDENTITY,
                GlobalTransform::IDENTITY,
                EffectBillboard(ViewMode::Billboard),
                EffectMotion::default(),
                ChildOf(parent),
            ))
            .id();
        world.run_system_once(billboard_effect_nodes).unwrap();
        for input in 0..7 {
            world.clear_trackers();
            world.run_system_once(billboard_effect_nodes).unwrap();
            assert!(
                !world
                    .entity(plate)
                    .get_ref::<Transform>()
                    .unwrap()
                    .is_changed(),
                "stationary pass after input {input} wrote a transform"
            );
            match input {
                0 => {
                    world.entity_mut(camera).insert(GlobalTransform::from(
                        Transform::from_xyz(5.0, 4.0, 8.0)
                            .with_rotation(Quat::from_rotation_y(0.7)),
                    ));
                }
                1 => {
                    world.entity_mut(parent).insert(GlobalTransform::from(
                        Transform::from_scale(Vec3::new(-2.0, 3.0, 0.5))
                            .with_rotation(Quat::from_rotation_x(0.3)),
                    ));
                }
                2 => {
                    world.get_mut::<EffectMotion>(plate).unwrap().spin_deg = 20.0;
                }
                3 => {
                    world.get_mut::<EffectBillboard>(plate).unwrap().0 = ViewMode::YBillboard;
                }
                4 => {
                    world
                        .entity_mut(plate)
                        .insert(GlobalTransform::from_translation(Vec3::X * 3.0));
                }
                5 => {
                    let other = world
                        .spawn(GlobalTransform::from(Transform::from_rotation(
                            Quat::from_rotation_z(0.5),
                        )))
                        .id();
                    world.entity_mut(plate).insert(ChildOf(other));
                }
                _ => {
                    world.get_mut::<Camera>(camera).unwrap().is_active = false;
                    world.spawn((
                        Camera3d::default(),
                        Camera::default(),
                        RenderTarget::default(),
                        GlobalTransform::from_translation(Vec3::new(-10.0, 2.0, 3.0)),
                    ));
                }
            }
            world.run_system_once(billboard_effect_nodes).unwrap();
            assert!(
                world
                    .entity(plate)
                    .get_ref::<Transform>()
                    .unwrap()
                    .is_changed(),
                "input {input} did not update the billboard"
            );
        }
        world.entity_mut(plate).insert(EffectSimPaused);
        world.get_mut::<EffectMotion>(plate).unwrap().spin_deg = 45.0;
        world.clear_trackers();
        world.run_system_once(billboard_effect_nodes).unwrap();
        assert!(!world
            .entity(plate)
            .get_ref::<Transform>()
            .unwrap()
            .is_changed());
        world.entity_mut(plate).remove::<EffectSimPaused>();
        world.run_system_once(billboard_effect_nodes).unwrap();
        assert!(world
            .entity(plate)
            .get_ref::<Transform>()
            .unwrap()
            .is_changed());
    }

    /// Headless check of the billboard math: a plate under a rotated parent
    /// must end up screen-aligned with the ACTIVE WINDOW camera, ignoring
    /// offscreen RTT cameras (HUD portrait/paper-doll) and inactive ones.
    #[test]
    fn billboards_align_with_the_active_window_camera() {
        let mut world = World::new();

        // decoy 1: active offscreen RTT camera (the HUD portrait), facing +X
        let rtt_rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        world.spawn((
            Camera3d::default(),
            Camera::default(),
            RenderTarget::Image(ImageRenderTarget::from(
                bevy::asset::Handle::<Image>::default(),
            )),
            GlobalTransform::from(Transform::from_rotation(rtt_rotation)),
        ));
        // decoy 2: inactive window camera (the parked flycam)
        world.spawn((
            Camera3d::default(),
            Camera {
                is_active: false,
                ..Default::default()
            },
            RenderTarget::default(),
            GlobalTransform::from(Transform::from_rotation(Quat::from_rotation_x(1.0))),
        ));
        // the real main camera, at an arbitrary orbit rotation
        let camera_rotation = Quat::from_euler(EulerRot::YXZ, 2.1, -0.4, 0.0);
        world.spawn((
            Camera3d::default(),
            Camera::default(),
            RenderTarget::default(),
            GlobalTransform::from(Transform::from_rotation(camera_rotation)),
        ));

        // lamp wrapper rotated like a placed map object
        let parent_rotation = Quat::from_rotation_y(0.83);
        let parent = world
            .spawn(GlobalTransform::from(Transform::from_rotation(
                parent_rotation,
            )))
            .id();
        let plate = world
            .spawn((
                Transform::IDENTITY,
                GlobalTransform::IDENTITY,
                EffectBillboard(ViewMode::Billboard),
                ChildOf(parent),
            ))
            .id();

        world
            .run_system_once(billboard_effect_nodes)
            .expect("system runs");

        // what transform propagation will produce as the plate's global
        // rotation: parent global * local
        let local = world.get::<Transform>(plate).unwrap().rotation;
        let global = parent_rotation * local;
        assert!(
            global.angle_between(camera_rotation) < 1e-4,
            "plate should be screen-aligned with the main camera, got {global:?} vs {camera_rotation:?}"
        );
        assert!(
            global.angle_between(rtt_rotation) > 0.5,
            "plate must not track the RTT camera"
        );
    }

    /// A plate under a MIRRORED map-object placement (negative-determinant
    /// parent, `MirroredResource`) shows its picture as authored: parallel to
    /// the screen, X to the right, Y up, and an authored quarter turn about Z
    /// takes its right side up, which is counterclockwise.
    #[test]
    fn billboards_show_their_picture_as_authored_under_mirrored_parents() {
        let mut world = World::new();

        let camera_rotation = Quat::from_euler(EulerRot::YXZ, 2.1, -0.5, 0.0);
        world.spawn((
            Camera3d::default(),
            Camera::default(),
            RenderTarget::default(),
            GlobalTransform::from(Transform::from_rotation(camera_rotation)),
        ));

        // mirrored placement like the live lamp: x=(0,0,1) y=(0,1,0) z=(1,0,0)
        let parent_matrix = Mat3::from_cols(Vec3::Z, Vec3::Y, Vec3::X);
        assert!(parent_matrix.determinant() < 0.0);
        let parent = world
            .spawn(GlobalTransform::from(bevy::math::Affine3A::from_mat3(
                parent_matrix,
            )))
            .id();
        let plate = world
            .spawn((
                Transform::IDENTITY,
                GlobalTransform::IDENTITY,
                EffectBillboard(ViewMode::Billboard),
                EffectMotion::default(),
                ChildOf(parent),
            ))
            .id();

        // what propagation produces: parent affine * local rotation
        let mut shown = |degrees: f32| {
            let mut motion = world.get_mut::<EffectMotion>(plate).unwrap();
            let turn = EffectCommand::SetShapeRot(AxisVector4 {
                axis_angle: Vec3::Z.extend(degrees),
                matrix: Mat4::IDENTITY,
            });
            execute(&turn, &mut motion, &mut Transform::IDENTITY);
            world
                .run_system_once(billboard_effect_nodes)
                .expect("system runs");
            let local = world.get::<Transform>(plate).unwrap().rotation;
            parent_matrix * Mat3::from_quat(local)
        };
        let right = camera_rotation * Vec3::X;
        let up = camera_rotation * Vec3::Y;
        let away = camera_rotation * Vec3::NEG_Z;
        for (degrees, x, y) in [(0.0, right, up), (90.0, up, -right)] {
            let wanted = Mat3::from_cols(x, y, away);
            let shown = shown(degrees);
            assert!(
                shown.abs_diff_eq(wanted, 1e-5),
                "{degrees}: {shown} instead of {wanted}"
            );
        }
    }

    /// `aimed_local_rotation` must recompose the desired world Y and Z through
    /// any parent affine — including the SRO character mirror, whose negative
    /// determinant makes decomposed-rotation approaches lie.
    #[test]
    fn aimed_local_rotation_recomposes_desired_basis() {
        let desired = Quat::from_rotation_y(1.2);
        for parent in [
            Mat3::IDENTITY,
            Mat3::from_quat(Quat::from_euler(EulerRot::XYZ, 0.4, 1.0, -0.3)),
            // a mirrored (scale.x = -1) rotated ancestor like the character wrapper
            Mat3::from_quat(Quat::from_rotation_y(0.7))
                * Mat3::from_diagonal(Vec3::new(-1.0, 1.0, 1.0)),
        ] {
            let local = aimed_local_rotation(parent, desired).unwrap();
            let world = parent * Mat3::from_quat(local);
            // +Z and +Y land exactly on the desired axes (the mirrored parent
            // turns X around)
            assert!(
                world
                    .z_axis
                    .normalize()
                    .abs_diff_eq(desired * Vec3::Z, 1e-5),
                "{:?}",
                world.z_axis
            );
            assert!(
                world
                    .y_axis
                    .normalize()
                    .abs_diff_eq(desired * Vec3::Y, 1e-5),
                "{:?}",
                world.y_axis
            );
        }
    }

    /// Every SRO resource renders under a single X-mirror wrapper
    /// (`scale.x = -1`, `MirroredResource`) and effect nodes are its
    /// descendants, so authored displacement vectors receive the SRO→Bevy
    /// reflection ONCE through transform propagation. `run_programs` must
    /// apply them raw in local space: the Seal smoke's authored
    /// `Force(-0.14,0,0)` must come out at world +X (out along the blade),
    /// not double-mirrored back behind the wielder.
    #[test]
    fn authored_vectors_mirror_exactly_once_through_the_hierarchy() {
        use crate::assets::efp::format::{EeSourceData, EfStoredEffect, EfStoredObject};
        use bevy::prelude::Time;

        let authored_pos = Vec3::new(1.5, 0.25, -0.5);
        let authored_force = Vec3::new(-0.14, 0.0, 0.0);

        let mut node = EfStoredObject::default();
        node.program_len = 20;
        for command in [
            EffectCommand::SetPosition(authored_pos),
            EffectCommand::Force(authored_force),
        ] {
            node.decorations.push(EeSourceData {
                command,
                variant: 0,
                mode: 0,
                start: 0.0,
                step: 1.0,
                end: 1000.0,
            });
        }
        let cache = EffectProgramCache::build(
            &node,
            &JMXVEFF {
                effect: EfStoredEffect::default(),
                draw_slots: Vec::new(),
                textures: Default::default(),
                meshes: Default::default(),
                animations: Default::default(),
            },
        );
        let asset = JMXVEFF {
            effect: EfStoredEffect {
                nodes: vec![node],
                root: 0,
                root_scale: 1.0,
                ..Default::default()
            },
            draw_slots: Vec::new(),
            textures: Default::default(),
            meshes: Default::default(),
            animations: Default::default(),
        };

        let mut world = World::new();
        world.init_resource::<Assets<JMXVEFF>>();
        world.init_resource::<Assets<crate::assets::ban::BanAsset>>();
        world.init_resource::<crate::plugins::effects::EffectPlaybackSpeed>();
        world.insert_resource(Time::<()>::default());
        let handle = world.resource_mut::<Assets<JMXVEFF>>().add(asset);

        // the mirrored resource wrapper every SRO object renders under
        let wrapper = world
            .spawn(GlobalTransform::from(Transform::from_scale(Vec3::new(
                -1.0, 1.0, 1.0,
            ))))
            .id();
        let instance = world
            .spawn((
                EffectNode {
                    handle,
                    node: 0,
                    // frame 0: each command executes exactly once
                    step: 0,
                    rest: 0.0,
                    due: 1,
                    born: 0,
                    lifespan: Lifespan::Once(20),
                    root: wrapper,
                },
                cache,
                EffectMotion::default(),
                Transform::IDENTITY,
                GlobalTransform::IDENTITY,
                ChildOf(wrapper),
            ))
            .id();

        world.run_system_once(run_programs).expect("system runs");

        let wrapper_global = *world.get::<GlobalTransform>(wrapper).unwrap();
        let local_pos = world.get::<Transform>(instance).unwrap().translation;
        let world_pos = wrapper_global.transform_point(local_pos);
        let expected_pos = Vec3::new(-authored_pos.x, authored_pos.y, authored_pos.z);
        assert!(
            (world_pos - expected_pos).length() < 1e-5,
            "SetPosition must be mirrored exactly once (by the hierarchy): \
             world {world_pos:?}, expected {expected_pos:?}"
        );

        let velocity = world.get::<EffectMotion>(instance).unwrap().velocity;
        let world_vel = wrapper_global.affine().transform_vector3(velocity);
        let expected_vel = Vec3::new(-authored_force.x, authored_force.y, authored_force.z);
        assert!(
            (world_vel - expected_vel).length() < 1e-5,
            "Force must be mirrored exactly once (by the hierarchy): \
             world {world_vel:?}, expected {expected_vel:?}"
        );
    }

    fn slide_node(left: Vec3, frames: Vec<bevy::math::Vec4>) -> EfStoredObject {
        use crate::assets::efp::format::EeSourceData;
        let mut node = EfStoredObject::default();
        node.decorations.push(EeSourceData {
            command: EffectCommand::TextureSlide(crate::assets::efp::format::FrameTextureSlide {
                left,
                frames,
            }),
            variant: 0,
            mode: 0,
            start: 0.0,
            step: 1.0,
            end: 1000.0,
        });
        node
    }

    /// The baked flipbook array is indexed by age in effect frames — exact
    /// cells, no interpolation, last cell holds past the end.
    #[test]
    fn texture_slide_steps_through_baked_cells() {
        use bevy::math::Vec4;
        let cells = vec![
            Vec4::new(0.0, 0.0, 0.25, 0.25),
            Vec4::new(0.25, 0.0, 0.25, 0.25),
            Vec4::new(0.5, 0.0, 0.25, 0.25),
        ];
        let node = slide_node(Vec3::new(4.0, 4.0, 1.0), cells);
        let source = SourceRef::Decoration(0);

        let at = |frame| sample_texture_slide(&source, &node, frame).unwrap();
        assert_eq!(at(0), Vec4::new(0.0, 0.0, 0.25, 0.25));
        assert_eq!(at(1), Vec4::new(0.25, 0.0, 0.25, 0.25));
        // past the end the last cell holds
        assert_eq!(at(2000), Vec4::new(0.5, 0.0, 0.25, 0.25));
    }

    /// The parameter-only copy derives cells with the original bake formula:
    /// cell = trunc(age_frames * rate), wrapping modulo the grid.
    #[test]
    fn texture_slide_derives_cells_from_grid_params() {
        let node = slide_node(Vec3::new(3.0, 2.0, 0.5), Vec::new());
        let source = SourceRef::Decoration(0);
        let at = |frame| sample_texture_slide(&source, &node, frame).unwrap();

        let third = 1.0 / 3.0;
        // rate 0.5: two frames per cell
        assert_eq!(at(0), bevy::math::Vec4::new(0.0, 0.0, third, 0.5));
        assert_eq!(at(2), bevy::math::Vec4::new(third, 0.0, third, 0.5));
        // cell 3 wraps to the second row of the 3x2 grid
        assert_eq!(at(6), bevy::math::Vec4::new(0.0, 0.5, third, 0.5));
        // cell 6 wraps around the whole grid
        assert_eq!(at(12), bevy::math::Vec4::new(0.0, 0.0, third, 0.5));
    }

    /// Cone sampling (exe semantics): every direction stays within the
    /// half-angle of the axis, speed is x + rand*(y-x).
    #[test]
    fn cone_directions_stay_within_the_half_angle() {
        for _ in 0..200 {
            let dir = random_in_cone(Vec3::Y, 30.0);
            assert!((dir.length() - 1.0).abs() < 1e-4);
            assert!(dir.angle_between(Vec3::Y).to_degrees() <= 30.0 + 1e-3);
        }
        for _ in 0..200 {
            let speed = cone_speed(Vec3::new(0.2, 0.6, 45.0));
            assert!((0.2..=0.6).contains(&speed), "speed {speed} out of range");
        }
        // degenerate (0,0,z) cones are authored: speed must be 0, not 1
        assert_eq!(cone_speed(Vec3::new(0.0, 0.0, 360.0)), 0.0);
    }
}
