use std::time::Duration;

use bevy::app::App;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::system::EntityCommands;
use bevy::prelude::{
    trace, warn, AssetServer, Assets, Bundle, Camera, Camera3d, Children, Commands, Component,
    Entity, GlobalTransform, Handle, Has, Image, IntoScheduleConfigs, MeshMaterial3d, Name, Plugin,
    Query, Res, ResMut, Resource, Startup, Time, Timer, TimerMode, Transform, Update, With,
};

use crate::assets::bmt::material::sheen_probe_textures;
use crate::assets::bmt::sheen::{set_shine, ShineColor, SroSheenMaterial};
use crate::assets::bsk::BskAsset;
use crate::assets::bsr::resource::SroResource;
use crate::assets::cpd::CpdAsset;
use crate::assets::resinfo::item_rare::RareEffect;
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::commands::outfit::{change_clothes, CostumeClips, Worn};
use crate::commands::{MaterialSet, SkeletonBinding, SpawnedFromResource};
use crate::features::item_sets;
use crate::plugins::effects::EffectCommandsExt;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::util::commands_ext::CommandsExt;

#[derive(Default)]
pub struct DynamicResourceLoaderPlugin;

#[derive(Component)]
pub struct UnloadedResource(pub Handle<SroResource>);

/// A creature whose model is a `.cpd`: the first of its resources is the body, and the others
/// are what that wears.
#[derive(Component)]
pub(crate) struct UnloadedCompound(Handle<CpdAsset>);

/// Gives a creature the model at `path`, a `.bsr` or a `.cpd`.
pub fn load_creature(creature: &mut EntityCommands, asset_server: &AssetServer, path: String) {
    if path.ends_with(".cpd") {
        creature.insert(UnloadedCompound(asset_server.load(path)));
    } else {
        creature.insert(UnloadedResource(asset_server.load(path)));
    }
}

fn dress_compounds(
    creatures: Query<(Entity, &UnloadedCompound)>,
    compounds: Res<Assets<CpdAsset>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (creature, compound) in &creatures {
        let Some(compound) = compounds.get(&compound.0) else {
            continue;
        };
        let paths = compound.resources.iter();
        let mut models = paths.map(|path| asset_server.load(format!("data://{}", path.display())));
        let Some(body) = models.next() else {
            continue;
        };
        commands
            .entity(creature)
            .try_remove::<UnloadedCompound>()
            .try_insert(UnloadedResource(body));
        for worn in models {
            commands.spawn((PendingItemAttachment(worn), ChildOf(creature)));
        }
    }
}

/// Marks a resource spawned under a mirroring (negative-determinant) transform —
/// every SRO resource (characters, world/map objects, ...) is, for the SRO -> Bevy
/// coordinate conversion (`scale.x = -1`). Its meshes need their triangle winding
/// reversed so backface culling keeps the front faces. Set from the placement
/// transform's determinant via `util::mesh::needs_winding_reversal`. See
/// `BmsAsset::to_mesh`.
#[derive(Component)]
pub struct MirroredResource;

/// Animation group (weapon class, e.g. "sword") the spawned resource should
/// play its animations from; without it only the "default" group applies.
#[derive(Component)]
pub struct PreferredAnimationGroup(pub String);

/// The weapon that a character holds, by the name `effectsound.txt` has for its
/// class. Without one the hands are bare.
#[derive(Component)]
pub struct HeldWeapon(pub &'static str);

/// What a weapon makes of who holds it: how it moves and what its blows sound
/// like.
#[derive(Bundle)]
pub struct Armed {
    group: PreferredAnimationGroup,
    weapon: HeldWeapon,
}

impl Armed {
    /// `None` for an item that is no weapon.
    pub fn with(item: &ItemDataRow) -> Option<Self> {
        Some(Self {
            group: PreferredAnimationGroup(item.animation_group()?.to_string()),
            weapon: HeldWeapon(item.weapon_sound()?),
        })
    }
}

/// An equipped item that still has to be attached to its owning character's
/// skeleton (waiting for both the character's and the item's resources to be
/// ready). Spawned as a `ChildOf` the character entity.
#[derive(Component)]
#[require(Worn)]
pub struct PendingItemAttachment(pub Handle<SroResource>);

/// Has a character wear an item: it counts for its set, and its models hang on the character
/// ([`hang_models`]).
pub fn hang_item<'a>(
    commands: &'a mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    character: Entity,
    item: &ItemDataRow,
) -> Option<EntityCommands<'a>> {
    item_sets::put_on(commands, character, item);
    hang_models(commands, asset_server, tables, character, item)
}

