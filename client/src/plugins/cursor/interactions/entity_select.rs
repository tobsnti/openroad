//! Hover & click-to-select for in-world entities (players, NPCs, monsters).
//!
//! Idea: reuse `bevy_picking` mesh raycasting (the app-wide marker-only backend,
//! `cursor::pickable_mesh_picking`) the same way the character-select scene does — tag the
//! streamed leaf meshes `Pickable`, put `MeshPickingCamera` on the game camera,
//! and give each `RemoteEntity` root a `Hovered` component that picking bubbles
//! hover state up to. From there:
//!  - [`update_hover_target`] resolves which root is hovered (the fallen only
//!    while Shift is held), writing [`HoveredEntity`];
//!  - [`update_selection`] promotes a left-click into the persistent
//!    [`SelectedEntity`];
//!  - [`apply_highlights`] drives a subtle fresnel rim and a glow on the union
//!    of the two, cloning materials (never mutating the shared handles,
//!    which are loaded by asset path). The nameplate underline lives in the HUD
//!    and reads the same two resources.

use std::collections::HashMap;

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use packets::agent::prelude::SelectEntityRequest;

use crate::assets::bmt::material::glow;
use crate::assets::bmt::rim::{rim_settings, RimExtension, SroRimMaterial};
use crate::assets::bmt::sheen::SroSheenMaterial;
use crate::core::keys::{FixedKey, FixedKeys};
use crate::net::out::NetOut;
use crate::plugins::camera::PlayerCamera;
use crate::plugins::combat::{AttackOrder, Dying, Fallen, PickupOrder};
use crate::plugins::config::selection::{HighlightColors, SelectionDecalColors};
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::{interacts_as_character, CosEntity, RiderOf};
use crate::plugins::foes::Foes;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::nav::decal::{decal_mesh, NavMeshDecal, FOLLOW_EPSILON};
use crate::plugins::net::entities::{NetworkId, RemoteEntity};
use crate::plugins::net::stall::StallOwner;
use crate::plugins::player::Player;
use crate::plugins::unseen::{hide_grab_pets, Unseen};
use crate::scenes::SceneState;

// --- Selection state --------------------------------------------------------

/// The entity the cursor is currently over (the fallen only while Shift is held);
/// transient, recomputed every frame. Cleared when nothing valid is hovered.
#[derive(Resource, Default)]
pub struct HoveredEntity(pub Option<Entity>);

/// The persistent click-selected target — the entity later interactions
/// (attack, talk, trade) act on. Set on left-click of a hovered entity, cleared
/// by clicking empty ground. The player's own character is one too, taken on its
/// panel or by key: only a skill that helps does something with it.
#[derive(Resource, Default)]
pub struct SelectedEntity(pub Option<Entity>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum HighlightKind {
    Hover,
    Selected,
}

/// The `StandardMaterial` a highlighted mesh had before it was swapped for a
/// rim clone; restored when the highlight ends.
#[derive(Component)]
struct OriginalStandardMaterial(Handle<StandardMaterial>);

/// The `SroSheenMaterial` a highlighted mesh had before its glowing clone;
/// restored when the highlight ends.
#[derive(Component)]
struct OriginalSheenMaterial(Handle<SroSheenMaterial>);

/// The `SroRimMaterial` a highlighted mesh had before its boosted clone —
/// character meshes carry the subtle always-on rim by default
/// (`graphics.rim`), so highlighting them is a rim-parameter override, not a
/// material-type swap. Restored when the highlight ends.
#[derive(Component)]
struct OriginalRimMaterial(Handle<SroRimMaterial>);

// --- Plugin -----------------------------------------------------------------

pub struct EntitySelectionPlugin;

impl Plugin for EntitySelectionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<crate::plugins::config::selection::HighlightColors>()
            .init_resource::<crate::plugins::config::selection::SelectionDecalColors>()
            .add_systems(
                PreUpdate,
                apply_selection_colors.run_if(crate::plugins::settings::live::config_changed),
            )
            .init_resource::<HoveredEntity>()
            .init_resource::<SelectedEntity>()
            // MaterialPlugin::<SroRimMaterial> is registered in main.rs: the
            // rim material doubles as the always-on character rim, needed
            // before any selection happens
            // also active in the offline Skills scene (selecting the training
            // dummy; send_select_request no-ops without a connection)
            .add_systems(OnEnter(SceneState::GameWorld), spawn_selection_decal)
            .add_systems(OnExit(SceneState::GameWorld), cleanup_selection_decal)
            .add_systems(OnEnter(SceneState::Skills), spawn_selection_decal)
            .add_systems(OnExit(SceneState::Skills), cleanup_selection_decal)
            .add_systems(
                Update,
                (
                    enable_entity_picking_camera,
                    hide_grab_pets,
                    tag_hoverable_entities,
                    maintain_hit_proxies,
                    untarget_entities,
                    update_hover_target,
                    // No world select/attack/pickup while the local player is
                    // dead (#142 input lock) or at a stall: it would walk there,
                    // and the server answers no step from a stall.
                    update_selection
                        .run_if(not(crate::plugins::hud::death::player_is_dead))
                        .run_if(not(crate::plugins::hud::stall::model::is_at_a_stall)),
                    clear_dangling_selection,
                    apply_highlights,
                    update_selection_decal,
                    send_select_request,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld).or_else(in_state(SceneState::Skills))),
            );
    }
}