/// Hangs the models of an item on a character ([`Tables::models`]). Returned is the
/// item's own, for a glow, or `None` if it has none, as a ring.
pub fn hang_models<'a>(
    commands: &'a mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    character: Entity,
    item: &ItemDataRow,
) -> Option<EntityCommands<'a>> {
    let mut models = tables.models(item).into_iter().map(|model| {
        (
            PendingItemAttachment(asset_server.load(model)),
            Worn::of(item.type_ids()),
            ChildOf(character),
            Name::from(format!("item {}", item.code_name())),
        )
    });
    let own = models.next()?;
    for added in models {
        commands.spawn(added);
    }
    let mut own = commands.spawn(own);
    if let Some(clips) = tables.added_models.clips(item.code_name()) {
        own.insert(CostumeClips(clips.to_owned()));
    }
    Some(own)
}

/// Optional companion to [`PendingItemAttachment`]: the alchemy-enhancement
/// glow tier for a (skeleton'd) item once attached. Kept separate so the many
/// plain-attachment call sites are unaffected — only enhanced-equipment
/// spawners add it.
#[derive(Component, Clone, Copy, Debug)]
pub struct AttachmentShine(pub ShineColor);

/// Optional companion to [`PendingItemAttachment`] for rare ("Seal of …")
/// weapons/shields: the looping aura from `ItemRare.txt` — effect path, scale,
/// and the weapon bone (`ai_end` = blade tip, …) it hangs off. Kept separate
/// like [`AttachmentShine`] so plain attachments are unaffected. The spawner
/// checks each row's `min_opt`.
#[derive(Component, Clone)]
pub struct AttachmentRareAura {
    pub auras: Vec<RareEffect>,
}

/// A queued rare aura waiting for its item's root to spawn under the character,
/// at which point [`apply_rare_aura`] attaches the looping effect to its bone.
#[derive(Component)]
pub struct PendingRareAura {
    /// The character body wrapper the item attaches under.
    pub wrapper: Entity,
    /// The item's resource handle — identifies its spawned root by
    /// [`SpawnedFromResource`].
    pub item: Handle<SroResource>,
    /// The `particles://…efp` aura path.
    effect: String,
    /// Attach scale from `ItemRare.txt`.
    scale: f32,
    /// The weapon bone to hang the effect on (`ai_end`, `Bone01`, …).
    bone: String,
    /// Give-up bound if the item root never materializes.
    timeout: Timer,
}

/// A queued enhancement glow waiting for its weapon's meshes (and their
/// sheen materials) to finish spawning under the character, at which point
/// [`apply_weapon_shine`] runs `set_shine` scoped to that weapon.
#[derive(Component)]
pub struct PendingWeaponShine {
    /// The character body wrapper the weapon attaches under.
    pub wrapper: Entity,
    /// The weapon's resource handle — identifies its spawned root by
    /// [`SpawnedFromResource`].
    pub item: Handle<SroResource>,
    tier: ShineColor,
    /// Give-up bound: weapon sheen materials normally arrive within a few
    /// frames of the item root spawning; a resource that never yields any
    /// (e.g. a non-sheen item) stops here.
    timeout: Timer,
}

/// How long a [`PendingWeaponShine`] may wait before the request is abandoned
/// (with a `warn!` naming what was missing).
const SHINE_TIMEOUT: Duration = Duration::from_secs(5);

/// Session-lifetime strong handles to the textures every sheen material and
/// every enhancement glow shares: the two sphere-map probes and the five tier
/// streaks. Bevy frees an asset the moment its last strong handle drops, and
/// these are otherwise only held by sheen materials and pending shine requests
/// — so whenever none happened to be alive, the next BMT load or `+N` equip
/// decoded them from the PK2 again (a trace showed `spheremap_highlight.ddj`
/// decoded 21 times in 17 s). They are a few small textures; keep them.
#[derive(Resource)]
struct PinnedSheenTextures(#[allow(dead_code)] Vec<Handle<Image>>);

fn pin_sheen_textures(asset_server: Res<AssetServer>, mut commands: Commands) {
    let (shine, env) = sheen_probe_textures(&asset_server);
    let streaks = ShineColor::ALL.map(|tier| {
        // non-color, matching `apply_weapon_shine`: the asset server keeps the
        // first load's settings, so a mismatch here would decide them for
        // everyone
        asset_server
            .load_builder()
            .with_settings(|settings: &mut crate::assets::ddj::DdjSettings| {
                settings.non_color = true;
            })
            .load(tier.texture_path())
    });
    let handles = [shine, env].into_iter().chain(streaks).collect();
    commands.insert_resource(PinnedSheenTextures(handles));
}

impl Plugin for DynamicResourceLoaderPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::plugins::asset_residency::AssetResidencyPlugin)
            .add_systems(Startup, pin_sheen_textures)
            .add_systems(
                Update,
                (
                    dress_compounds,
                    spawn_resources_when_loaded,
                    (change_clothes, attach_pending_items).chain(),
                    apply_weapon_shine,
                    apply_rare_aura,
                ),
            );
    }
}

/// Resource spawns applied per frame. Each one is an exclusive-world command
/// that builds the skeleton, animation library and mesh/material bundles, and
/// every streamed map object goes through here too (`map::objects` hands its
/// placements over as [`UnloadedResource`]s) — so when a region's objects or a
/// town's characters finish loading together, an unbudgeted pass applied all of
/// them in one frame (a trace showed this system's commands at p99 74 ms, max
/// 105 ms). The rest wait a frame, nearest to the camera first, the same idiom
/// as `GROUP_BUILDS_PER_FRAME`/`OBJECT_SPAWNS_PER_FRAME`. Starting value, not a
/// measurement: tune it against `world_counts/unspawned_resources` and
/// `frame_time/max_window`.
pub(crate) const RESOURCE_SPAWNS_PER_FRAME: u32 = 16;

fn spawn_resources_when_loaded(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    sro_resource_assets: Res<Assets<SroResource>>,
    sro_skeleton_assets: Res<Assets<BskAsset>>,
    query: Query<(
        Entity,
        &UnloadedResource,
        Option<&PreferredAnimationGroup>,
        Option<&MaterialSet>,
        Has<MirroredResource>,
        Has<Player>,
        Option<&GlobalTransform>,
    )>,
    cameras: Query<(&GlobalTransform, &Camera), With<Camera3d>>,
    config: Option<Res<crate::plugins::config::ClientConfig>>,
) {
    // `graphics.streaming.resource_spawns_per_frame`, this constant by default
    let spawns_per_frame = config.map_or(RESOURCE_SPAWNS_PER_FRAME as usize, |config| {
        crate::plugins::config::graphics::StreamingSettings::budget(
            config.graphics.streaming.resource_spawns_per_frame,
        ) as usize
    });
    let camera_pos = cameras
        .iter()
        .find(|(_, camera)| camera.is_active)
        .map(|(transform, _)| transform.translation());

    let mut ready = Vec::new();
    for (entity, res, anim_group, material_set, mirrored, is_player, transform) in query.iter() {
        if !asset_server.is_loaded_with_dependencies(&res.0) {
            continue;
        }
        let resource = sro_resource_assets.get(&res.0).unwrap();
        if let Some(skeleton) = &resource.skeleton {
            if !asset_server.is_loaded_with_dependencies(skeleton)
                || !sro_skeleton_assets.contains(skeleton)
            {
                trace!("skeleton not loaded. skipping to spawn resource");
                continue;
            }
        }
        // The local player never waits behind the scenery; anything without a
        // placement yet (UI rigs, previews) counts as nearest.
        let priority = if is_player {
            f32::NEG_INFINITY
        } else {
            camera_pos
                .zip(transform)
                .map_or(0.0, |(cam, t)| cam.distance_squared(t.translation()))
        };
        ready.push((priority, entity, res, anim_group, material_set, mirrored));
    }
    if ready.len() > spawns_per_frame {
        ready.select_nth_unstable_by(spawns_per_frame - 1, |a, b| a.0.total_cmp(&b.0));
        ready.truncate(spawns_per_frame);
    }

    for (_, entity, res, anim_group, material_set, mirrored) in ready {
        commands.spawn_resource(
            res.0.clone(),
            Transform::default(),
            Some(entity),
            anim_group.map(|g| g.0.clone()),
            mirrored,
            material_set.copied().unwrap_or_default(),
        );
        // try_remove: the entity may despawn before this applies (the
        // resource-load race handled in SpawnResource), and a plain
        // remove on a dead entity panics.
        commands.entity(entity).try_remove::<UnloadedResource>();
    }
}