// --- Systems ----------------------------------------------------------------

/// The mesh raycast backend runs with `require_markers`, so the game camera
/// must opt in to mesh picking explicitly (mirrors char-select).
fn enable_entity_picking_camera(
    cam_query: Query<Entity, (With<PlayerCamera>, Without<MeshPickingCamera>)>,
    mut commands: Commands,
) {
    for entity in cam_query.iter() {
        commands.entity(entity).insert(MeshPickingCamera);
    }
}

/// The roots a click can mean.
type Targetable = (With<RemoteEntity>, Without<Dying>, Without<Unseen>);

/// Give every hoverable root a `Hovered` component and make its descendant
/// meshes pickable (`RayCastBackfaces` because SRO models render mirrored, so
/// face winding is unreliable for backface culling). Ground items are hoverable
/// too (hover shows their name, click picks them up).
///
/// Remote entity meshes stream in asynchronously — body first, then equipment —
/// so this has to keep catching up after the root exists. It used to do that by
/// re-walking every remote entity's whole subtree every frame, which is where
/// the cost was: a character rig is a few hundred entities (bones, mesh groups,
/// attachments), so a normal town population meant tens of thousands of
/// hierarchy hops per frame to discover, almost always, nothing.
///
/// The two events that can actually create work are enumerated instead:
///
/// * a **root appears** — walk its subtree once, on the frame it first lacks
///   `Hovered`. Inserting `Hovered` is what takes it out of that query, so the
///   walk happens exactly once per root.
/// * a **mesh appears** — walk *up* from the meshes added this frame to see
///   whether they sit under a hoverable root. That is a handful of entities per
///   frame times a shallow ancestor chain, whichever part of the world they
///   belong to.
///
/// The invariant that makes the second half sufficient: a root whose meshes lose
/// their `Pickable` loses its `Hovered` with them. `untarget_entities` strips both
/// when an entity starts dying or goes [`Unseen`], so one that is seen again comes
/// as a root without `Hovered`, through the first case.
fn tag_hoverable_entities(
    new_roots: Query<Entity, (Targetable, Without<Hovered>)>,
    new_meshes: Query<Entity, (Added<Mesh3d>, Without<Pickable>)>,
    hoverable: Query<(), Targetable>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    untagged: Query<(), (With<Mesh3d>, Without<Pickable>)>,
    mut commands: Commands,
) {
    for root in new_roots.iter() {
        commands.entity(root).insert(Hovered::default());
        for entity in children.iter_descendants(root) {
            if untagged.contains(entity) {
                commands
                    .entity(entity)
                    .insert((Pickable::default(), RayCastBackfaces));
            }
        }
    }
    for mesh in new_meshes.iter() {
        if parents
            .iter_ancestors(mesh)
            .any(|ancestor| hoverable.contains(ancestor))
        {
            commands
                .entity(mesh)
                .insert((Pickable::default(), RayCastBackfaces));
        }
    }
}

/// On the root: how many descendant AABBs the current click proxy was built
/// from — rebuilt when more meshes stream in (body, then equipment).
#[derive(Component)]
struct HitProxy {
    sources: usize,
}

/// Marker on the invisible click-volume child itself. `pub(crate)` so
/// meshless interactables (teleport gates) can attach their own volume —
/// `maintain_hit_proxies` skips those roots (no mesh AABB sources) and the
/// marker keeps the manual volume out of the source count.
#[derive(Component)]
pub(crate) struct HitProxyVolume;

/// Padding factor on the merged model AABB — vanilla's click cylinders are
/// noticeably generous.
pub(crate) const HIT_PROXY_PADDING: f32 = 1.15;
/// Minimum proxy extent per axis for characters (players/NPCs/monsters), so a
/// bind-pose silhouette or a thin model stays comfortably clickable.
pub(crate) const HIT_PROXY_MIN_EXTENT: f32 = 8.0;
/// Minimum proxy extent for ground items — a small drop (coin pile) has a real,
/// small mesh AABB, so the box should hug it rather than balloon to the
/// character floor. Just a small floor so a flat pile keeps some height.
const HIT_PROXY_MIN_EXTENT_ITEM: f32 = 2.5;