/// Attaches equipped items to their owning character once both the
/// character's skeleton entities and the item resource are ready.
#[allow(clippy::type_complexity)]
fn attach_pending_items(
    asset_server: Res<AssetServer>,
    sro_resource_assets: Res<Assets<SroResource>>,
    bsk_assets: Res<Assets<BskAsset>>,
    pending: Query<(
        Entity,
        &PendingItemAttachment,
        (&Worn, Option<&CostumeClips>),
        &ChildOf,
        Option<&AttachmentShine>,
        Option<&AttachmentRareAura>,
    )>,
    children_query: Query<&Children>,
    wrappers: Query<(), With<SkeletonBinding>>,
    mut commands: Commands,
) {
    for (pending_entity, pending_item, (worn, clips), child_of, shine, rare_aura) in pending.iter()
    {
        // the wrapper (and its bones) only exists once the character's
        // resource has been spawned
        let Ok(siblings) = children_query.get(child_of.parent()) else {
            continue;
        };
        let Some(wrapper) = siblings.iter().find(|e| wrappers.get(**e).is_ok()) else {
            continue;
        };

        if !asset_server.is_loaded_with_dependencies(&pending_item.0) {
            continue;
        }
        let Some(resource) = sro_resource_assets.get(&pending_item.0) else {
            continue;
        };
        if let Some(skeleton) = &resource.skeleton {
            if bsk_assets.get(skeleton).is_none() {
                continue;
            }
        }

        commands.attach_resource(pending_item.0.clone(), *wrapper, *worn, clips.cloned());
        // Enhanced weapons (skeleton'd items) get their glow scheduled: the
        // meshes spawn a frame or two later, so a deferred resolver applies
        // the shine once they exist. Non-sheen / skeleton-less items are
        // skipped (nothing to sweep).
        if let Some(shine) = shine {
            if resource.skeleton.is_some() {
                commands.spawn(PendingWeaponShine {
                    wrapper: *wrapper,
                    item: pending_item.0.clone(),
                    tier: shine.0,
                    timeout: Timer::new(SHINE_TIMEOUT, TimerMode::Once),
                });
            }
        }
        // Rare weapons/shields: schedule the looping aura the same deferred way
        // (the item's root spawns a frame or two after attach_resource).
        if let Some(aura) = rare_aura {
            for spec in &aura.auras {
                commands.spawn(PendingRareAura {
                    wrapper: *wrapper,
                    item: pending_item.0.clone(),
                    effect: spec.effect.clone(),
                    scale: spec.scale,
                    bone: spec.bone.clone(),
                    timeout: Timer::new(Duration::from_secs(5), TimerMode::Once),
                });
            }
        }
        // try_despawn: the pending item is a child of the character, which
        // may despawn (taking it) before this applies.
        commands.entity(pending_entity).try_despawn();
    }
}

/// Apply a queued [`PendingWeaponShine`] once the weapon's meshes/sheen
/// materials have loaded: locate the weapon root under the character by its
/// [`SpawnedFromResource`] handle and run `set_shine` on that subtree only (so
/// the sweep is on the weapon, not the whole body).
#[allow(clippy::too_many_arguments)]
fn apply_weapon_shine(
    time: Res<Time>,
    asset_server: Res<AssetServer>,
    children: Query<&Children>,
    from_resource: Query<&SpawnedFromResource>,
    sheen_meshes: Query<&MeshMaterial3d<SroSheenMaterial>>,
    // Optional: the offline test scenes build this plugin without a config.
    config: Option<Res<crate::plugins::config::ClientConfig>>,
    mut materials: ResMut<Assets<SroSheenMaterial>>,
    mut pending: Query<(Entity, &mut PendingWeaponShine)>,
    mut commands: Commands,
) {
    let intensity = config
        .as_deref()
        .map_or(1.0, |c| c.graphics.sheen.intensity);
    for (marker, mut req) in pending.iter_mut() {
        let timed_out = req.timeout.tick(time.delta()).is_finished();
        let tier = req.tier;

        let root = children.iter_descendants(req.wrapper).find(|e| {
            from_resource
                .get(*e)
                .is_ok_and(|r| r.0.id() == req.item.id())
        });
        // (rare-aura resolver mirrors this root lookup; see `apply_rare_aura`)
        let updates = root.map(|root| {
            // non-color: the streak texture is an intensity map (see DdjSettings)
            let texture: Handle<Image> = asset_server
                .load_builder()
                .with_settings(|settings: &mut crate::assets::ddj::DdjSettings| {
                    settings.non_color = true;
                })
                .load(tier.texture_path());
            set_shine(
                root,
                tier.params().scaled(intensity),
                &texture,
                &children,
                &sheen_meshes,
                &mut materials,
            )
        });
        match updates {
            // materials loaded and cloned — apply and finish
            Some(updates) if !updates.is_empty() => {
                for (entity, material) in updates {
                    // try_insert: the weapon mesh can despawn with its owner
                    // before this applies.
                    commands.entity(entity).try_insert(MeshMaterial3d(material));
                }
                commands.entity(marker).despawn();
            }
            // Weapon not attached yet, or its sheen materials not loaded:
            // `set_shine` returns an empty list for both, and both are normal
            // for a frame or two. Past the bound, say which one it was — a
            // missing root means the item never spawned under the character,
            // an existing root with no updates means the resource yielded no
            // sheen materials at all (a non-sheen item, where dropping the
            // request is the correct outcome).
            _ if timed_out => {
                warn!(
                    "shine: gave up applying the {:?} glow after {:.0}s — {}",
                    tier,
                    SHINE_TIMEOUT.as_secs_f32(),
                    if root.is_some() {
                        "the weapon has no sheen materials"
                    } else {
                        "the weapon never spawned under the character"
                    },
                );
                commands.entity(marker).despawn();
            }
            _ => {}
        }
    }
}

/// Attach a queued rare aura once its item's root has spawned under the
/// character: locate the item root by its [`SpawnedFromResource`] handle (same
/// lookup as [`apply_weapon_shine`]), then hang the looping effect off the
/// weapon bone named in `ItemRare.txt` (`ai_end` = blade tip, `Bone01` = bow
/// mount, …) at the table's scale, so the aura sits on the blade and follows
/// it. Falls back to the item root if the bone is missing.
fn apply_rare_aura(
    time: Res<Time>,
    asset_server: Res<AssetServer>,
    children: Query<&Children>,
    from_resource: Query<&SpawnedFromResource>,
    bindings: Query<&SkeletonBinding>,
    mut pending: Query<(Entity, &mut PendingRareAura)>,
    mut commands: Commands,
) {
    for (marker, mut req) in pending.iter_mut() {
        let timed_out = req.timeout.tick(time.delta()).is_finished();
        let root = children.iter_descendants(req.wrapper).find(|e| {
            from_resource
                .get(*e)
                .is_ok_and(|r| r.0.id() == req.item.id())
        });
        match root {
            Some(root) => {
                // The aura hangs off the named bone, in the BONE's frame:
                // the authored content compensates for the bone chain's
                // rotations itself (e.g. the blade-wrap's `compo` node
                // carries a +90° Y SetRotation that lands its sweep on the
                // bone-frame blade axis), so attaching in any other frame
                // turns the whole effect off-axis (BRP-measured 2026-07-28).
                // Scale is the table's, as authored: weapons are modeled big
                // (an 8-unit blade on a 10-unit character) and the sweep
                // spans that blade at exactly this scale.
                let anchor = bindings
                    .get(root)
                    .ok()
                    .and_then(|binding| binding.bones.get(&req.bone).copied())
                    .unwrap_or(root);
                // No hand-added markers or dampeners beyond this: the former
                // time-scale / intensity / size dampeners compensated the old
                // 8x-boosted additive pipeline — with the exe-faithful
                // brightness math the authored efp + ItemRare.txt values are
                // the ground truth.
                bevy::log::debug!(
                    "rare aura: {} bone={:?} scale={}",
                    req.effect,
                    req.bone,
                    req.scale
                );
                let placement = Transform::from_scale(bevy::math::Vec3::splat(req.scale));
                commands.attach_effect(asset_server.load(&req.effect), anchor, placement);
                commands.entity(marker).despawn();
            }
            None if timed_out => {
                commands.entity(marker).despawn();
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use sro_formats::cpd::JMXVCPD;

    use super::*;

    #[test]
    fn a_compound_is_its_first_resource_and_wears_the_others() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_asset::<CpdAsset>()
            .add_systems(Update, dress_compounds);
        let mut compounds = app.world_mut().resource_mut::<Assets<CpdAsset>>();
        let compound = compounds.add(CpdAsset(JMXVCPD {
            resources: vec!["body.bsr".into(), "armour.bsr".into(), "spear.bsr".into()],
            ..default()
        }));
        let creature = app.world_mut().spawn(UnloadedCompound(compound)).id();
        app.update();

        let world = app.world();
        let path = |model: &Handle<SroResource>| model.path().unwrap().to_string();
        let body = &world.get::<UnloadedResource>(creature).unwrap().0;
        assert_eq!(path(body), "data://body.bsr");
        let worn = world.get::<Children>(creature).unwrap().iter();
        let worn = worn.map(|part| path(&world.get::<PendingItemAttachment>(part).unwrap().0));
        assert!(worn.eq(["data://armour.bsr", "data://spear.bsr"]));
    }
}