/// Give every remote entity an invisible, generously-sized click volume.
///
/// Mesh picking raycasts actual triangles, and for skinned characters those
/// are the *bind pose* — a narrow silhouette that drifts from the animated
/// model on screen. Like the original client (which clicks against collision
/// cylinders), we spawn a hidden cuboid child sized from the union of the
/// spawned meshes' AABBs (`cursor::pickable_mesh_picking` tests hidden
/// meshes, so the volumes are raycastable). Hover events bubble up the hierarchy
/// to the root's `Hovered` exactly like mesh hits do.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn maintain_hit_proxies(
    roots: Query<(&GlobalTransform, &RemoteEntity, Option<&HitProxy>), Targetable>,
    // A root with no proxy yet, and every root above an AABB that appeared
    // since this system last ran. Together these are the only ways the merged
    // bounds can become stale — see the note on the walk below.
    unproxied: Query<Entity, (Targetable, Without<HitProxy>)>,
    new_aabbs: Query<Entity, (Added<Aabb>, Without<HitProxyVolume>)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    volumes: Query<(), With<HitProxyVolume>>,
    aabbs: Query<(&Aabb, &GlobalTransform)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut unit_cube: Local<Option<Handle<Mesh>>>,
    mut commands: Commands,
) {
    let unit_cube = unit_cube
        .get_or_insert_with(|| meshes.add(Cuboid::new(1.0, 1.0, 1.0)))
        .clone();

    // This used to walk every remote entity's subtree every frame purely to
    // `.count()` the contributing AABBs and compare that against the last
    // build — the same tens of thousands of hierarchy hops per frame that
    // `tag_hoverable_entities` above was paying, for a number that changes only
    // while a rig is still streaming. Enumerate the roots that can have gone
    // stale instead; the count then falls out of the merge walk that a rebuild
    // has to do anyway, so a rebuilding root walks its subtree once instead of
    // twice.
    let mut dirty: bevy::platform::collections::HashSet<Entity> = unproxied.iter().collect();
    for entity in new_aabbs.iter() {
        // `Aabb` is inserted by bevy's `calculate_bounds` in PostUpdate, so a
        // mesh that arrived last frame is `Added` here this frame.
        if let Some(root) = parents
            .iter_ancestors(entity)
            .find(|ancestor| roots.contains(*ancestor))
        {
            dirty.insert(root);
        }
    }

    for root in dirty {
        let Ok((root_gt, kind, proxy)) = roots.get(root) else {
            continue;
        };
        let (sources, min, max) = merged_subtree_bounds(root, root_gt, &children, &volumes, &aabbs);
        // Nothing has streamed in yet (meshless interactables keep their own
        // manually attached volume), or the bounds are already current.
        if sources == 0 || proxy.is_some_and(|p| p.sources == sources) {
            continue;
        }
        // Rebuild: drop the previous volume, spawn the padded replacement.
        for child in children.iter_descendants(root) {
            if volumes.contains(child) {
                commands.entity(child).despawn();
            }
        }
        let min_extent = if matches!(kind, RemoteEntity::Item) {
            HIT_PROXY_MIN_EXTENT_ITEM
        } else {
            HIT_PROXY_MIN_EXTENT
        };
        let size = ((max - min) * HIT_PROXY_PADDING).max(Vec3::splat(min_extent));
        let center = (min + max) / 2.0;
        commands.entity(root).insert(HitProxy { sources });
        commands.entity(root).with_children(|parent| {
            parent.spawn((
                HitProxyVolume,
                Mesh3d(unit_cube.clone()),
                Transform::from_translation(center).with_scale(size),
                Pickable::default(),
                RayCastBackfaces,
                Visibility::Hidden,
            ));
        });
    }
}

/// Merge every streamed-in mesh AABB below `root` into root-local space,
/// returning how many contributed and the merged min/max corners. Hit-proxy
/// volumes are excluded so a proxy can't feed back into its own bounds.
/// Shared by the world's click proxies and the character-select previews.
pub(crate) fn merged_subtree_bounds(
    root: Entity,
    root_gt: &GlobalTransform,
    children: &Query<&Children>,
    volumes: &Query<(), With<HitProxyVolume>>,
    aabbs: &Query<(&Aabb, &GlobalTransform)>,
) -> (usize, Vec3, Vec3) {
    let to_local = root_gt.affine().inverse();
    let mut sources = 0usize;
    let mut min = Vec3::MAX;
    let mut max = Vec3::MIN;
    for child in children.iter_descendants(root) {
        if volumes.contains(child) {
            continue;
        }
        let Ok((aabb, gt)) = aabbs.get(child) else {
            continue;
        };
        sources += 1;
        let center = Vec3::from(aabb.center);
        let half = Vec3::from(aabb.half_extents);
        for corner in [
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(1.0, 1.0, 1.0),
        ] {
            let local = to_local.transform_point3(gt.transform_point(center + corner * half));
            min = min.min(local);
            max = max.max(local);
        }
    }
    (sources, min, max)
}

/// A corpse is scenery, and nobody clicks whom he does not see: the moment an
/// entity starts dying or goes [`Unseen`], strip everything that made it a
/// click target — the hover tag on the root, the hidden click volume, and the
/// `Pickable` markers on its meshes — so rays pass through to whatever is
/// behind it. The hover/proxy maintenance systems skip these roots, so nothing
/// re-tags.
#[allow(clippy::type_complexity)]
fn untarget_entities(
    gone: Query<(Entity, Has<Hovered>), (With<RemoteEntity>, Or<(Added<Dying>, Added<Unseen>)>)>,
    children: Query<&Children>,
    volumes: Query<(), With<HitProxyVolume>>,
    pickables: Query<(), With<Pickable>>,
    mut commands: Commands,
) {
    for (root, has_hovered) in gone.iter() {
        if has_hovered {
            commands.entity(root).remove::<Hovered>();
        }
        commands.entity(root).remove::<HitProxy>();
        for child in children.iter_descendants(root) {
            if volumes.contains(child) {
                commands.entity(child).despawn();
            } else if pickables.contains(child) {
                commands.entity(child).remove::<Pickable>();
            }
        }
    }
}

/// Resolve which hovered root is the effective target. A plain click takes any
/// character, player and COS included; the fallen only count while Shift is held,
/// so that a body on the ground catches no click meant for the ground. A click on
/// a COS somebody sits on means the rider. The one under the player itself is
/// none: it is in the way of every step it is told to take.
/// Nothing while the chat input is focused. [F OpenVSRO, e404152d5]
fn update_hover_target(
    keys: FixedKeys,
    chat: Res<ChatState>,
    entities: Query<(Entity, &Hovered), With<RemoteEntity>>,
    riders: Query<(Entity, &RiderOf)>,
    own: Query<(), With<Player>>,
    fallen: Query<(), With<Fallen>>,
    mut hovered: ResMut<HoveredEntity>,
) {
    let shift = keys.held(FixedKey::Shift);
    let under = entities.iter().find(|(_, hover)| hover.0);
    let target = under
        .filter(|_| !chat.input_open)
        .map(|(entity, _)| {
            let rider = riders.iter().find(|(_, mount)| mount.0 == entity);
            rider.map_or(entity, |(rider, _)| rider)
        })
        .filter(|&who| !own.contains(who) && (shift || !fallen.contains(who)));
    if hovered.0 != target {
        hovered.0 = target;
    }
}

/// Left-click on a hovered entity promotes it to the persistent selection.
/// Ground clicks (movement) deliberately do NOT clear it — the selection only
/// ends when the target despawns ([`clear_dangling_selection`]).
///
/// A click on the *already selected* monster or foe orders an attack: because the
/// selection persists, this single rule covers both "double-click" (first
/// press selects, second attacks) and "click again later" without any timer.
/// With Alt held the first click on a character does, as it is meant for one that
/// did nothing, and with Ctrl held the first on a monster [F OpenVSRO, e404152d5].
fn update_selection(
    buttons: Res<ButtonInput<MouseButton>>,
    chat: Res<ChatState>,
    hovered: Res<HoveredEntity>,
    mut selected: ResMut<SelectedEntity>,
    kinds: Query<&RemoteEntity>,
    cos: Query<(), With<CosEntity>>,
    stalls: Query<(), With<StallOwner>>,
    foes: Foes,
    mut attacks: MessageWriter<AttackOrder>,
    mut pickups: MessageWriter<PickupOrder>,
    mut talks: MessageWriter<super::npcs::TalkOrder>,
    mute: super::npcs::MuteNpcs,
) {
    if chat.input_open || !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    if let Some(target) = hovered.0 {
        // Ground items are pickup targets, not selection targets: a single
        // click orders the (server-driven) pickup run.
        if matches!(kinds.get(target), Ok(RemoteEntity::Item)) {
            pickups.write(PickupOrder(target));
            return;
        }
        // Per vanilla, ANY click on an NPC (first or repeat) also starts the
        // walk-up-and-talk interaction, and one on a player with a stall the
        // way into it.
        //
        // A COS spawns as an NPC and must never talk. This used to exempt only
        // the COS you were *riding* — enough to stop the rider walking up to
        // its own horse, but it left every other pet opening a shopkeeper
        // dialog. `interacts_as_character` is the general rule, and the ridden
        // mount falls out of it.
        let is_cos = cos.contains(target);
        let is_mute = mute.contains(target);
        if let Ok(kind) = kinds.get(target) {
            let is_npc = matches!(kind, RemoteEntity::Npc) && !interacts_as_character(kind, is_cos);
            if (is_npc && !is_mute) || stalls.contains(target) {
                talks.write(super::npcs::TalkOrder(target));
            }
        }
        let selects = selected.0 != Some(target);
        // Each click on a mute one is told to the server.
        if selects || is_mute {
            selected.0 = Some(target);
        }
        if (!selects || foes.at_once(target)) && foes.contains(target) {
            attacks.write(AttackOrder(target));
        }
    }
}

/// Drop a selection whose entity has despawned (e.g. a killed monster).
fn clear_dangling_selection(
    mut selected: ResMut<SelectedEntity>,
    entities: Query<(), Or<(With<RemoteEntity>, With<Player>)>>,
) {
    if let Some(entity) = selected.0 {
        if entities.get(entity).is_err() {
            selected.0 = None;
        }
    }
}

/// Apply/remove the rim + emissive highlight on the union of the hovered and
/// selected entities, diffing against what is currently highlighted. Runs every
/// frame so meshes that stream in mid-highlight still get tinted; already-tinted
/// meshes are skipped, so the per-frame cost is one descendant walk over the
/// (tiny) highlighted set.
#[allow(clippy::too_many_arguments)]
fn apply_highlights(
    hovered: Res<HoveredEntity>,
    selected: Res<SelectedEntity>,
    own: Query<(), With<Player>>,
    colors: Res<HighlightColors>,
    mut active: Local<HashMap<Entity, HighlightKind>>,
    children: Query<&Children>,
    std_meshes: Query<&MeshMaterial3d<StandardMaterial>>,
    sheen_meshes: Query<&MeshMaterial3d<SroSheenMaterial>>,
    rim_meshes: Query<&MeshMaterial3d<SroRimMaterial>>,
    std_originals: Query<&OriginalStandardMaterial>,
    sheen_originals: Query<&OriginalSheenMaterial>,
    rim_originals: Query<&OriginalRimMaterial>,
    std_assets: Res<Assets<StandardMaterial>>,
    mut sheen_assets: ResMut<Assets<SroSheenMaterial>>,
    mut rim_assets: ResMut<Assets<SroRimMaterial>>,
    mut commands: Commands,
) {
    // Desired highlight per root; a selected entity outranks a hovered one.
    let mut desired: HashMap<Entity, HighlightKind> = HashMap::new();
    // The player's own character is marked on its panel instead.
    if let Some(entity) = selected.0.filter(|&entity| !own.contains(entity)) {
        desired.insert(entity, HighlightKind::Selected);
    }
    if let Some(entity) = hovered.0 {
        desired.entry(entity).or_insert(HighlightKind::Hover);
    }

    // Restore roots that left the set or changed kind.
    let to_restore: Vec<Entity> = active
        .iter()
        .filter(|(entity, kind)| desired.get(entity) != Some(kind))
        .map(|(entity, _)| *entity)
        .collect();
    for root in to_restore {
        for entity in children.iter_descendants(root) {
            if let Ok(original) = std_originals.get(entity) {
                commands
                    .entity(entity)
                    .insert(MeshMaterial3d(original.0.clone()))
                    .remove::<MeshMaterial3d<SroRimMaterial>>()
                    .remove::<OriginalStandardMaterial>();
            }
            if let Ok(original) = sheen_originals.get(entity) {
                commands
                    .entity(entity)
                    .insert(MeshMaterial3d(original.0.clone()))
                    .remove::<OriginalSheenMaterial>();
            }
            if let Ok(original) = rim_originals.get(entity) {
                commands
                    .entity(entity)
                    .insert(MeshMaterial3d(original.0.clone()))
                    .remove::<OriginalRimMaterial>();
            }
        }
        active.remove(&root);
    }

    // Apply the desired highlight (also picks up meshes streamed in since the
    // last change).
    for (root, kind) in desired.iter() {
        let rim_color = match kind {
            HighlightKind::Hover => colors.hover_rim,
            HighlightKind::Selected => colors.selected_rim,
        };
        for entity in children.iter_descendants(*root) {
            // Character meshes carrying the always-on rim (`graphics.rim`):
            // the highlight is a rim-parameter override on a clone — the
            // subtle ambient rim becomes the stronger selection color, plus
            // the usual glow. (A std mesh already swapped by the branch below
            // also matches this query; its OriginalStandard stash marks it as
            // handled.)
            if let Ok(material) = rim_meshes.get(entity) {
                if rim_originals.contains(entity) || std_originals.contains(entity) {
                    continue;
                }
                let Some(mut cloned) = rim_assets.get(&material.0).cloned() else {
                    continue;
                };
                glow(&mut cloned.base, colors.glow_strength);
                cloned.extension.settings = rim_settings(
                    rim_color,
                    colors.rim_strength,
                    colors.rim_power,
                    colors.rim_relative,
                );
                let handle = rim_assets.add(cloned);
                commands.entity(entity).insert((
                    MeshMaterial3d(handle),
                    OriginalRimMaterial(material.0.clone()),
                ));
                continue;
            }
            // Body/cloth (StandardMaterial): swap to a rim clone that glows.
            if let Ok(material) = std_meshes.get(entity) {
                if std_originals.contains(entity) {
                    continue;
                }
                let Some(mut base) = std_assets.get(&material.0).cloned() else {
                    continue;
                };
                glow(&mut base, colors.glow_strength);
                let handle = rim_assets.add(SroRimMaterial {
                    base,
                    extension: RimExtension {
                        settings: rim_settings(
                            rim_color,
                            colors.rim_strength,
                            colors.rim_power,
                            colors.rim_relative,
                        ),
                    },
                });
                commands
                    .entity(entity)
                    .insert((
                        MeshMaterial3d(handle),
                        OriginalStandardMaterial(material.0.clone()),
                    ))
                    .remove::<MeshMaterial3d<StandardMaterial>>();
                continue;
            }
            // Weapons/metal (sheen): the glow (keep its type), plus —
            // behind `selection.highlight.rim_boost` — the selection color on
            // the sheen material's own rim term, so the outline matches the
            // body's instead of only brightening.
            if let Ok(material) = sheen_meshes.get(entity) {
                if sheen_originals.contains(entity) {
                    continue;
                }
                let Some(mut cloned) = sheen_assets.get(&material.0).cloned() else {
                    continue;
                };
                glow(&mut cloned.base, colors.glow_strength);
                if colors.rim_boost {
                    let boost = rim_settings(
                        rim_color,
                        colors.rim_strength,
                        colors.rim_power,
                        colors.rim_relative,
                    );
                    cloned.extension.settings.rim_color = boost.color;
                    cloned.extension.settings.rim_power = boost.power;
                }
                let handle = sheen_assets.add(cloned);
                commands.entity(entity).insert((
                    MeshMaterial3d(handle),
                    OriginalSheenMaterial(material.0.clone()),
                ));
            }
        }
        active.insert(*root, *kind);
    }
}

// --- Selection ground decal ---------------------------------------------------

/// The colored ring draped on the ground under the click-selected target
/// (reuses the nav-mesh decal draping the click-to-move circle uses).
#[derive(Component)]
struct SelectionDecal;

fn spawn_selection_decal(
    colors: Res<SelectionDecalColors>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    commands.spawn((
        Name::from("Selection Decal"),
        SelectionDecal,
        NavMeshDecal { size: colors.size },
        Mesh3d(meshes.add(decal_mesh())),
        // Own exclusive material instance (tinted per target kind) — never
        // shared with the click-to-move decal.
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(asset_server.load("media://effect/select_01.ddj")),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

fn cleanup_selection_decal(decals: Query<Entity, With<SelectionDecal>>, mut commands: Commands) {
    for entity in decals.iter() {
        commands.entity(entity).despawn();
    }
}

/// Keep the decal under the selected target, tinted by its kind (monster red,
/// NPC/player blue — configurable); hidden while nothing is selected.
fn update_selection_decal(
    selected: Res<SelectedEntity>,
    colors: Res<SelectionDecalColors>,
    targets: Query<(&Transform, &RemoteEntity), Without<SelectionDecal>>,
    mut decals: Query<
        (
            &mut Transform,
            &mut Visibility,
            &MeshMaterial3d<StandardMaterial>,
        ),
        With<SelectionDecal>,
    >,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Ok((mut transform, mut visibility, material)) = decals.single_mut() else {
        return;
    };
    let target = selected.0.and_then(|entity| targets.get(entity).ok());
    let Some((target_transform, kind)) = target else {
        if *visibility != Visibility::Hidden {
            *visibility = Visibility::Hidden;
        }
        return;
    };

    let tint = match kind {
        RemoteEntity::Monster => colors.monster,
        RemoteEntity::Npc => colors.npc,
        _ => colors.player,
    };
    if let Some(mut material) = materials.get_mut(&material.0) {
        if material.base_color != tint {
            material.base_color = tint;
        }
    }

    // Writing the transform triggers a full re-drape, so only follow real moves
    // (visibility flips also force one placement so a fresh selection drapes).
    let target_pos = target_transform.translation;
    if *visibility == Visibility::Hidden
        || transform.translation.distance_squared(target_pos) > FOLLOW_EPSILON.powi(2)
    {
        transform.translation = target_pos;
    }
    if *visibility != Visibility::Visible {
        *visibility = Visibility::Visible;
    }
}

// --- Select-entity packet (0x7045) --------------------------------------------

/// Tell the server about a new selection so it answers with 0xB045 (target
/// info). Fire-and-forget: go-sro never responds for NPCs, so nothing here may
/// wait on the reply.
fn send_select_request(selected: Res<SelectedEntity>, ids: Query<&NetworkId>, out: NetOut) {
    if !selected.is_changed() || selected.is_added() {
        return;
    }
    let Some(id) = selected.0.and_then(|entity| ids.get(entity).ok()) else {
        return;
    };
    // Offline sandbox has no agent connection — selection still works locally.
    out.send(SelectEntityRequest { unique_id: id.0 });
}

/// Re-resolves the hover/selection rim + decal palettes from `config.yaml`
/// ([`crate::plugins::settings::live`]).
///
/// `rim_relative` is read from `graphics.rim.mode`, not from the selection
/// block: there is one global rim application mode, shared with the always-on
/// character rim, and this system is the single place that copies it.
pub fn apply_selection_colors(
    config: Res<ClientConfig>,
    mut colors: ResMut<crate::plugins::config::selection::HighlightColors>,
    mut decal_colors: ResMut<crate::plugins::config::selection::SelectionDecalColors>,
) {
    *colors = config.selection.highlight.resolved();
    colors.rim_relative =
        config.graphics.rim.mode == crate::plugins::config::graphics::RimMode::Relative;
    *decal_colors = config.selection.decal.resolved();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::capes::WornCape;
    use crate::plugins::cursor::interactions::npcs::TalkOrder;
    use crate::plugins::net::character_info::CharacterInfo;
    use crate::plugins::net::entities::{NetworkEntities, NpcTalkOptions};
    use crate::plugins::net::guild::GuildRoster;
    use crate::plugins::player::Player;
    use packets::agent::cape::Cape;
    use packets::agent::character_data::PlayerExtras;

    #[test]
    fn a_selected_body_glows_in_the_colours_of_its_texture() {
        let mut app = App::new();
        app.add_plugins((bevy::app::TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<StandardMaterial>()
            .init_asset::<SroSheenMaterial>()
            .init_asset::<SroRimMaterial>()
            .init_resource::<HoveredEntity>()
            .init_resource::<HighlightColors>()
            .add_systems(Update, apply_highlights);
        let texture = app.world().resource::<AssetServer>().load("body.png");
        let body = StandardMaterial::from(texture.clone());
        let world = app.world_mut();
        let body = world.resource_mut::<Assets<StandardMaterial>>().add(body);
        let mesh = world.spawn(MeshMaterial3d(body)).id();
        let root = world.spawn_empty().add_child(mesh).id();
        world.insert_resource(SelectedEntity(Some(root)));
        app.update();

        let world = app.world();
        let shown = world.get::<MeshMaterial3d<SroRimMaterial>>(mesh).unwrap();
        let shown = world.resource::<Assets<SroRimMaterial>>().get(&shown.0);
        assert_eq!(shown.unwrap().base.emissive_texture, Some(texture));
    }

    /// What the pointer means when `root` is under it.
    fn target_over(world: &mut World, root: Entity, shift: bool) -> Option<Entity> {
        world.entity_mut(root).insert(Hovered(true));
        let mut keys = ButtonInput::default();
        if shift {
            keys.press(KeyCode::ShiftLeft);
        }
        world.insert_resource(keys);
        world.init_resource::<ChatState>();
        world.init_resource::<HoveredEntity>();
        world.run_system_cached(update_hover_target).unwrap();
        world.entity_mut(root).insert(Hovered(false));
        world.resource::<HoveredEntity>().0
    }

    #[test]
    fn a_plain_click_takes_the_living_and_shift_the_fallen() {
        let mut world = World::new();
        for kind in [
            RemoteEntity::Player,
            RemoteEntity::Npc,
            RemoteEntity::Monster,
        ] {
            let who = world.spawn(kind).id();
            assert_eq!(target_over(&mut world, who, false), Some(who), "{kind:?}");
        }
        let body = world.spawn((RemoteEntity::Player, Fallen)).id();
        assert_eq!(target_over(&mut world, body, false), None);
        assert_eq!(target_over(&mut world, body, true), Some(body));
    }

    #[test]
    fn a_click_on_a_ridden_beast_means_its_rider() {
        let mut world = World::new();
        let [theirs, mine] = [(); 2].map(|()| world.spawn(RemoteEntity::Npc).id());
        let rider = world.spawn((RemoteEntity::Player, RiderOf(theirs))).id();
        world.spawn((Player, RiderOf(mine)));
        assert_eq!(target_over(&mut world, theirs, false), Some(rider));
        assert_eq!(target_over(&mut world, mine, false), None);
    }

    /// Whom the player does not see is no target, nor is what he puts on meanwhile. He is one
    /// again as he comes back.
    #[test]
    fn nobody_clicks_whom_he_does_not_see() {
        let mut app = App::new();
        app.add_systems(Update, (tag_hoverable_entities, untarget_entities).chain());
        let world = app.world_mut();
        let root = world.spawn(RemoteEntity::Npc).id();
        let body = world.spawn((Mesh3d::default(), ChildOf(root))).id();
        let is_target = |app: &mut App, mesh: Entity| {
            app.update();
            let is_hoverable = app.world().get::<Hovered>(root).is_some();
            let is_pickable = app.world().get::<Pickable>(mesh).is_some();
            assert_eq!(is_hoverable, is_pickable);
            is_pickable
        };
        assert!(is_target(&mut app, body));
        app.world_mut().entity_mut(root).insert(Unseen);
        assert!(!is_target(&mut app, body));
        let hat = app.world_mut().spawn((Mesh3d::default(), ChildOf(root)));
        let hat = hat.id();
        assert!(!is_target(&mut app, hat));
        app.world_mut().entity_mut(root).remove::<Unseen>();
        assert!([body, hat].map(|mesh| is_target(&mut app, mesh)) == [true; 2]);
    }

    /// The left button is down, on what the test puts under the cursor.
    fn clicking() -> App {
        let mut app = App::new();
        app.add_message::<AttackOrder>()
            .add_message::<PickupOrder>()
            .add_message::<TalkOrder>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ChatState>()
            .init_resource::<HoveredEntity>()
            .init_resource::<SelectedEntity>()
            .init_resource::<NetworkEntities>()
            .init_resource::<GuildRoster>()
            .add_systems(Update, (update_selection, send_select_request).chain());
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app
    }

    /// A flagpole in the world of a match has nothing to say, and the server waits for the click.
    #[test]
    fn each_click_on_an_npc_without_words_goes_to_the_server() {
        const SHARED: u32 = 0x0001_0001;
        const OF_A_MATCH: u32 = 0x0001_001D;
        for (place, options, want) in [
            (SHARED, vec![], [(1, 1), (1, 0)]),
            (OF_A_MATCH, vec![], [(0, 1), (0, 1)]),
            (OF_A_MATCH, vec![4], [(1, 1), (1, 0)]),
        ] {
            let mut app = clicking();
            let world = app.world_mut();
            let (connection, _peer) = SilkroadConnection::loopback();
            let agent = world.spawn((connection, AgentConnection)).id();
            let extras = PlayerExtras {
                world: place,
                ..default()
            };
            let info = CharacterInfo {
                extras: Some(extras),
                ..default()
            };
            world.spawn((Player, info));
            let npc = (
                RemoteEntity::Npc,
                NetworkId(7),
                NpcTalkOptions(options.clone()),
            );
            let npc = world.spawn(npc).id();
            app.update();
            app.world_mut().resource_mut::<HoveredEntity>().0 = Some(npc);
            let clicks = [(); 2].map(|()| {
                app.update();
                let world = app.world_mut();
                let talks = world.resource_mut::<Messages<TalkOrder>>().drain().count();
                let connection = world.get::<SilkroadConnection>(agent).unwrap();
                (talks, connection.queued().len())
            });
            assert_eq!(clicks, want, "{place:x} {options:?}");
        }
    }

    /// The first click on another player selects it, and the second attacks it if it
    /// wears another cape, or yellow like the player, and lives. With Alt held both
    /// attack one that wears none, and with Ctrl both attack a monster.
    #[test]
    fn a_second_click_attacks_a_foe() {
        use RemoteEntity::{Monster, Player as Other};
        const ALT: Option<KeyCode> = Some(KeyCode::AltLeft);
        const CTRL: Option<KeyCode> = Some(KeyCode::ControlLeft);
        for (kind, own, other, dead, held, attacks) in [
            (Other, Cape::Red, Some(Cape::Blue), false, None, [0, 1]),
            (Other, Cape::Yellow, Some(Cape::Yellow), false, None, [0, 1]),
            (Other, Cape::Red, Some(Cape::Blue), true, None, [0, 0]),
            (Other, Cape::Red, Some(Cape::Red), false, ALT, [0, 0]),
            (Other, Cape::Red, None, false, None, [0, 0]),
            (Other, Cape::Red, None, false, ALT, [1, 1]),
            (Other, Cape::Red, Some(Cape::Blue), false, CTRL, [0, 1]),
            (Monster, Cape::Red, None, false, None, [0, 1]),
            (Monster, Cape::Red, None, false, ALT, [0, 1]),
            (Monster, Cape::Red, None, false, CTRL, [1, 1]),
            (Monster, Cape::Red, None, true, CTRL, [0, 0]),
        ] {
            let mut app = clicking();
            let world = app.world_mut();
            if let Some(key) = held {
                world.resource_mut::<ButtonInput<KeyCode>>().press(key);
            }
            world.spawn((Player, WornCape(own)));
            let mut who = world.spawn(kind);
            if let Some(cape) = other {
                who.insert(WornCape(cape));
            }
            if dead {
                who.insert(Fallen);
            }
            let who = who.id();
            world.insert_resource(HoveredEntity(Some(who)));

            let ordered = attacks.map(|_| {
                app.update();
                assert_eq!(app.world().resource::<SelectedEntity>().0, Some(who));
                let mut orders = app.world_mut().resource_mut::<Messages<AttackOrder>>();
                orders.drain().count()
            });
            assert_eq!(ordered, attacks, "{own:?} {other:?} {dead} {held:?}");
        }
    }
}
