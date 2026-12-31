//! The in-game scene entered from character selection.
//!
//! Idea: this is the real playable scene, as opposed to the `world_scene` dev
//! sandbox (fly cam + hardcoded China-man). It reuses the world's terrain
//! streaming, floating origin and the shared player/camera systems, but:
//!   * assembles the *actual* selected character (model + equipment, named
//!     after it) from the `JoiningCharacter` resource carried over from
//!     char-select — the same data-driven assembly the char-select previews use;
//!   * spawns only the third-person follow camera (no fly camera), forced
//!     active regardless of `AppMode`;
//!   * shows a loading screen until terrain, player and the models around it
//!     are ready, and again on every teleport;
//!   * owns the post-join in-game networking (self-spawn foundation): it places
//!     the player at the server position with its server unique id, drives the
//!     in-game clock from the server, and completes the load handshake.
//!
//! The gameplay systems themselves (movement, animation, follow camera) live in
//! `PlayerPlugin`/`CameraPlugin` and are gated on `in_playable_world`, so they
//! run here and in the World sandbox alike.

use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::ui::UiTargetCamera;
use bytes::Bytes;

use packets::agent::prelude::{
    CelestialPosition, CelestialUpdate, CharacterDataBegin, CharacterDataBody, CharacterDataEnd,
    EntityPositionUpdate, EntitySpeedUpdate, GameReady, GameReset, GameResetComplete,
    MovementAngleResponse, MovementPositionUpdate, MovementRequest, MovementResponse,
    PetActionRequest, SingleEntityDespawn, SingleEntitySpawn, TeleportResponse, BODY_STATE_NONE,
    LIFE_STATE_DEAD, MOTION_STATE_SIT, MOTION_STATE_WALK,
};
use packets::Packet;
use sro_ui::fade::FadeOut;

use crate::commands::SpawnedFromResource;
use packets::agent::character_data::{parse_character_info, EntityMovement, ItemClass};
use packets::hexdump;

use crate::assets::bmt::sheen::ShineColor;
use crate::features::item_sets::SetPieces;
use crate::net::connection::AgentConnection;
use crate::net::out::NetOut;
use crate::net::{log_spawn_notes, read_single_spawn, GroupSpawnBuffer};
use crate::plugins::camera::arrival::Arrived;
use crate::plugins::camera::{
    despawn_cinematic_camera, spawn_game_camera, CinematicCamera, CinematicCamera2, PlayerCamera,
};
use crate::plugins::capes::{wear, CapeCut, OutfitChange};
use crate::plugins::combat::{ActiveAttack, Dying, EntityDied, Fallen, Slain};
use crate::plugins::config::ClientConfig;
use crate::plugins::cursor::interactions::GameCursorTarget;
use crate::plugins::dropped::{self, JustDropped};
use crate::plugins::dungeon::spawn::{begin_enter_dungeon, PendingArrivalSnap};
use crate::plugins::dungeon::{ActiveDungeon, EnterDungeon, LeaveDungeon};
use crate::plugins::dynamic_resource_loader::{
    hang_item, load_creature, Armed, AttachmentRareAura, AttachmentShine, MirroredResource,
    PreferredAnimationGroup, UnloadedResource,
};
use crate::plugins::effects::{rare, EffectCommandsExt};
use crate::plugins::environment::TimeOfDay;
use crate::plugins::error_text::Refusal;
use crate::plugins::foes::WornSuit;
use crate::plugins::hud::death::PlayerDeath;
use crate::plugins::hud::layer;
use crate::plugins::map::objects::ComingModels;
use crate::plugins::map::terrain::{RegionUnloading, Terrain, TerrainLoadState};
use crate::plugins::murder;
use crate::plugins::nav::NavLocation;
use crate::plugins::net::berserk::{BerserkLevel, United};
use crate::plugins::net::character_info::{CharacterInfo, MovementSpeed};
use crate::plugins::net::entities::{
    BodyState, CharacterRef, DisplayName, DropRarity, EntityVitals, Loot, MonsterRarity,
    NeedsGroundSnap, NetworkEntities, NetworkId, RemoteEntity, RemoteMovement, SealDrop,
    UniqueMonster,
};
use crate::plugins::net::guild::crest::Crests;
use crate::plugins::net::guild::GuildNumber;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::name_flags::NameFlags;
use crate::plugins::net::stall::{StallModel, StallOwner};
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::player::fade::fade_away;
use crate::plugins::player::shapes;
use crate::plugins::player::sit::{player_sits, Posture};
use crate::plugins::player::structure::{PostedGuard, SiegeStructure};
use crate::plugins::player::{
    ahead, spawn_player_character, Player, PlayerCommands, PlayerConfig, PlayerMoveOrder,
};
use crate::plugins::skills::ground::SkillObject;
use crate::plugins::skills::EquippedWeapon;
use crate::plugins::teams;
use crate::plugins::textdata::{Tables, TextdataResolver};
use crate::plugins::world_origin::{set_dungeon_origin, set_world_origin, WorldOrigin};
use crate::scenes::ground_item;
use crate::scenes::intro_v2::character_select::{JoiningCharacter, PendingWorldJoin};
use crate::scenes::loading_screen::{spawn_loading_surface, Journey, LoadingProgress};
use crate::scenes::robber::dress;
use crate::scenes::soldier;
use crate::scenes::world_scene::{preload_starting_area, set_origin_to_spawn_point, SpawnPoints};
use crate::scenes::SceneState;
use crate::util::mesh::{mirrored, needs_winding_reversal};
use crate::util::region::{region_id, RegionIdExt, REGION_SIZE};
use packets::agent::barena::ArenaSide;
use packets::agent::entity_spawn::{parse_group_spawn, SingleTail, SpawnKind, SpawnedEntity};
use packets::agent::job::Job;
use packets::agent::spawn_reader::GuildTag;

/// How far past the engagement's own reach a server destination may land and
/// still count as an attack approach — one that gets projected onto our direct
/// line to the target. Anything farther is ordinary travel that happens to
/// occur mid-engagement.
///
/// Additive, and sized so the unarmed/melee case reproduces the flat 80 this
/// replaces (`ATTACK_GAP_STOP` 16 + 64). The server's stop point comes from
/// *its* belief of both positions, so the tolerance covers a disagreement
/// between the two views, which does not scale with the weapon: a multiplier
/// would hand a bow an 800-unit radius and start re-projecting genuine long
/// travel that merely passed near the engaged monster.
const ATTACK_APPROACH_SLACK: f32 = 64.0;

/// Whether a server destination `radius` away from the engaged target is an
/// attack approach, for an engagement whose reach is `reach` world units.
fn is_attack_approach(radius: f32, reach: f32) -> bool {
    radius < reach + ATTACK_APPROACH_SLACK
}

pub struct GameScenePlugin;

impl Plugin for GameScenePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LocalPlayer>()
            .add_systems(
                OnEnter(SceneState::GameWorld),
                (
                    reset_local_player,
                    set_origin_to_spawn_point,
                    spawn_game_camera,
                    despawn_cinematic_camera::<CinematicCamera>,
                    despawn_cinematic_camera::<CinematicCamera2>,
                    spawn_selected_player,
                    setup_fog,
                    preload_starting_area,
                    spawn_game_loading_overlay,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    on_celestial_position,
                    on_celestial_update,
                    // 0x34A5 opens the stream that 0x3013 fills, and both can
                    // land in one frame
                    on_character_data_begin.before(on_character_data),
                    on_character_data,
                    // before on_speed_update: the CHARACTER_DATA state block
                    // carries BASE speeds — if it and a buffed 0x30D0 land in
                    // the same frame, the base insert must not clobber the
                    // buffed write. Before the dungeons: the one the player
                    // leaves is gone in the same frame, or its floor would
                    // count as the ground the player came to
                    apply_pending_character_data
                        .before(on_speed_update)
                        .before(begin_enter_dungeon),
                    on_character_data_end,
                    on_teleport_response,
                    on_game_reset,
                    spawn_teleport_overlay.run_if(not(any_with_component::<GameLoadingOverlay>)),
                    on_group_spawn,
                    on_single_spawn,
                    mark_item_drops_no_shadow,
                    send_movement_request.run_if(not(player_sits)),
                    on_movement_response,
                    on_movement_position_update,
                    on_entity_position_update,
                    on_movement_angle,
                    on_speed_update,
                )
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                PostUpdate,
                // the models of this frame have their places only then
                dismiss_loading_overlay_when_ready
                    .after(TransformSystems::Propagate)
                    .run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(OnExit(SceneState::GameWorld), cleanup_game_scene);
    }
}

/// In-game session state for the local player, populated from the server's
/// post-join stream (celestial position + character data). Reset on each entry
/// to `GameWorld`.
#[derive(Resource, Default)]
pub(crate) struct LocalPlayer {
    /// Server-assigned in-world unique id. Set by whichever of `CharacterData`
    /// (0x3013, id embedded before the spawn position) or `CelestialPosition`
    /// (0x3020) resolves it first.
    unique_id: Option<u32>,
    /// Raw CHARACTER_DATA body kept until it has been applied. Buffered because
    /// the id needed to pin the spawn position may arrive in `CelestialPosition`
    /// after this packet (see [`apply_pending_character_data`]).
    pending_character_data: Option<Bytes>,
    /// The region CHARACTER_DATA put the player in.
    region: Option<u16>,
    /// `CharacterDataEnd` seen: the self-spawn stream is complete.
    stream_complete: bool,
    /// `GameReady` (0x3012) already sent — guards against re-sending.
    game_ready_sent: bool,
}

fn reset_local_player(mut local: ResMut<LocalPlayer>) {
    *local = LocalPlayer::default();
}

/// The fullscreen loading overlay shown until the world is ready, carrying its
/// own per-entry state.
///
/// Idea: the safety-net timer and the gauge's high-water mark live on the
/// *entity* rather than in `Local`s, because every world entry and every
/// teleport spawns its own, and `cleanup_game_scene` despawns it — so a second
/// world entry starts at zero by construction instead of by remembering to
/// reset it. As a `Local`, `elapsed` survived the scene exit sitting at the
/// 30 s cap and dismissed the *next* entry's overlay on its first frame,
/// dropping the player into an unbuilt world. Same trap `dev_fast_login`
/// documents for its once-per-visit guards.
#[derive(Component, Default)]
struct GameLoadingOverlay {
    /// Seconds this overlay has been up, for [`MAX_WAIT_SECS`].
    elapsed: f32,
    /// Highest readiness fraction reported so far (0..=1). Monotonic: the
    /// terrain count dips when `rearm_object_passes_on_region_unload` re-arms
    /// completed regions, and a gauge that walks backwards reads as broken.
    progress: f32,
    /// The most models around the player that were still coming at once.
    most_coming: usize,
}

/// Spawn the playable character from the character the user picked in
/// char-select (`JoiningCharacter`): the body from its `ref_obj_id` plus one
/// attachment per equipped/avatar item, exactly like the char-select previews
/// (`on_char_selection_action_response`) but with the gameplay component set
/// (`Player` + `GameCursorTarget`). Falls back to the default `PlayerConfig`
/// look when no character was carried over (e.g. launched standalone via
/// `SCENE=game`).
///
/// This is **the** local-player spawn for a real session:
/// `spawn_player_character` is only reached from the two fallback branches
/// below and from the sandbox/dev scenes. It used to say "non-mirrored" here
/// and mean it, which is why the character you actually play kept rendering
/// mirror-imaged (weapon in the wrong hand) long after every other SRO
/// resource had been put in the mirrored frame.
fn spawn_selected_player(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    joining: Option<Res<JoiningCharacter>>,
    tables: Res<Tables>,
    config: Res<PlayerConfig>,
    origin: Res<WorldOrigin>,
    mut tree_race: ResMut<crate::plugins::hud::skill_window::model::SkillTreeRace>,
) {
    let char_data = &tables.character_data;
    // Spawn on the world's start point (jangan), where the terrain and the
    // follow camera live. This is the fallback position;
    // `apply_pending_character_data` repositions the player to the server-given
    // spawn once the CHARACTER_DATA packet is resolved (it writes `translation`
    // only, so the mirror below survives).
    //
    // Mirrored like every other SRO resource — see `util::mesh`. Applied to the
    // shared transform so both the join path and the two fallbacks get it;
    // `spawn_player_character` mirrors again on those, which is a no-op because
    // `mirrored` is idempotent.
    let transform = mirrored(Transform::from_translation(
        origin.to_render(SpawnPoints::jangan()),
    ));

    let Some(joining) = joining else {
        // No character carried over: dev fallback so the scene is runnable
        // on its own without a server.
        spawn_player_character(&mut commands, &asset_server, &config, transform);
        return;
    };
    let char = &joining.0;

    let Some(char_row) = char_data.get(&(char.ref_obj_id as i32)) else {
        warn!(
            "no characterdata entry for ref {}; using fallback look",
            char.ref_obj_id
        );
        spawn_player_character(&mut commands, &asset_server, &config, transform);
        return;
    };

    // the skill window shows the tree of the character's race
    // (CHAR_EU_* vs CHAR_CH_* code names)
    *tree_race = if char_row.code_name().starts_with("CHAR_EU") {
        crate::plugins::hud::skill_window::model::SkillTreeRace::European
    } else {
        crate::plugins::hud::skill_window::model::SkillTreeRace::Chinese
    };

    let mut player = commands.spawn((
        Name::new(char.name.clone()),
        DisplayName(char.name.clone()),
        CharacterRef(char.ref_obj_id),
        Player::new(),
        GameCursorTarget::default(),
        // Default stance in case the character carries no weapon; the
        // equipped weapon overrides it below.
        PreferredAnimationGroup("sword".to_string()),
        transform,
        BodyShape(char.scale),
        Visibility::default(),
    ));
    if needs_winding_reversal(&transform.to_matrix()) {
        player.insert(MirroredResource);
    }
    if let Some(path) = char_row.resource_path() {
        player.insert(UnloadedResource(asset_server.load(path)));
    }
    player.insert((StallModel::of(char_row), CapeCut::of(char_row)));
    let player_entity = player.id();

    attach_character_equipment(
        &mut commands,
        &asset_server,
        &tables,
        player_entity,
        char.char_items
            .iter()
            .chain(char.avatar_items.iter())
            .map(|i| (i.id, i.plus)),
    );

    // consumed — a re-entry would spawn a fresh player from the join flow again
    commands.remove_resource::<JoiningCharacter>();
}

/// A guild's mercenary has the guild of its owner over its head, in the colours that guild has
/// for whoever sees it, and the body of its owner, which its record names, in the gear that its
/// level and its first skill give it ([`soldier::wears`]) [F OpenVSRO, e404152d5:
/// CICCos::ReadSpawnData].
fn dress_mercenary(
    commands: &mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    cos: Entity,
    entity: &SpawnedEntity,
) {
    let SpawnKind::Cos {
        owner_name,
        owner_bytes,
        ..
    } = &entity.kind
    else {
        return;
    };
    let guild = owner_name.clone().filter(|guild| !guild.trim().is_empty());
    if let Some(name) = guild {
        let granted_nick = String::new();
        commands.entity(cos).insert(GuildTag { name, granted_nick });
    }
    let characters = &tables.character_data;
    let owner = owner_bytes.and_then(|(.., model)| model);
    let owner = owner.and_then(|model| characters.get(&(model as i32)));
    let Some((owner, row)) = owner.zip(characters.get(&(entity.ref_id as i32))) else {
        return;
    };
    if let Some(path) = characters.model_path(owner) {
        commands
            .entity(cos)
            .insert(UnloadedResource(asset_server.load(path)));
    }
    commands
        .entity(cos)
        .insert(PreferredAnimationGroup("sword".to_string()));
    let wears = soldier::wears(tables, row, owner, entity.unique_id % 2 == 0);
    let wears = wears.into_iter().map(|id| (id, 0));
    attach_character_equipment(commands, asset_server, tables, cos, wears);
}

/// Attach a character's equipped/avatar items to its body: for each item ref id,
/// let a weapon override the parent's [`PreferredAnimationGroup`] (weapons decide
/// the animation stance) and hang the item's models on the parent ([`hang_item`]).
/// Shared by the local player ([`spawn_selected_player`]) and remote players
/// ([`on_group_spawn_data`]).
fn attach_character_equipment(
    commands: &mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    parent: Entity,
    items: impl Iterator<Item = (u32, u8)>,
) {
    // Here from the first look at the character on, whether it wears any or not.
    commands.entity(parent).insert(SetPieces::default());
    for (id, opt_level) in items {
        let Some(item_row) = tables.item_data.get(&(id as i32)) else {
            warn!("no itemdata entry for equipped item: {}", id);
            continue;
        };
        // the equipped weapon decides which animation set the character plays
        if let Some(armed) = Armed::with(item_row) {
            commands.entity(parent).insert(armed);
        }
        if let Some(job) = item_row.suit().and_then(Job::from_wire) {
            commands.entity(parent).insert(WornSuit(job));
        }
        // items without a 3d resource (e.g. pure stat items) cannot be rendered
        let Some(mut item) = hang_item(commands, asset_server, tables, parent, item_row) else {
            continue;
        };
        // +N enhancement glow (only weapons carry a skeleton and get it)
        if let Some(color) = ShineColor::for_opt_level(opt_level) {
            item.insert(AttachmentShine(color));
        }
        // Rare ("Seal of …") items carry looping auras on a weapon bone, per
        // the ItemRare.txt (raretype) + ItemOptionEfp.txt (enchant) tables.
        // Gate on rarity: those tables also key plain non-rare item codes (the
        // enchant table is really the +N glow), so without this a normal shield
        // would wrongly get an aura.
        // Two independent, additive aura systems share the tables:
        // ItemRare.txt rows (no min_opt) are the Seal-of-X aura — rare
        // items only, regardless of enhancement; ItemOptionEfp.txt rows
        // (min_opt, uniformly 8 in the 1.188 data) are the +8 enchant
        // flare — ANY item at that enhancement, plain or rare.
        let auras: Vec<_> = tables
            .rare_effects
            .get(item_row.code_name())
            .iter()
            .filter(|a| match a.min_opt {
                Some(min) => opt_level >= min,
                None => item_row.is_rare(),
            })
            .cloned()
            .collect();
        if !auras.is_empty() {
            item.insert(AttachmentRareAura { auras });
        }
    }
}

/// Insert distance fog on the follow camera, mirroring the world scene's
/// `setup` (ambient light + clear color are set once in `map::setup_lighting`).
fn setup_fog(
    mut commands: Commands,
    config: Res<crate::plugins::config::ClientConfig>,
    view: Res<crate::plugins::map::view_range::ViewRange>,
    camera_query: Query<Entity, With<PlayerCamera>>,
) {
    for cam in camera_query.iter() {
        commands
            .entity(cam)
            .insert(crate::plugins::map::terrain::rendering::fog(
                &config.graphics.fog,
                &view,
            ));
    }
}

/// The overlay while the character comes into the game.
fn spawn_game_loading_overlay(
    commands: Commands,
    asset_server: Res<AssetServer>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    spawn_overlay(commands, &asset_server, cameras, Journey::Login);
}

/// The overlay while it goes to another place (0x34B5). It is still dead if it gets up there.
fn spawn_teleport_overlay(
    mut resets: MessageReader<GameReset>,
    death: Res<PlayerDeath>,
    commands: Commands,
    asset_server: Res<AssetServer>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    let Some(reset) = resets.read().last() else {
        return;
    };
    let journey = match death.dead {
        true => Journey::Revival,
        false => Journey::To(reset.region),
    };
    spawn_overlay(commands, &asset_server, cameras, journey);
}

/// Fullscreen loading overlay, drawn on top of the 3d scene by the persistent
/// 2d UI camera (see `ui::setup_cameras`), reusing the vanilla loading artwork.
/// Torn down by `dismiss_loading_overlay_when_ready` once the world is ready.
fn spawn_overlay(
    mut commands: Commands,
    asset_server: &AssetServer,
    cameras: Query<Entity, With<Camera2d>>,
    journey: Journey,
) {
    let Some(camera) = cameras.iter().next() else {
        warn!("no 2d camera found for the game loading overlay");
        return;
    };

    let background: Handle<Image> = asset_server.load(journey.picture());

    commands
        .spawn((
            GameLoadingOverlay::default(),
            Name::from("Game Loading Overlay"),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                // the 4:3 cover box overflows on the axis that does not fit
                overflow: bevy::ui::Overflow::clip(),
                ..default()
            },
            layer::LOADING,
            // no `Pickable::IGNORE`: a click must not reach a world nobody sees
            UiTargetCamera(camera),
        ))
        .with_children(|parent| {
            // Background and chrome both keep the authored 4:3: the art fills the
            // window cropped, the chrome sits in the centred 4:3 box — stretching
            // both to the window distorts them (`loading_screen::DESIGN_ASPECT`).
            // With the gauge: `dismiss_loading_overlay_when_ready` reports the
            // world-entry readiness into it.
            spawn_loading_surface(parent, asset_server, background, true);
        });
}

/// How long the world-entry overlay may stay up before it is lifted regardless.
/// A safety net, not a schedule: it keeps a stalled asset or an absent server
/// (the standalone `SCENE=game` dev path) from trapping the player behind the
/// overlay forever. Reaching it is a defect, so the dismissal says so.
const MAX_WAIT_SECS: f32 = 30.0;

/// How long the overlay fades out with `scenes.soft_transitions`: the time the
/// original's own dialogs take to fade
/// [F OpenVSRO, e404152d5: CPSCharacterSelect::SetRenameDialogVisible]. Its
/// loading screen does not fade at all ([`lift`]).
const FADE_SECS: f32 = 0.5;

/// How far around the player every model stands before the overlay goes, in
/// world units. **Ours**: what fills the screen at first. The rest comes in the
/// distance.
const SURROUNDINGS: f32 = 600.0;

/// Drive the loading gauge and remove the overlay once the world is actually
/// ready to be shown: the server's self-spawn stream has completed (so the
/// player is at its final position), the player's body wrapper has streamed in
/// (a child carrying [`SpawnedFromResource`]), the region the server named is
/// there and none is still loading, and the models in the [`SURROUNDINGS`]
/// stand. Those bring most of the render pipelines with them, whose making
/// would stop the first steps.
///
/// Idea: readiness is asked of the terrain plugin in the terms *it* maintains.
/// A region that is still loading is a region that still carries a
/// [`TerrainLoadState`] — `load_terrain_objects_system` removes the component
/// one poll after `Completed` precisely to disarm the per-frame polling — so
/// "absent" and `Completed` both mean done. This check used to filter on
/// `With<PreloadedTerrain>` *and* read `&TerrainLoadState`, and both of those
/// components are retired while the world loads: `load_terrain_dynamically`
/// drops the preload marker as soon as the camera is in range (it is a head
/// start, not a pin), and the object pass drops the load state on completion.
/// The query therefore emptied a frame or two after scene entry, `terrain_ready`
/// could never become true again, and every world entry sat behind the overlay
/// for the full [`MAX_WAIT_SECS`] with all its packets long since arrived.
///
/// Reading whatever terrain is currently resident, rather than a set captured at
/// scene entry, also survives the world-origin re-anchor:
/// `preload_starting_area` preloads around Jangan, but
/// [`apply_pending_character_data`] moves the origin onto the server's actual
/// spawn, after which those regions stream out and the ones around the real
/// spawn stream in. A captured set would be measuring the wrong area. Until the
/// new ones are spawned only the old ones are resident, all of them done, so
/// the region the player came to has to be among them.
#[allow(clippy::too_many_arguments)]
fn dismiss_loading_overlay_when_ready(
    mut commands: Commands,
    time: Res<Time>,
    config: Res<ClientConfig>,
    local: Res<LocalPlayer>,
    agent: Query<(), With<AgentConnection>>,
    mut overlay: Query<(Entity, &mut GameLoadingOverlay)>,
    player: Query<(&Children, &GlobalTransform), With<Player>>,
    body_wrappers: Query<(), With<SpawnedFromResource>>,
    terrain: Query<(&Terrain, Option<&TerrainLoadState>), Without<RegionUnloading>>,
    models: ComingModels,
    dungeon: Option<Res<ActiveDungeon>>,
    arriving: Option<Res<PendingArrivalSnap>>,
    // The overlay owns the only gauge in this scene: the boot screen's is
    // despawned by `teardown_loading_screen` on `OnExit(SceneState::Loading)`,
    // and the board->creation cut spawns its chrome gaugeless.
    mut gauge: Query<&mut Node, With<LoadingProgress>>,
) {
    if overlay.is_empty() {
        return;
    }

    let player = player.single().ok();
    let player_ready = player
        .is_some_and(|(children, _)| children.iter().any(|child| body_wrappers.contains(child)));

    // Only wait for the server's self-spawn stream when actually connected;
    // the standalone `SCENE=game` dev path (no agent) lifts without it.
    let applied = local.pending_character_data.is_none();
    let stream_ready = agent.is_empty() || (local.stream_complete && applied);

    let (mut total, mut done) = (0usize, 0usize);
    // that path has no server to name a region either
    let mut arrived = local.region.is_none();
    for (region, load_state) in terrain.iter() {
        total += 1;
        if matches!(load_state, None | Some(TerrainLoadState::Completed)) {
            done += 1;
        }
        arrived |= local.region == Some(region.0 .0);
    }
    // Until then these are the regions the player leaves.
    if !stream_ready || !arrived {
        done = 0;
    }
    // `total == 0` is not readiness but its opposite: no region has been spawned
    // yet (or `preload_starting_area` bailed on an unresolved `.mfo`).
    // A dungeon has no regions: there the floor under the player counts.
    let terrain_ready = match dungeon {
        Some(_) => stream_ready && arriving.is_none(),
        None => total > 0 && done == total,
    };

    // Before that the terrain has not sent for all of them.
    let coming = player
        .filter(|_| terrain_ready)
        .map(|(_, place)| models.near(place.translation(), SURROUNDINGS));

    let ready = player_ready && coming == Some(0);

    for (entity, mut state) in overlay.iter_mut() {
        state.elapsed += time.delta_secs();
        state.most_coming = state.most_coming.max(coming.unwrap_or(0));
        // The four gates the dismissal waits on, equally weighted; the terrain
        // and the models report a fraction because they take real time.
        let progress = (stream_ready as u8 as f32
            + player_ready as u8 as f32
            + if terrain_ready {
                1.0
            } else {
                done as f32 / total.max(1) as f32
            }
            + coming.map_or(0.0, |coming| {
                1.0 - coming as f32 / state.most_coming.max(1) as f32
            }))
            / 4.0;
        state.progress = state.progress.max(progress);
        for mut node in gauge.iter_mut() {
            // a fraction of the authored gauge rect, like the boot screen's fill
            node.width = Val::Percent(100.0 * state.progress);
        }
        if ready {
            lift(&mut commands, entity, config.scenes.soft_transitions);
        } else if state.elapsed > MAX_WAIT_SECS {
            warn!(
                "loading overlay dismissed by the {MAX_WAIT_SECS}s safety net: \
                 stream={stream_ready} player={player_ready} region={:04X?} \
                 terrain={done}/{total} models coming={coming:?}",
                local.region
            );
            lift(&mut commands, entity, config.scenes.soft_transitions);
        }
    }
}

/// Takes the overlay away. The original deletes its loading screen in one
/// frame [F OpenVSRO, e404152d5: CPSMission::UpdateLoadingProgress]; `soft`
/// fades it out over [`FADE_SECS`] instead. It stops being the overlay at
/// once either way: clicks reach the world under the fade, and the next
/// teleport puts up an overlay of its own.
fn lift(commands: &mut Commands, overlay: Entity, soft: bool) {
    let mut overlay = commands.entity(overlay);
    if soft {
        overlay
            .remove::<GameLoadingOverlay>()
            .insert((FadeOut { secs: FADE_SECS }, Pickable::IGNORE));
    } else {
        overlay.despawn();
    }
}

/// Convert a server spawn position (region + region-local x/y/z) to render
/// space. SRO mirrors world X (region x -> `-x * 1920`), see `world_origin` /
/// `util::region`. Note: the world origin stays anchored at the jangan start,
/// so spawns more than a few regions away would want an origin re-anchor
/// (follow-up); starting-town spawns land in the streamed area fine.
fn server_position_to_render(region: u16, x: f32, y: f32, z: f32, origin: &WorldOrigin) -> Vec3 {
    origin.to_render(server_position_to_sro(region, x, y, z))
}

/// A server spawn position (region + region-local x/y/z) as an SRO-space point,
/// before the floating-origin shift. Split out from [`server_position_to_render`]
/// so callers that must re-anchor the world origin on the target (a long-range
/// teleport) have the un-shifted SRO position to snap the origin to.
///
/// Dungeon regions (bit 15) have no 1920-unit sector tiling: their
/// coordinates are already dungeon-local (offsets in the DOF's own frame, up
/// to ±20k and negative), so only the X mirror applies.
pub(crate) fn server_position_to_sro(region: u16, x: f32, y: f32, z: f32) -> Vec3 {
    if region.is_dungeon() {
        return Vec3::new(-x, y, z);
    }
    let (rx, rz) = region.to_x_z();
    Vec3::new(
        -(rx as f32 * REGION_SIZE + x),
        y,
        rz as f32 * REGION_SIZE + z,
    )
}

/// Convert an SRO heading to a render-space Y rotation. The heading is a `u16`
/// mapping `0..65536` onto `0..2π`.
fn heading_to_render_rotation(heading: u16) -> Quat {
    facing(heading as f32 / 65536.0 * std::f32::consts::TAU)
}

/// The render-space Y rotation of a body that looks along `theta`, measured as `atan2(Z, X)` in
/// region-offset space (see go-sro). Render space mirrors world X, and the SRO body faces `-Z`
/// — the same facing convention `PlayerPlugin` uses to turn the local player
/// toward its move direction, so networked entities line up with it.
pub(crate) fn facing(theta: f32) -> Quat {
    // Offset-space facing (cos θ, sin θ) over (X, Z); render mirrors the X axis.
    let render_dir_x = -theta.cos();
    let render_dir_z = theta.sin();
    let yaw = render_dir_x.atan2(render_dir_z) + std::f32::consts::PI;
    Quat::from_rotation_y(yaw)
}

/// The inverse of [`heading_to_render_rotation`]: the heading of a render-space direction.
fn render_direction_to_heading(way: Vec3) -> u16 {
    let theta = way.z.atan2(-way.x);
    (theta / std::f32::consts::TAU * 65536.0).round() as i32 as u16
}

/// The goal of one at `here` that goes on in the direction `heading`.
fn ahead_in(heading: u16, here: Vec3) -> Vec3 {
    ahead(here, heading_to_render_rotation(heading) * Vec3::NEG_Z)
}

/// Inverse of [`server_position_to_render`]: a render-space point to a region id
/// + region-local x/y/z. Used to build a movement request from a click target.
///
/// Overworld only: this can never produce a dungeon region id (the sector
/// derivation assumes 1920-unit tiling). In a dungeon it is
/// [`dungeon_to_server_position`].
pub(crate) fn render_to_server_position(
    render: Vec3,
    origin: &WorldOrigin,
) -> (u16, f32, f32, f32) {
    let sro = origin.to_sro(render);
    // World X is mirrored, so the region-x axis runs along `-x`.
    let rx = (-sro.x / REGION_SIZE).floor();
    let rz = (sro.z / REGION_SIZE).floor();
    let region = region_id(rx as u8, rz as u8);
    let local_x = -sro.x - rx * REGION_SIZE;
    let local_z = sro.z - rz * REGION_SIZE;
    (region, local_x, sro.y, local_z)
}

/// The same in the dungeon `region`: its coordinates count from its own middle,
/// only mirrored.
fn dungeon_to_server_position(
    region: u16,
    render: Vec3,
    origin: &WorldOrigin,
) -> (u16, f32, f32, f32) {
    let sro = origin.to_sro(render);
    (region, -sro.x, sro.y, sro.z)
}

/// A render-space point as the server counts it: in the `dungeon` one is in, else on the land.
pub(crate) fn to_server_position(
    render: Vec3,
    origin: &WorldOrigin,
    dungeon: Option<&ActiveDungeon>,
) -> (u16, f32, f32, f32) {
    match dungeon {
        Some(dungeon) => dungeon_to_server_position(dungeon.region_id, render, origin),
        None => render_to_server_position(render, origin),
    }
}

/// Whether the server lets one at `here` set out for `goal`: for a place in its own
/// region or one of the eight around it. It does not answer for one further off.
fn in_reach(here: Vec3, goal: Vec3, origin: &WorldOrigin) -> bool {
    let region = |at| (origin.to_sro(at).xz() / REGION_SIZE).floor();
    (region(here) - region(goal)).abs().max_element() <= 1.0
}

/// Send a movement request for a click-to-move order (authoritative: the player
/// only walks when the server answers with a `MovementResponse`). Coordinates go
/// out as raw region-local units (×10 scaling made the server wrap the
/// destination several regions over — verified against a capture). For a place out
/// of the server's reach the direction it is in goes out instead.
fn send_movement_request(
    mut orders: MessageReader<PlayerMoveOrder>,
    players: Query<&Transform, With<Player>>,
    origin: Res<WorldOrigin>,
    dungeon: Option<Res<ActiveDungeon>>,
    out: NetOut,
    rider: Res<crate::plugins::cos::RiderState>,
    cos_list: Res<crate::plugins::cos::ActiveCosList>,
) {
    for order in orders.read() {
        // Mounted on a server-side COS: the order addresses the MOUNT via the
        // pet-action envelope; the server answers with a MovementResponse for
        // the COS uid and the rider is transform-slaved (mount.md §3). A
        // local-only dev mount is driven by cos::riding instead — send nothing.
        let local = |mount| cos_list.get(mount).is_none_or(|status| status.local_only);
        if rider.0.is_some_and(local) {
            continue;
        }
        let here = players.single().map(|player| player.translation);
        if let Some(here) = here.ok().filter(|&here| !in_reach(here, order.0, &origin)) {
            let angle = render_direction_to_heading(order.0 - here);
            debug!(
                "network: walk in the direction {angle:#06X} mount={:?}",
                rider.0
            );
            match rider.0 {
                Some(pet_unique_id) => out.send(PetActionRequest::MovementToAngle {
                    pet_unique_id,
                    angle,
                }),
                None => out.send(MovementRequest::ToAngle { angle }),
            };
            continue;
        }
        let (region, x, y, z) = to_server_position(order.0, &origin, dungeon.as_deref());
        let (x, y, z) = (x.round() as i32, y.round() as i32, z.round() as i32);
        debug!(
            "network: walk to render={} region={region:#06X} local=({x},{y},{z}) mount={:?}",
            order.0, rider.0
        );
        match rider.0 {
            Some(pet_unique_id) => out.send(PetActionRequest::Movement {
                pet_unique_id,
                region,
                x,
                y,
                z,
            }),
            None => out.send(MovementRequest::ToLocation { region, x, y, z }),
        };
    }
}

/// Apply a `MovementResponse` (0xB021): walk the addressed entity toward the
/// server's destination, or on in a direction.
#[allow(clippy::too_many_arguments)]
fn on_movement_response(
    mut reader: MessageReader<MovementResponse>,
    origin: Res<WorldOrigin>,
    local: Res<LocalPlayer>,
    entities: Res<NetworkEntities>,
    active_attack: Res<ActiveAttack>,
    weapon: Res<EquippedWeapon>,
    transforms: Query<&Transform>,
    players: Query<&Transform, With<Player>>,
    mut player_commands: ResMut<PlayerCommands>,
    mut remote_movement: Query<&mut RemoteMovement>,
) {
    for res in reader.read() {
        let is_local = Some(res.unique_id) == local.unique_id;
        if res.has_destination {
            // Coordinates are raw region-local units.
            let mut render = server_position_to_render(
                res.region,
                res.x as f32,
                res.y as f32,
                res.z as f32,
                &origin,
            );
            debug!(
                "network: MovementResponse uid={} region={:#06X} local=({},{},{}) -> render=({:.1},{:.1},{:.1})",
                res.unique_id, res.region, res.x, res.y, res.z, render.x, render.y, render.z
            );
            if is_local {
                // Attack-approach destinations come from the *server's*
                // belief of both positions, which puts the stop point a
                // little beside the monster as the client sees it — the
                // character runs past it and snaps around. Keep the server's
                // stop *radius* but project the point onto our own line to
                // the target, so the approach runs straight at the monster.
                if let Some(target_tf) = active_attack
                    .target
                    .and_then(|target| transforms.get(target).ok())
                {
                    let target_xz = target_tf.translation.xz();
                    let radius = target_xz.distance(render.xz());
                    if is_attack_approach(radius, weapon.engagement_reach(active_attack.stop_range))
                    {
                        if let Ok(player) = players.single() {
                            let from_target = player.translation.xz() - target_xz;
                            let distance = from_target.length();
                            if distance <= radius {
                                // Already inside the stop ring (the target ran
                                // toward/past us mid-chase): the ring point
                                // would be BEHIND the player — never step
                                // back, just hold and keep swinging. The
                                // server keeps re-pathing while the target
                                // flees, so skipped moves self-correct.
                                player_commands.stop();
                                continue;
                            }
                            let projected = target_xz + from_target / distance * radius;
                            render = Vec3::new(projected.x, render.y, projected.y);
                        }
                    }
                }
                // Reconcile the optimistic local move against the server's
                // confirmed/corrected destination.
                player_commands.move_to(render);
            } else if let Some(entity) = entities.get(res.unique_id) {
                // Walk the remote entity toward the server destination.
                if let Ok(mut movement) = remote_movement.get_mut(entity) {
                    movement.target = Some(render);
                }
            }
        } else if res.moving {
            let Some(entity) = entities.get(res.unique_id) else {
                continue;
            };
            let Ok(place) = transforms.get(entity) else {
                continue;
            };
            let goal = ahead_in(res.angle, place.translation);
            if is_local {
                player_commands.move_to(goal);
            } else if let Ok(mut movement) = remote_movement.get_mut(entity) {
                movement.target = Some(goal);
            }
        } else if is_local {
            // Neither a destination nor a direction: the server stopped the move.
            debug!("network: MovementResponse uid={} stop", res.unique_id);
            player_commands.stop();
        } else if let Some(entity) = entities.get(res.unique_id) {
            // A remote entity stopped: clear its movement target.
            if let Ok(mut movement) = remote_movement.get_mut(entity) {
                movement.target = None;
            }
        }
    }
}

/// Apply a `MovementPositionUpdate` (0xB023): snap the addressed entity to the
/// server's exact position (a teleport/knockback/correction, not a walk order).
/// The local player and remote entities both resolve through [`NetworkEntities`]
/// (the player carries a `NetworkId` too), so both are handled here; any in-flight
/// walk toward an old target is cancelled.
/// 0xB024 — an entity turned in place. Rotation only: no position, no movement
/// target and no ground snap, so it must not disturb an in-flight walk. The
/// local player turns itself from its own input, so the server's angle for our
/// own uid is ignored rather than fighting it.
fn on_movement_angle(
    mut reader: MessageReader<MovementAngleResponse>,
    local: Res<LocalPlayer>,
    entities: Res<NetworkEntities>,
    mut transforms: Query<&mut Transform>,
) {
    for msg in reader.read() {
        if Some(msg.unique_id) == local.unique_id {
            continue;
        }
        let Some(entity) = entities.get(msg.unique_id) else {
            continue;
        };
        if let Ok(mut transform) = transforms.get_mut(entity) {
            transform.rotation = heading_to_render_rotation(msg.angle);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn on_movement_position_update(
    mut reader: MessageReader<MovementPositionUpdate>,
    origin: Res<WorldOrigin>,
    local: Res<LocalPlayer>,
    entities: Res<NetworkEntities>,
    mut player_commands: ResMut<PlayerCommands>,
    mut transforms: Query<&mut Transform>,
    mut remote_movement: Query<&mut RemoteMovement>,
    mut commands: Commands,
) {
    for msg in reader.read() {
        let Some(entity) = entities.get(msg.unique_id) else {
            continue;
        };
        let render = server_position_to_render(msg.region, msg.x, msg.y, msg.z, &origin);
        debug!(
            "network: MovementPositionUpdate uid={} region={:#06X} pos=({:.1},{:.1},{:.1}) -> render=({:.1},{:.1},{:.1})",
            msg.unique_id, msg.region, msg.x, msg.y, msg.z, render.x, render.y, render.z
        );
        if let Ok(mut transform) = transforms.get_mut(entity) {
            transform.translation = render;
            transform.rotation = heading_to_render_rotation(msg.heading);
        }
        if Some(msg.unique_id) == local.unique_id {
            // Cancel the optimistic local move so it doesn't walk back off the snap.
            // The player's own systems own its Y, so no ground-snap marker here.
            player_commands.stop();
        } else if let Ok(mut movement) = remote_movement.get_mut(entity) {
            movement.target = None;
            // Reconcile the teleported Y with terrain (the update's Y is unreliable).
            commands.entity(entity).insert(NeedsGroundSnap {
                server_y: Some(render.y),
            });
        }
    }
}

/// How far from the place that the server names one may be shown.
const SHOWN_OFF: f32 = 50.0;

/// `EntityPositionUpdate` (0x3028): where one is on its way. Only who is shown too far from
/// there is put there, so that nobody jumps for a step or two, and either way it goes on to
/// where it was going [F OpenVSRO, e404152d5].
fn on_entity_position_update(
    mut reader: MessageReader<EntityPositionUpdate>,
    origin: Res<WorldOrigin>,
    entities: Res<NetworkEntities>,
    mut bodies: Query<(&mut Transform, Has<RemoteMovement>)>,
    mut commands: Commands,
) {
    for told in reader.read() {
        let Some(entity) = entities.get(told.unique_id) else {
            continue;
        };
        let Ok((mut body, is_remote)) = bodies.get_mut(entity) else {
            continue;
        };
        let place = server_position_to_render(told.region, told.x, told.y, told.z, &origin);
        if body.translation.xz().distance(place.xz()) <= SHOWN_OFF {
            continue;
        }
        body.translation = place;
        if is_remote {
            let server_y = Some(place.y);
            commands.entity(entity).insert(NeedsGroundSnap { server_y });
        }
    }
}

/// `EntitySpeedUpdate` (0x30D0): the server changed an entity's movement
/// speeds (buffs, GM speed command, mounts). Update its [`MovementSpeed`] and,
/// for remotes, the live [`RemoteMovement`] pace; the local player resolves
/// through the same [`NetworkEntities`] index (it carries a `NetworkId` too),
/// so one path covers both.
fn on_speed_update(
    mut reader: MessageReader<EntitySpeedUpdate>,
    entities: Res<NetworkEntities>,
    mut speeds: Query<Option<&mut MovementSpeed>>,
    mut remote_movement: Query<&mut RemoteMovement>,
    mut commands: Commands,
) {
    for msg in reader.read() {
        let Some(entity) = entities.get(msg.unique_id) else {
            // warn, not debug: a dropped speed update on the LOCAL player is
            // exactly how the post-teleport stale-index bug stayed invisible
            warn!(
                "network: EntitySpeedUpdate for unknown uid {} (walk={:.1} run={:.1}) — dropped",
                msg.unique_id, msg.walk_speed, msg.run_speed
            );
            continue;
        };
        info!(
            "network: EntitySpeedUpdate uid={} walk={:.1} run={:.1}",
            msg.unique_id, msg.walk_speed, msg.run_speed
        );
        let speed = match speeds.get_mut(entity) {
            Ok(Some(mut speed)) => {
                speed.apply_update(msg.walk_speed, msg.run_speed);
                *speed
            }
            Ok(None) => {
                let mut speed = MovementSpeed::DEFAULT;
                speed.apply_update(msg.walk_speed, msg.run_speed);
                commands.entity(entity).insert(speed);
                speed
            }
            Err(_) => continue,
        };
        if let Ok(mut movement) = remote_movement.get_mut(entity) {
            movement.speed = if movement.walking {
                speed.walk
            } else {
                speed.run
            };
        }
    }
}

/// `CelestialPosition` (0x3020): carries the local player's unique id and the
/// server clock. Store the id (mirroring it onto the `Player`) and set the
/// day-cycle time.
fn on_celestial_position(
    mut reader: MessageReader<CelestialPosition>,
    mut local: ResMut<LocalPlayer>,
    tod: Option<ResMut<TimeOfDay>>,
    player: Query<Entity, With<Player>>,
    mut commands: Commands,
) {
    let mut tod = tod;
    for msg in reader.read() {
        info!(
            "network: CelestialPosition unique_id={} time={:02}:{:02}",
            msg.unique_id, msg.hour, msg.minute
        );
        local.unique_id = Some(msg.unique_id);
        if let Ok(entity) = player.single() {
            commands.entity(entity).insert(NetworkId(msg.unique_id));
        }
        if let Some(tod) = tod.as_mut() {
            tod.set_clock(msg.day, msg.hour, msg.minute);
        }
    }
}

/// `CelestialUpdate` (0x3027): periodic re-sync of the day-cycle clock.
fn on_celestial_update(mut reader: MessageReader<CelestialUpdate>, tod: Option<ResMut<TimeOfDay>>) {
    let mut tod = tod;
    for msg in reader.read() {
        if let Some(tod) = tod.as_mut() {
            tod.set_clock(msg.day, msg.hour, msg.minute);
        }
    }
}

/// `CharacterDataBegin` (0x34A5): a character-data stream starts, so a body
/// still buffered from an earlier one is dropped. That is all the original
/// does with this empty frame: it resets its character-data buffer
/// [V original handler].
fn on_character_data_begin(
    mut reader: MessageReader<CharacterDataBegin>,
    mut local: ResMut<LocalPlayer>,
) {
    for _ in reader.read() {
        local.pending_character_data = None;
    }
}

/// `CharacterData` (0x3013): buffer the raw body for
/// [`apply_pending_character_data`]. The spawn position is located by anchoring
/// on the player's unique id, which is embedded in this blob but at a
/// variable offset, so the reliable anchor is the id `CelestialPosition` (0x3020)
/// carries — and that packet can arrive before or after this one.
fn on_character_data(mut reader: MessageReader<CharacterDataBody>, mut local: ResMut<LocalPlayer>) {
    for msg in reader.read() {
        info!("network: CHARACTER_DATA received ({} bytes)", msg.raw.len());
        local.pending_character_data = Some(msg.raw.clone());
    }
}

/// Apply the buffered CHARACTER_DATA once it can be resolved: move the
/// already-spawned player to its server spawn and store the parsed character
/// record ([`CharacterInfo`]) and movement speeds ([`MovementSpeed`]) on it.
/// Preferred anchor is the unique id from `CelestialPosition` (robust); lacking
/// it, an *unambiguous* blob still yields the position and the id embedded next
/// to it. Either packet order works. Fail-safe: with the id known but no
/// position found, the player keeps its jangan fallback and we log a hexdump so
/// the exact layout can be pinned.
#[allow(clippy::too_many_arguments)]
fn apply_pending_character_data(
    mut origin: ResMut<WorldOrigin>,
    mut local: ResMut<LocalPlayer>,
    tables: Res<Tables>,
    mut player: Query<(Entity, &mut Transform, &mut NavLocation), With<Player>>,
    mut terrain: Query<&mut Transform, (With<Terrain>, Without<Player>)>,
    mut player_commands: ResMut<PlayerCommands>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    let char_data = &tables.character_data;
    let teleport = &tables.teleport;
    let Some(raw) = local.pending_character_data.clone() else {
        return;
    };
    let known_id = local.unique_id;
    let resolver = TextdataResolver {
        char_data: &char_data,
        item_data: &item_data,
        teleport: &teleport,
        skill_data: &tables.skill_data,
    };
    let parsed = parse_character_info(&raw, known_id, &resolver);
    let Some(spawn) = parsed.spawn else {
        // With the authoritative id we still can't locate a position: a real
        // layout miss — warn and drop. Without an id the scan was just ambiguous,
        // so keep the buffer and wait for CelestialPosition to pin it.
        if known_id.is_some() {
            warn!(
                "network: could not locate spawn position in CHARACTER_DATA; keeping fallback. head: {}",
                hexdump(&raw, 64),
            );
            local.pending_character_data = None;
        }
        return;
    };
    info!(
        "network: CHARACTER_DATA parsed unique_id={} region={:#06X} pos=({:.1},{:.1},{:.1}) heading={} \
         fully_parsed={} ({}/{} bytes) name={:?} level={:?} hp={:?} gold={:?} items={:?} speeds={:?}",
        spawn.unique_id,
        spawn.region,
        spawn.x,
        spawn.y,
        spawn.z,
        spawn.heading,
        parsed.fully_parsed,
        parsed.forward_parsed_to,
        raw.len(),
        parsed.name,
        parsed.stats.map(|s| s.level),
        parsed.stats.map(|s| s.hp),
        parsed.stats.map(|s| s.gold),
        parsed.inventory.as_ref().map(|i| i.len()),
        parsed
            .state
            .as_ref()
            .map(|s| (s.walk_speed, s.run_speed, s.hwan_speed)),
    );
    if let Some(rec) = parsed.recovered_body {
        // The record's class is unresolvable (the server's item table has rows
        // this client's itemdata lacks), but its width was proven by replaying
        // the whole blob: say so, so the item's missing body stays traceable.
        info!(
            "network: CHARACTER_DATA resynced across unresolvable item ref_id={} \
             (body {} bytes, uninterpreted)",
            rec.ref_id, rec.body_len,
        );
    }
    if let Some(stage) = parsed.failed_stage {
        // A layout drift: log where the forward pass stopped so a live capture
        // can pin it (the anchor fallback already salvaged position/speeds).
        warn!(
            "network: CHARACTER_DATA forward parse stopped at stage '{}' (offset {} of {}). bytes there: {}",
            stage,
            parsed.forward_parsed_to,
            raw.len(),
            hexdump(&raw[parsed.forward_parsed_to.min(raw.len())..], 64),
        );
        if let Some(stop) = parsed.item_stop {
            // A short read, not a corrupt stream: the records before the stop
            // are kept (#455). Say how many survived and what stopped us.
            warn!(
                "network:   item section stopped at record {} (@{}, ref_id={}, {} bytes left); \
                 keeping the {} item(s) read before it",
                stop.index,
                stop.offset,
                stop.ref_id,
                raw.len().saturating_sub(parsed.forward_parsed_to),
                parsed.inventory.as_ref().map(|i| i.len()).unwrap_or(0),
            );
        }
        // Per-item read trace: the first Unknown-class record usually marks
        // where the stream drifted (the item before it read a mis-sized
        // body), so dump the bytes from one record earlier too.
        for (i, t) in parsed.item_trace.iter().enumerate() {
            warn!(
                "network:   item[{}] @{}..{} slot={} rent_type={} ref_id={} class={:?}",
                i, t.start_offset, t.end_offset, t.slot, t.rent_type, t.ref_id, t.class,
            );
        }
        if let Some(first_unknown) = parsed
            .item_trace
            .iter()
            .position(|t| t.class == ItemClass::Unknown)
        {
            let from = parsed.item_trace[first_unknown.saturating_sub(1)].start_offset;
            warn!(
                "network:   bytes from item[{}] (@{}): {}",
                first_unknown.saturating_sub(1),
                from,
                hexdump(&raw[from.min(raw.len())..], 96),
            );
        }
    }
    let speed = parsed
        .state
        .as_ref()
        .map(MovementSpeed::from_state)
        .unwrap_or(MovementSpeed::DEFAULT);
    // Re-anchor the world origin on the spawn BEFORE placing the player (ADR
    // 0006): CHARACTER_DATA also replays after a teleport (0x34B5 GameReset),
    // where the destination can be a whole map away — without the re-anchor
    // the player would land at huge render coordinates. At login the origin
    // already sits on the same region-grid snap, so the shift is a no-op.
    // A dungeon arrival (region bit 15) anchors unsnapped on the arrival
    // point itself: dungeon space has no 1920 grid (ADR-0006 amendment).
    let sro = server_position_to_sro(spawn.region, spawn.x, spawn.y, spawn.z);
    if spawn.region.is_dungeon() {
        set_dungeon_origin(sro, &mut origin, &mut terrain);
        commands.write_message(EnterDungeon {
            region_id: spawn.region,
            arrival: Some(Vec3::new(spawn.x, spawn.y, spawn.z)),
        });
    } else {
        set_world_origin(sro, &mut origin, &mut terrain);
        commands.write_message(LeaveDungeon { arrival_sro: sro });
    }
    if let Ok((entity, mut transform, mut nav_location)) = player.single_mut() {
        transform.translation = origin.to_render(sro);
        // The server just teleported us: whatever surface we were tracking has
        // nothing to do with the new position.
        *nav_location = NavLocation::Unresolved;
        let body_state = parsed.state.as_ref().map(|state| state.body_state);
        // Who sat when it left arrives standing.
        commands.entity(entity).remove::<Posture>().insert((
            NetworkId(spawn.unique_id),
            BodyState(body_state.unwrap_or(BODY_STATE_NONE)),
            CharacterInfo::from(&parsed),
            Inventory::from_character(&parsed),
            NameFlags(parsed.stats.map_or(0, |stats| stats.name_flags)),
            BerserkLevel(parsed.stats.map_or(0, |stats| stats.berserk_level)),
            United(false),
            speed,
        ));
        let cape = parsed.stats.map_or(0, |stats| stats.free_pvp);
        wear(&mut commands, entity, cape);
        let mark = parsed.extras.as_ref().map_or(0, |extras| extras.pvp_state);
        murder::mark(&mut commands, entity, mark);
        let team = parsed.extras.as_ref().map(|extras| extras.team);
        teams::join(&mut commands, entity, team.and_then(ArenaSide::from_byte));
        // Logged in (or teleported) while mounted: re-attach to the transport
        // once its entity spawns (0x3013's transport pair, parsed but unused
        // before EP-19.1).
        if let Some(transport_id) = parsed.extras.as_ref().and_then(|e| e.transport_id) {
            info!("network: character data says we ride cos uid {transport_id}");
            commands
                .entity(entity)
                .insert(crate::plugins::cos::PendingMount(transport_id));
        }
    }
    // Drop any in-flight click-to-move so the player doesn't walk back
    // toward a pre-teleport target.
    player_commands.stop();
    // Adopt the id the blob carried if CelestialPosition hasn't supplied one, so
    // self-identification (despawn/movement filters) doesn't wait on it.
    if local.unique_id.is_none() {
        local.unique_id = Some(spawn.unique_id);
    }
    local.region = Some(spawn.region);
    local.pending_character_data = None;
    commands.trigger(Arrived {
        region: spawn.region,
        at: Vec3::new(spawn.x, spawn.y, spawn.z),
    });
}

/// `TeleportResponse` (0xB05A). Success needs no action here — the world reset
/// arrives as 0x34B5 and the arrival position inside the CHARACTER_DATA replay
/// (byte-identical for dungeon destinations). Status 1 comes with a successful
/// teleport; any other status is a refusal.
fn on_teleport_response(
    mut reader: MessageReader<TeleportResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for response in reader.read() {
        match response {
            TeleportResponse::Success => info!("network: teleport acknowledged, expecting 0x34B5"),
            TeleportResponse::Status { code: 1 } => {
                info!("network: teleport status 1, the one that comes with success")
            }
            TeleportResponse::Status { code } => {
                info!("network: teleport refused, code {code:#06X}");
                refusals.write(Refusal::Interaction(*code));
            }
            TeleportResponse::Unknown { result, tail } => warn!(
                "network: unknown 0xB05A teleport response {result:#04x} tail {:?}",
                tail
            ),
        }
    }
}

/// `CharacterDataEnd` (0x34A6): the self-spawn stream is complete. Answer with
/// `GameReady` (0x3012) so the server proceeds, and unblock the loading overlay.
fn on_character_data_end(
    mut reader: MessageReader<CharacterDataEnd>,
    mut local: ResMut<LocalPlayer>,
    out: NetOut,
) {
    let mut ended = false;
    for _ in reader.read() {
        ended = true;
    }
    if !ended {
        return;
    }
    info!("network: CHARACTER_DATA stream complete");
    local.stream_complete = true;

    if local.game_ready_sent {
        return;
    }
    if out.send(GameReady) {
        info!("network: sent GameReady (0x3012)");
        local.game_ready_sent = true;
    }
}

/// 0x34B5 SERVER_AGENT_GAME_RESET — the world reset after a committed
/// teleport. The server tears the zone down and then goes COMPLETELY silent
/// (captured: 41 s without even the 4 s HP tick) until the client answers
/// with 0x34B6 GAME_RESET_COMPLETE, after which it replays the whole
/// CHARACTER_DATA stream (0x34A5/0x3013/0x3020/0x34A6) and waits for a
/// SECOND GameReady. So: ack immediately, clear the character-data stream
/// state (`on_character_data_end`'s `game_ready_sent` guard would otherwise
/// swallow the second 0x3012 — the exact stall the first teleport playtest
/// hit), and sweep the remaining remote entities (the server only despawns a
/// handful explicitly before the reset; the rest are implicitly gone). The
/// replayed CHARACTER_DATA then repositions the player + re-anchors the
/// origin via [`apply_pending_character_data`].
///
/// The unique id MUST be cleared too: the server assigns a NEW id on every
/// teleport (dump-verified: 0x3020 carried 0x018B50 at login, 0x018B84
/// after the first teleport, 0x018BB8 after the next). Kept stale, the
/// position scan anchors on an id that no longer exists in the replayed
/// blob, fails, and discards it; cleared, `apply_pending_character_data`
/// waits for the replayed `CelestialPosition` to pin the fresh id.
fn on_game_reset(
    mut reader: MessageReader<GameReset>,
    mut local: ResMut<LocalPlayer>,
    out: NetOut,
    remotes: Query<Entity, Spawned>,
    mut commands: Commands,
) {
    for msg in reader.read() {
        info!(
            "network: GAME_RESET (0x34B5) — teleport arrival in region {:#06x}; resetting world",
            msg.region
        );
        local.unique_id = None;
        local.pending_character_data = None;
        local.stream_complete = false;
        local.game_ready_sent = false;
        let mut swept = 0;
        for entity in remotes.iter() {
            // The teleport's own despawn packets arrive in the same read, so
            // some of these are already queued for despawn (#430).
            commands.entity(entity).try_despawn();
            swept += 1;
        }
        info!("network: swept {swept} remote entities for the world reset");
        if out.send(GameResetComplete) {
            info!("network: sent GameResetComplete (0x34B6)");
        }
    }
}

/// All that spawn packets brought: entities and what skills left on the ground.
type Spawned = Or<(With<RemoteEntity>, With<SkillObject>)>;

/// Decode the group spawn/despawn batches (0x3017 begin / 0x3019 data / 0x3018
/// end). Reads the ordered `Packet` stream rather than the fanned-out per-type
/// messages, because one network read can deliver several begin→data→end triples
/// in a single frame; [`GroupSpawnBuffer`] joins each group's data in wire order
/// and hands it over at its end. Parsing is fail-safe (see
/// `packets::agent::entity_spawn`), so a malformed record just truncates that
/// batch rather than crashing.
#[allow(clippy::too_many_arguments)]
fn on_group_spawn(
    mut packets: MessageReader<Packet>,
    // A `Local` so a group split across frames stays whole.
    mut group: Local<GroupSpawnBuffer>,
    origin: Res<WorldOrigin>,
    local: Res<LocalPlayer>,
    entities: Res<NetworkEntities>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    death_check: DeathCheck,
    mut died: MessageWriter<EntityDied>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    let char_data = &tables.character_data;
    let teleport = &tables.teleport;
    for packet in packets.read() {
        let Some((spawning, count, raw)) = group.read(packet) else {
            continue;
        };
        let resolver = TextdataResolver {
            char_data: &char_data,
            item_data: &item_data,
            teleport: &teleport,
            skill_data: &tables.skill_data,
        };
        let parsed = parse_group_spawn(raw, spawning, count, &resolver);
        log_spawn_notes(&parsed);
        info!(
            "network: group {} — {} spawns, {} despawns",
            if spawning { "spawn" } else { "despawn" },
            parsed.spawns.len(),
            parsed.despawns.len(),
        );

        for uid in parsed.despawns {
            if Some(uid) == local.unique_id {
                continue; // never despawn the local player
            }
            if let Some(entity) = entities.get(uid) {
                despawn_or_die(entity, &death_check, &mut died, &mut commands);
            }
        }

        for entity in parsed.spawns {
            // skip ourselves and anything already spawned
            if Some(entity.unique_id) == local.unique_id || entities.get(entity.unique_id).is_some()
            {
                continue;
            }
            spawn_remote_entity(
                &mut commands,
                &asset_server,
                &tables,
                &origin,
                entity,
                false,
            );
        }
    }
}

/// Single entity spawn/despawn outside a group batch (0x3015 / 0x3016):
/// monster respawns, players walking into or out of range. A 0x3015 body is
/// exactly one group-spawn record, so it reuses [`parse_group_spawn`] with a
/// count of one and the same [`spawn_remote_entity`] path as the batches.
#[allow(clippy::too_many_arguments)]
pub(crate) fn on_single_spawn(
    mut spawns: MessageReader<SingleEntitySpawn>,
    mut despawns: MessageReader<SingleEntityDespawn>,
    origin: Res<WorldOrigin>,
    local: Res<LocalPlayer>,
    entities: Res<NetworkEntities>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    death_check: DeathCheck,
    mut died: MessageWriter<EntityDied>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    let char_data = &tables.character_data;
    let teleport = &tables.teleport;
    for msg in despawns.read() {
        if Some(msg.unique_id) == local.unique_id {
            continue; // never despawn the local player
        }
        if let Some(entity) = entities.get(msg.unique_id) {
            debug!("network: single despawn uid={}", msg.unique_id);
            despawn_or_die(entity, &death_check, &mut died, &mut commands);
        }
    }

    for msg in spawns.read() {
        let resolver = TextdataResolver {
            char_data: &char_data,
            item_data: &item_data,
            teleport: &teleport,
            skill_data: &tables.skill_data,
        };
        // One record and the tail only a single spawn has; its own reader
        // takes both, so the frame is read to its end.
        let Some((entity, how)) = read_single_spawn(&msg.raw, &resolver) else {
            continue;
        };
        // skip ourselves and anything already spawned
        if Some(entity.unique_id) == local.unique_id || entities.get(entity.unique_id).is_some() {
            continue;
        }
        debug!(
            "network: single spawn uid={} ref={}",
            entity.unique_id, entity.ref_id
        );
        let came_up = matches!(how, SingleTail::CAME_UP | SingleTail::Item { .. });
        spawn_remote_entity(
            &mut commands,
            &asset_server,
            &tables,
            &origin,
            entity,
            came_up,
        );
    }
}

/// Ground item drops sit flush with the terrain, so their meshes cast a hard
/// contact shadow that reads as a black patch under the pile (worse at
/// grazing sun angles). Vanilla drops don't cast shadows — mark item meshes
/// `NotShadowCaster` as they stream in (mirrors `tag_hoverable_entities`).
fn mark_item_drops_no_shadow(
    items: Query<(Entity, &RemoteEntity)>,
    children: Query<&Children>,
    meshes: Query<
        (),
        (
            With<bevy::mesh::Mesh3d>,
            Without<bevy::light::NotShadowCaster>,
        ),
    >,
    mut commands: Commands,
) {
    for (root, kind) in items.iter() {
        if !matches!(kind, RemoteEntity::Item) {
            continue;
        }
        for entity in children.iter_descendants(root) {
            if meshes.contains(entity) {
                commands.entity(entity).insert(bevy::light::NotShadowCaster);
            }
        }
    }
}

/// What [`despawn_or_die`] knows of an entity.
type DeathCheck<'w, 's> = Query<
    'w,
    's,
    (
        Has<Slain>,
        Option<&'static EntityVitals>,
        Has<Dying>,
        Option<&'static RemoteEntity>,
    ),
>;

/// Route a server despawn: entities a killing blow was seen on (or whose
/// optimistic HP hit zero) linger as corpses — [`EntityDied`] starts the
/// death animation and the `Dying` timer takes them later; everything else
/// (walked out of range) leaves the world now, and its body fades. So does a
/// player, dead or not: a dead one lies there until the server takes it away.
///
/// `try_despawn` rather than `despawn` (#430): a live server sends overlapping
/// despawns — the same unique id in two group batches, or in a group batch and
/// a `0x3016` single despawn — that one network read delivers in a single
/// frame. `NetworkEntities` only drops the id when the despawn *applies* (its
/// `NetworkId` lifecycle hook), and the `Dying` marker of the corpse branch is
/// inserted just as late, so every duplicate in that frame still resolves to
/// the live entity and queues a second despawn. That second command is
/// expected and harmless — the entity is meant to be gone — but the default
/// handler reported each one as an ECS error (59 in one 15-minute session,
/// in bursts of 8 within the same millisecond). Silencing it here keeps the
/// error channel meaningful; it is not a way to hide a wrong despawn, since
/// the first one already did exactly what the server asked.
fn despawn_or_die(
    entity: Entity,
    death_check: &DeathCheck,
    died: &mut MessageWriter<EntityDied>,
    commands: &mut Commands,
) {
    let Ok((slain, vitals, dying, kind)) = death_check.get(entity) else {
        commands.entity(entity).try_despawn();
        return;
    };
    if dying {
        return; // already a lingering corpse
    }
    let dead = slain || vitals.is_some_and(|v| v.hp == 0);
    if dead && !matches!(kind, Some(RemoteEntity::Player)) {
        died.write(EntityDied(entity));
    } else {
        commands.run_system_cached_with(fade_away, entity);
    }
}

/// The goal of one that comes into view at `here`, if it is on its way there. The
/// height is the one of `here`: whoever walks finds the ground by itself.
fn goal_of(way: &EntityMovement, here: Vec3, origin: &WorldOrigin) -> Option<Vec3> {
    if way.source == Some(1) {
        return Some(ahead_in(way.angle?, here));
    }
    let (region, x, z) = (way.dest_region?, way.dest_x?, way.dest_z?);
    let goal = server_position_to_render(region, x as f32, 0.0, z as f32, origin);
    Some(goal.with_y(here.y))
}

/// Build a Bevy entity for a parsed remote spawn: the model (from characterdata /
/// itemdata) at the server position, tagged with a [`RemoteEntity`] marker and a
/// [`NetworkId`] so later per-entity packets resolve to it. Players also attach
/// their equipment and get a [`RemoteMovement`] so `MovementResponse` can walk
/// them. Whether it `came_up` there just now, a pet and an item show.
#[allow(clippy::too_many_arguments)]
fn spawn_remote_entity(
    commands: &mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    origin: &WorldOrigin,
    entity: SpawnedEntity,
    came_up: bool,
) {
    let Tables {
        character_data: char_data,
        item_data,
        text_names: names,
        ui_strings,
        teleport,
        ..
    } = tables;
    let render = server_position_to_render(
        entity.position.region,
        entity.position.x,
        entity.position.y,
        entity.position.z,
        origin,
    );
    // Every SRO resource is placed under the LH -> RH handedness mirror
    // (`util::mesh`): map objects, dungeon props, the char-select previews and
    // every test scene already are. The in-world spawn paths were the ones
    // that migration missed, so remote players, NPCs, monsters and ground
    // items all rendered geometrically mirrored — weapon in the wrong hand,
    // asymmetric armour on the wrong side. One mirror here covers every branch
    // below, since they all place from this transform.
    let transform = mirrored(
        Transform::from_translation(render)
            .with_rotation(heading_to_render_rotation(entity.position.heading)),
    );
    // Constant across the branches: the mirror is what makes the determinant
    // negative, and the monster branch below only scales magnitudes.
    let mirror_winding = needs_winding_reversal(&transform.to_matrix());

    // Movement speeds from the spawn record's state block; items carry none.
    let speed = entity
        .state
        .as_ref()
        .map(MovementSpeed::from_state)
        .unwrap_or(MovementSpeed::DEFAULT);
    let way = entity.movement.as_ref();
    let movement = RemoteMovement {
        target: way.and_then(|way| goal_of(way, render, origin)),
        speed: speed.current(),
        // The spawn record's state block already carries the gait the server
        // has this entity in, so a monster that is strolling when it comes
        // into view starts on its walk clip instead of snapping to run (#275).
        walking: entity
            .state
            .as_ref()
            .is_some_and(|state| state.motion_state == MOTION_STATE_WALK),
    };

    match &entity.kind {
        SpawnKind::Player {
            equipment,
            avatar,
            riding_uid,
            bytes,
            stall,
            guild_after_name,
            guild_tail,
            ..
        } => {
            let Some(row) = char_data.get(&(entity.ref_id as i32)) else {
                warn!(
                    "network: no characterdata for remote player ref {}",
                    entity.ref_id
                );
                return;
            };
            let name = entity
                .name
                .clone()
                .unwrap_or_else(|| format!("player {}", entity.unique_id));
            let mut parent_cmd = commands.spawn((
                Name::from(name.clone()),
                DisplayName(name),
                RemoteEntity::Player,
                NetworkId(entity.unique_id),
                movement,
                speed,
                // Reconcile Y with the walkable surface once the region's nav
                // mesh has loaded (the server Y floats/sinks the entity).
                NeedsGroundSnap {
                    server_y: Some(transform.translation.y),
                },
                // default stance; a weapon in the equipment overrides it
                PreferredAnimationGroup("sword".to_string()),
                transform,
                BodyShape(bytes.scale),
                Visibility::default(),
            ));
            if mirror_winding {
                parent_cmd.insert(MirroredResource);
            }
            if let Some(path) = row.resource_path() {
                parent_cmd.insert(UnloadedResource(asset_server.load(path)));
            }
            // guilded players only — the nameplate's guild line
            if let Some(guild) = entity.guild.clone() {
                let crests = Crests::of_record(*guild_after_name, guild_tail);
                parent_cmd.insert((guild, GuildNumber(*guild_after_name), crests));
            }
            parent_cmd.insert((StallModel::of(row), CapeCut::of(row)));
            parent_cmd.insert((
                NameFlags(bytes.name_flags),
                BerserkLevel(bytes.berserk_level),
            ));
            // it was changing its cape when it came into view
            if bytes.outfit_seconds > 0 {
                parent_cmd.insert(OutfitChange::new(bytes.outfit_seconds, None));
            }
            // a stall that was open before its owner came into view
            if let Some((title, decoration_id)) = stall.clone() {
                parent_cmd.insert(StallOwner {
                    title,
                    decoration_id,
                });
            }
            // The body state the character already carries when they come into
            // view. Without this only somebody who toggles invisibility *while
            // on screen* would render right; anyone already invisible when they
            // walked into range would spawn solid. The state block is the same
            // one CHARACTER_DATA uses, and has always been parsed.
            if let Some(state) = entity.state.as_ref() {
                parent_cmd.insert(BodyState(state.body_state));
                if state.motion_state == MOTION_STATE_SIT {
                    parent_cmd.insert(Posture::Sits);
                }
                // one who died before it came into view
                if state.life_state == LIFE_STATE_DEAD {
                    parent_cmd.insert(Fallen);
                }
            }
            // Mounted players attach to their COS once it exists (its record
            // may come later in the same batch).
            if let Some(cos_uid) = riding_uid {
                parent_cmd.insert(crate::plugins::cos::PendingMount(*cos_uid));
            }
            let parent = parent_cmd.id();
            wear(commands, parent, bytes.pvp_cape);
            murder::mark(commands, parent, bytes.mark);
            teams::join(commands, parent, ArenaSide::from_byte(bytes.team));
            attach_character_equipment(
                commands,
                asset_server,
                tables,
                parent,
                equipment.iter().chain(avatar).copied(),
            );
        }
        SpawnKind::Structure { .. } => {
            // Teleport gate buildings have no characterdata rows (their
            // visuals are static map objects) but spawn as interactable
            // entities: create an invisible click anchor so the stone opens
            // the teleport dialog like an NPC. The dialog resolves speech via
            // the building codename (`ClientTeleport::owner_codename`).
            //
            // No `MirroredResource` here on purpose: this anchor loads no
            // resource of its own, so there is no mesh whose winding could
            // need reversing — the gate's visible stone is a map object, and
            // `map::objects` already mirrors that.
            let display = teleport
                .owner_name_key(entity.ref_id as i32)
                .and_then(|key| names.name(key))
                .unwrap_or("Teleport Gate")
                .to_string();
            commands.spawn((
                Name::from(format!("gate {}", entity.unique_id)),
                DisplayName(display),
                RemoteEntity::Npc,
                NetworkId(entity.unique_id),
                CharacterRef(entity.ref_id),
                crate::plugins::net::entities::GateVolumeNeeded,
                movement,
                speed,
                NeedsGroundSnap {
                    server_y: Some(transform.translation.y),
                },
                transform,
                Visibility::default(),
            ));
        }
        SpawnKind::Skill { skill_id, .. } => {
            commands.spawn((
                Name::from(format!("skill {skill_id} on the ground")),
                NetworkId(entity.unique_id),
                SkillObject(*skill_id),
                NeedsGroundSnap {
                    server_y: Some(transform.translation.y),
                },
                transform,
            ));
        }
        SpawnKind::Npc
        | SpawnKind::Monster { .. }
        | SpawnKind::SiegeStructure { .. }
        | SpawnKind::Guard { .. } => {
            let Some(row) = char_data.get(&(entity.ref_id as i32)) else {
                warn!(
                    "network: no characterdata for remote entity ref {}",
                    entity.ref_id
                );
                return;
            };
            let (marker, label) = match entity.kind {
                SpawnKind::Npc => (RemoteEntity::Npc, "npc"),
                // A structure of a fortress is struck like a monster: click, cursor, name
                // plate, map and target window go by the marker.
                SpawnKind::SiegeStructure { .. } => (RemoteEntity::Monster, "structure"),
                SpawnKind::Guard { .. } => (RemoteEntity::Monster, "guard"),
                _ => (RemoteEntity::Monster, "monster"),
            };
            // Localized display name from characterdata (SN_* key → textdataname),
            // falling back to the code name so the nameplate always shows something.
            let display = row
                .name_key()
                .and_then(|key| names.name(key))
                .map(str::to_string)
                .unwrap_or_else(|| row.code_name().clone());
            // Rarity is per-INSTANCE: the spawn packet byte (a normal mob can
            // spawn as a Giant/Champion variant); characterdata's column is
            // only the base-class fallback. Class 3 = unique (world boss,
            // minimap sign); bit 0x10 = party mob. Giants & co. render as the
            // base model scaled up.
            let rarity = MonsterRarity(entity.spawn_rarity.unwrap_or_else(|| row.rarity()));
            let dress = match entity.kind {
                SpawnKind::Monster { extra: Some(looks) } => dress(tables, row, looks),
                _ => None,
            };
            // Multiply rather than assign: the base scale carries the X
            // mirror, and overwriting it with a positive splat would flip
            // giants and champions back to the wrong handedness.
            let mut transform = transform;
            transform.scale *= row.scale_factor();
            // A champion of the robbers is no taller than the others.
            if matches!(marker, RemoteEntity::Monster) && dress.is_none() {
                transform.scale *= rarity.scale();
            }
            let mut cmd = commands.spawn((
                Name::from(format!("{} {}", label, entity.unique_id)),
                DisplayName(display),
                marker,
                NetworkId(entity.unique_id),
                CharacterRef(entity.ref_id),
                movement,
                speed,
                NeedsGroundSnap {
                    server_y: Some(transform.translation.y),
                },
                transform,
                Visibility::default(),
            ));
            // Summon clones reuse their base object's model (their own path is
            // `xxx`), resolved via characterdata's OrgObjCode; truly modelless
            // helpers spawn indexed but invisible rather than loading `res/xxx`.
            if mirror_winding {
                cmd.insert(MirroredResource);
            }
            let body = dress.as_ref().map_or(row, |dress| dress.body);
            let own = || char_data.model_path(body);
            if let Some(path) = shapes::model_path(entity.interaction.as_ref(), row).or_else(own) {
                load_creature(&mut cmd, asset_server, path);
            }
            // Buffs the entity already carries when it comes into view. The
            // spawn record has always parsed them (`net/reader.rs`'s
            // character-state block); nothing kept them until the target
            // window's buff row (#636) needed them. Only inserted when the
            // list is non-empty, so an unbuffed entity carries no component.
            if let Some(buffs) = entity
                .state
                .as_ref()
                .map(|state| &state.buffs)
                .filter(|buffs| !buffs.is_empty())
            {
                cmd.insert(crate::plugins::net::entities::RemoteBuffs(buffs.clone()));
            }
            if matches!(marker, RemoteEntity::Npc) {
                cmd.insert(crate::plugins::net::entities::NpcTalkOptions(
                    entity.talk_options.clone(),
                ));
            }
            if matches!(marker, RemoteEntity::Monster) {
                cmd.insert(rarity);
                if rarity.kind() == 3 {
                    cmd.insert(UniqueMonster);
                }
                if dress.is_none() {
                    cmd.insert(rarity.material_set(row));
                }
                // Live HP bar: full at spawn, updated by EntityBarsUpdate. A structure
                // comes into view as hurt as its record says.
                if let Some(max_hp) = rarity.max_hp(row) {
                    let mut vitals = EntityVitals::full(max_hp);
                    if let SpawnKind::SiegeStructure { hp, .. } = &entity.kind {
                        vitals.apply_server_hp(*hp);
                    }
                    cmd.insert(vitals);
                }
            }
            if let (SpawnKind::SiegeStructure { place, state, .. }, Some(kind)) =
                (&entity.kind, row.structure_kind())
            {
                cmd.insert(SiegeStructure::new(*place, *state, kind));
            }
            if let SpawnKind::Guard {
                guild: (number, name),
            } = &entity.kind
            {
                let tag = GuildTag {
                    name: name.clone(),
                    granted_nick: String::new(),
                };
                cmd.insert((PostedGuard, tag, GuildNumber(*number)));
            }
            if let Some(dress) = dress {
                // default stance; a weapon overrides it
                cmd.insert(PreferredAnimationGroup("sword".to_string()));
                let robber = cmd.id();
                let wears = dress.wears.into_iter().map(|item| (item, 0));
                attach_character_equipment(commands, asset_server, tables, robber, wears);
            }
        }
        SpawnKind::Cos {
            kind,
            pet_name,
            owner_name,
            owner_uid,
            owner_bytes,
        } => {
            let job = owner_bytes.and_then(|(job, ..)| Job::from_wire(job));
            let cos = crate::plugins::cos::spawn::spawn_cos_entity(
                commands,
                asset_server,
                char_data,
                Some(names),
                Some(ui_strings),
                crate::plugins::cos::spawn::CosSpawnParams {
                    ref_id: entity.ref_id,
                    unique_id: entity.unique_id,
                    kind: *kind,
                    pet_name: pet_name.clone(),
                    // A mercenary has its owner's guild over its head instead.
                    owner_name: owner_name.clone().filter(|_| !kind.is_mercenary()),
                    suit: job.map(WornSuit),
                    owner_uid: *owner_uid,
                    transform,
                    movement,
                    speed,
                },
            );
            if let (Some(cos), true) = (cos, kind.is_mercenary()) {
                dress_mercenary(commands, asset_server, tables, cos, &entity);
            }
            if let (Some(cos), Some((_, Some(mark), _))) = (cos, *owner_bytes) {
                murder::mark(commands, cos, mark);
            }
            if let (Some(cos), true) = (cos, came_up && kind.is_pet()) {
                let called = crate::plugins::cos::appear::JustCalled;
                commands.entity(cos).insert(called);
            }
            if cos.is_none() {
                warn!("network: no characterdata for COS ref {}", entity.ref_id);
            }
        }
        SpawnKind::Item {
            amount,
            owner,
            name,
            ..
        } => {
            // Items don't move, so no RemoteMovement. Ground drops render the
            // itemdata *drop* model (gold piles / category drop bags) rather
            // than the inventory model, which is "xxx" for etc items; when a
            // row has neither, still index it (bare marker) for pickup.
            let row = item_data.get(&(entity.ref_id as i32));
            let resource =
                row.and_then(|row| row.drop_resource_path().or_else(|| row.resource_path()));
            let display = match row {
                Some(row) => ground_item::label(row, *amount, name.as_deref(), names),
                None => format!("item {}", entity.ref_id),
            };
            let mut cmd = commands.spawn((
                Name::from(format!("item {}", entity.unique_id)),
                RemoteEntity::Item,
                NetworkId(entity.unique_id),
                DisplayName(display),
                // The spawn record's rarity byte, the only wire source for the
                // hover label's colour (a drop has no item body — see
                // [`DropRarity`]).
                DropRarity(entity.spawn_rarity.unwrap_or(0)),
                Loot {
                    ref_id: entity.ref_id,
                    kept_for: *owner,
                },
                NeedsGroundSnap {
                    server_y: Some(transform.translation.y),
                },
                transform,
                Visibility::default(),
            ));
            if mirror_winding {
                cmd.insert(MirroredResource);
            }
            if let Some(path) = resource {
                let model = asset_server.load(path);
                if came_up && row.is_some_and(|row| row.is_gold()) {
                    cmd.insert(dropped::falling_gold(asset_server, model));
                } else {
                    cmd.insert(UnloadedResource(model));
                }
            }
            if came_up {
                cmd.insert(JustDropped);
            }
            let item_entity = cmd.id();
            drop(cmd);
            // Rare ("Seal of …") drops carry a looping sparkle/light pillar,
            // and their hover label reads gold — one decision point for both.
            if let Some(row) = row.filter(|row| row.is_rare()) {
                commands.entity(item_entity).insert(SealDrop);
                commands.attach_effect(
                    asset_server.load(rare::drop_effect_path(row)),
                    item_entity,
                    Transform::IDENTITY,
                );
            }
        }
    }
}

/// Despawn the game scene's camera, player and loading overlay, and drop the
/// join-flow resources, so a later re-entry starts clean.
fn cleanup_game_scene(
    mut commands: Commands,
    cameras: Query<Entity, With<PlayerCamera>>,
    players: Query<Entity, With<Player>>,
    overlay: Query<Entity, With<GameLoadingOverlay>>,
    remotes: Query<Entity, Spawned>,
) {
    for entity in cameras
        .iter()
        .chain(players.iter())
        .chain(overlay.iter())
        .chain(remotes.iter())
    {
        // The chained sets can overlap, and `despawn` is recursive over
        // children, so an entity may already be queued for despawn (#430).
        commands.entity(entity).try_despawn();
    }
    commands.remove_resource::<JoiningCharacter>();
    commands.remove_resource::<PendingWorldJoin>();
}

#[cfg(test)]
mod test {
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::entity_spawn::{RefResolver, RefType};
    use packets::agent::pet::CosKind;
    use packets::agent::prelude::{
        GroupEntitySpawnBegin, GroupEntitySpawnData, GroupEntitySpawnEnd, GROUP_DESPAWN,
        GROUP_SPAWN,
    };

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::net::connection::SilkroadConnection;
    use crate::net::out::queued;
    use crate::plugins::cos::{ActiveCosList, CosStatus, RiderState};
    use crate::plugins::map::terrain::TerrainId;

    /// 0x34A5 drops a body left from an earlier stream, as the original
    /// resets its buffer, and runs before 0x3013 when both land in one frame,
    /// so the new body survives.
    #[test]
    fn character_data_begin_resets_the_buffer_before_the_body() {
        let mut app = App::new();
        app.add_message::<CharacterDataBegin>()
            .add_message::<CharacterDataBody>()
            .insert_resource(LocalPlayer {
                pending_character_data: Some(Bytes::from_static(b"stale")),
                ..default()
            })
            .add_systems(
                Update,
                (
                    on_character_data_begin.before(on_character_data),
                    on_character_data,
                ),
            );
        app.world_mut().write_message(CharacterDataBegin);
        app.update();
        assert_eq!(
            app.world().resource::<LocalPlayer>().pending_character_data,
            None
        );

        app.world_mut().write_message(CharacterDataBegin);
        app.world_mut().write_message(CharacterDataBody {
            raw: Bytes::from_static(b"new"),
        });
        app.update();
        assert_eq!(
            app.world().resource::<LocalPlayer>().pending_character_data,
            Some(Bytes::from_static(b"new"))
        );
    }

    /// #628: the world-entry overlay used to invent an English caption
    /// string exactly where the original bakes the 144x20 `nowloading.ddj`
    /// art, and drew no frame at all. It now goes through
    /// `loading_screen::spawn_loading_chrome`, so pin both halves: the overlay
    /// is art only, and it carries the authored chrome.
    #[test]
    fn the_world_entry_overlay_is_art_only_and_carries_the_shared_chrome() {
        let mut app = App::new();
        // TaskPoolPlugin first: the overlay's `asset_server.load()` calls
        // spawn IO tasks, and without the pools bevy_tasks panics before any
        // assertion here can run.
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>();
        app.world_mut().spawn(Camera2d);
        app.world_mut()
            .run_system_once(spawn_game_loading_overlay)
            .expect("spawn_game_loading_overlay failed");

        let mut overlays = app
            .world_mut()
            .query_filtered::<Entity, With<GameLoadingOverlay>>();
        let root = overlays.iter(app.world()).next().expect("no overlay");
        assert!(
            app.world().get::<Pickable>(root).is_none(),
            "a click goes through the overlay"
        );

        let mut images = 0usize;
        let mut stack = vec![root];
        while let Some(entity) = stack.pop() {
            assert!(
                app.world().get::<Text>(entity).is_none(),
                "the overlay substitutes text for the nowloading art"
            );
            if app.world().get::<ImageNode>(entity).is_some() {
                images += 1;
            }
            if let Some(children) = app.world().get::<Children>(entity) {
                stack.extend(children.iter());
            }
        }
        // background + loading_form frame + gauge fill + nowloading caption
        assert_eq!(images, 4, "overlay art parts");
    }

    /// Boots just enough of an app to hold a real world-entry overlay: the
    /// asset pools the chrome's `load()` calls need, a `Camera2d` for
    /// `UiTargetCamera`, and the resources the dismissal reads.
    fn overlay_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<Time>()
        .init_resource::<LocalPlayer>()
        .insert_resource(crate::plugins::config::tests::example_config());
        app.world_mut().spawn(Camera2d);
        app.world_mut()
            .run_system_once(spawn_game_loading_overlay)
            .expect("spawn_game_loading_overlay failed");
        app
    }

    /// The two non-terrain gates, satisfied: a player whose body wrapper has
    /// streamed in, and a completed self-spawn stream (with no
    /// `AgentConnection` spawned, `stream_ready` would hold anyway).
    fn satisfy_player_and_stream(app: &mut App) {
        let player = (Player::new(), GlobalTransform::default());
        let player = app.world_mut().spawn(player).id();
        app.world_mut()
            .spawn((SpawnedFromResource(Handle::default()), ChildOf(player)));
        app.world_mut()
            .resource_mut::<LocalPlayer>()
            .stream_complete = true;
    }

    /// Spawn `n` regions in the shape `load_terrain_objects_system` leaves them
    /// in once they finish: the load state *removed*, not `Completed`.
    fn spawn_finished_regions(app: &mut App, n: u16) {
        for i in 0..n {
            app.world_mut().spawn(Terrain(TerrainId(i)));
        }
    }

    fn run_one_frame(app: &mut App, delta: Duration) {
        app.world_mut().resource_mut::<Time>().advance_by(delta);
        app.world_mut()
            .run_system_once(dismiss_loading_overlay_when_ready)
            .expect("dismiss_loading_overlay_when_ready failed");
    }

    fn overlay_is_up(app: &mut App) -> bool {
        let mut overlays = app
            .world_mut()
            .query_filtered::<Entity, With<GameLoadingOverlay>>();
        overlays.iter(app.world()).next().is_some()
    }

    /// Width of the gauge fill, as a percentage.
    fn gauge_percent(app: &mut App) -> f32 {
        let mut fills = app
            .world_mut()
            .query_filtered::<&Node, With<LoadingProgress>>();
        let widths: Vec<Val> = fills.iter(app.world()).map(|node| node.width).collect();
        assert_eq!(widths.len(), 1, "exactly one gauge fill in the scene");
        match widths[0] {
            Val::Percent(p) => p,
            other => panic!("the gauge fill is not sized in percent: {other:?}"),
        }
    }

    /// The regression. A region that has finished carries **no**
    /// `TerrainLoadState` at all — `load_terrain_objects_system` removes it one
    /// poll after `Completed` to disarm the per-frame polling — and it loses
    /// `PreloadedTerrain` even earlier, on the first `load_terrain_dynamically`
    /// run. The old check filtered on both, so its query emptied within a
    /// couple of frames of scene entry and `terrain_ready` could never be true
    /// again: every world entry sat behind the overlay for the full 30 s
    /// safety net with all its packets long since arrived.
    #[test]
    fn a_finished_region_that_dropped_its_load_state_counts_as_ready() {
        let mut app = overlay_app();
        satisfy_player_and_stream(&mut app);
        spawn_finished_regions(&mut app, 4);

        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(
            !overlay_is_up(&mut app),
            "the overlay is still up after every region finished"
        );

        // control: one region still building holds it up, on a fresh app so the
        // 16 ms above cannot be confused for the safety net
        let mut app = overlay_app();
        satisfy_player_and_stream(&mut app);
        spawn_finished_regions(&mut app, 3);
        app.world_mut().spawn((
            Terrain(TerrainId(9)),
            TerrainLoadState::BuildingMeshes {
                next_group: 0,
                group_size: 6,
            },
        ));
        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(
            overlay_is_up(&mut app),
            "the overlay lifted while a region was still building"
        );
    }

    /// A house next to the player holds the picture. One far away does not, and
    /// neither does one whose file is not there.
    #[test]
    fn the_overlay_waits_for_the_models_around_the_player() {
        let mut app = overlay_app();
        app.init_asset::<SroResource>();
        satisfy_player_and_stream(&mut app);
        spawn_finished_regions(&mut app, 4);
        let server = app.world().resource::<AssetServer>().clone();
        let missing: Handle<SroResource> = server.load("missing.bsr");
        let mut model = |file: &Handle<SroResource>, x: f32| {
            let place = GlobalTransform::from_xyz(x, 0.0, 0.0);
            let model = (UnloadedResource(file.clone()), place);
            app.world_mut().spawn(model).id()
        };
        model(&missing, 0.0);
        model(&Handle::default(), SURROUNDINGS);
        let house = model(&Handle::default(), 0.0);
        while !server.load_state(&missing).is_failed() {
            app.update();
        }

        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(overlay_is_up(&mut app), "the overlay lifted onto no house");
        app.world_mut().despawn(house);
        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(!overlay_is_up(&mut app), "the overlay waits for nothing");
    }

    /// With `scenes.soft_transitions` the lifted overlay fades out and lets
    /// clicks through meanwhile; without, it goes in the same frame.
    #[test]
    fn a_lifted_overlay_fades_out_or_goes_at_once() {
        for soft in [true, false] {
            let mut app = overlay_app();
            app.world_mut()
                .resource_mut::<ClientConfig>()
                .scenes
                .soft_transitions = soft;
            satisfy_player_and_stream(&mut app);
            spawn_finished_regions(&mut app, 4);
            let mut overlays = app
                .world_mut()
                .query_filtered::<Entity, With<GameLoadingOverlay>>();
            let root = overlays.iter(app.world()).next().expect("no overlay");

            run_one_frame(&mut app, Duration::from_millis(16));
            assert!(!overlay_is_up(&mut app), "soft={soft}");
            assert_eq!(app.world().get_entity(root).is_ok(), soft);
            assert_eq!(app.world().get::<FadeOut>(root).is_some(), soft);
            if soft {
                assert_eq!(app.world().get::<Pickable>(root), Some(&Pickable::IGNORE));
            }
        }
    }

    /// Right after a teleport the regions left behind are still there, all of
    /// them done. Only the one the server named lifts the overlay.
    #[test]
    fn after_a_teleport_the_overlay_waits_for_the_region_it_leads_to() {
        let mut app = overlay_app();
        app.world_mut().spawn(AgentConnection);
        satisfy_player_and_stream(&mut app);
        spawn_finished_regions(&mut app, 4);
        let up = |app: &mut App, region: u16, unread: Option<Bytes>| {
            let mut local = app.world_mut().resource_mut::<LocalPlayer>();
            local.region = Some(region);
            local.pending_character_data = unread;
            run_one_frame(app, Duration::from_millis(16));
            overlay_is_up(app)
        };

        let unread = Bytes::from_static(b"new");
        assert!(up(&mut app, 0, Some(unread)), "nobody has moved the player");
        assert!(up(&mut app, 9, None), "only the old regions are there");
        let leaving = (Terrain(TerrainId(9)), RegionUnloading);
        app.world_mut().spawn(leaving);
        assert!(up(&mut app, 9, None), "the region is on its way out");
        app.world_mut().spawn(Terrain(TerrainId(9)));
        assert!(!up(&mut app, 9, None), "the overlay waits for nothing");
    }

    /// No terrain spawned at all is the *opposite* of ready — it means
    /// `preload_starting_area` has not run yet, or bailed on an unresolved
    /// `.mfo`. Only the safety net may lift the overlay then.
    #[test]
    fn an_empty_world_is_not_ready() {
        let mut app = overlay_app();
        satisfy_player_and_stream(&mut app);

        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(overlay_is_up(&mut app), "the overlay lifted onto no world");

        run_one_frame(&mut app, Duration::from_secs_f32(MAX_WAIT_SECS));
        assert!(!overlay_is_up(&mut app), "the safety net did not fire");
    }

    /// In a dungeon no terrain is spawned: the overlay waits for the floor under
    /// the player.
    #[test]
    fn a_dungeon_is_ready_once_the_player_has_a_floor() {
        let mut app = overlay_app();
        satisfy_player_and_stream(&mut app);
        let root = app.world_mut().spawn_empty().id();
        app.insert_resource(ActiveDungeon {
            region_id: 0x8001,
            root,
            dof: Handle::default(),
            current_block: None,
        });
        app.insert_resource(PendingArrivalSnap {
            center: Vec3::ZERO,
            attempts: 0,
        });
        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(overlay_is_up(&mut app), "the overlay lifted onto no floor");

        app.world_mut().remove_resource::<PendingArrivalSnap>();
        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(!overlay_is_up(&mut app), "the overlay waits for terrain");
    }

    /// A place in a dungeon goes out to the server as one comes in.
    #[test]
    fn a_place_in_a_dungeon_is_told_in_its_own_coordinates() {
        let (origin, place) = (WorldOrigin::default(), (0x8001, -20_000.5, 140.0, 1419.0));
        let (region, x, y, z) = place;
        let render = server_position_to_render(region, x, y, z, &origin);
        assert_eq!(dungeon_to_server_position(region, render, &origin), place);
    }

    /// The timer used to be a `Local<f32>`, which survives the scene exit. Once
    /// the first entry had left it at the 30 s cap, the *next* entry's overlay
    /// was dismissed on its very first frame, dropping the player into an
    /// unbuilt world. It now lives on the overlay entity, which is spawned
    /// fresh on entry and despawned by `cleanup_game_scene`.
    #[test]
    fn a_second_world_entry_does_not_inherit_the_first_entrys_timer() {
        let mut app = overlay_app();
        // nothing is ready, so this runs out the whole safety net
        run_one_frame(&mut app, Duration::from_secs_f32(MAX_WAIT_SECS + 1.0));
        assert!(!overlay_is_up(&mut app), "the safety net did not fire");

        // a second entry into the scene: a fresh overlay, same app
        app.world_mut()
            .run_system_once(spawn_game_loading_overlay)
            .expect("spawn_game_loading_overlay failed");
        run_one_frame(&mut app, Duration::from_millis(16));
        assert!(
            overlay_is_up(&mut app),
            "the second entry's overlay inherited the first entry's timer"
        );
    }

    /// The gauge reports the three gates the dismissal waits on: the
    /// self-spawn stream, the player's body, and the terrain's own completion
    /// fraction (the one that takes real time).
    #[test]
    fn the_gauge_fills_from_the_readiness_gates() {
        let mut app = overlay_app();
        assert_eq!(gauge_percent(&mut app), 0.0, "the gauge starts empty");

        // stream ready (no agent connection), no player body, 2 of 4 regions
        // done -> (1 + 0 + 0.5 + 0) / 4
        spawn_finished_regions(&mut app, 2);
        for i in 0..2 {
            app.world_mut()
                .spawn((Terrain(TerrainId(100 + i)), TerrainLoadState::LoadedMeshes));
        }
        run_one_frame(&mut app, Duration::from_millis(16));
        let filled = gauge_percent(&mut app);
        assert!(
            (filled - 37.5).abs() < 0.01,
            "gauge at {filled}%, expected 37.5%"
        );
        assert!(
            overlay_is_up(&mut app),
            "the overlay lifted at half progress"
        );
    }

    /// `rearm_object_passes_on_region_unload` puts completed regions back to
    /// `LoadedMeshes` whenever a neighbour unloads — which happens during the
    /// world-origin re-anchor onto the server's spawn. That is a dip in the
    /// completion count, and a gauge that walks backwards reads as broken, so
    /// the overlay keeps a high-water mark.
    #[test]
    fn the_gauge_does_not_walk_backwards_when_a_region_is_re_armed() {
        let mut app = overlay_app();
        // the player body never arrives, so the overlay stays up throughout
        app.world_mut().spawn(Player::new());
        spawn_finished_regions(&mut app, 2);
        let rearmable = app.world_mut().spawn(Terrain(TerrainId(200))).id();

        run_one_frame(&mut app, Duration::from_millis(16));
        let high_water = gauge_percent(&mut app);
        // stream + terrain, no player body -> 2/4
        assert!(
            (high_water - 50.0).abs() < 0.01,
            "gauge at {high_water}%, expected 50%"
        );

        app.world_mut()
            .entity_mut(rearmable)
            .insert(TerrainLoadState::LoadedMeshes);
        run_one_frame(&mut app, Duration::from_millis(16));
        assert_eq!(
            gauge_percent(&mut app),
            high_water,
            "the gauge walked backwards on a re-armed region"
        );
    }

    #[derive(Resource)]
    struct DespawnTarget(Entity);

    /// Bevy reports a failed command through the `log` crate
    /// (`bevy_ecs::error::handler::warn` -> `log::warn!`), NOT through
    /// `tracing` directly — a tracing-only collector sees nothing, which is
    /// what made the first attempt at this test a false green. So capture the
    /// `log` records themselves. No other test in this binary installs a
    /// logger (`LogPlugin` is only wired in `netcheck`/`main`).
    struct CapturedLog;

    static CAPTURED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static LOGGER: OnceLock<()> = OnceLock::new();

    impl log::Log for CapturedLog {
        fn enabled(&self, _metadata: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            let message = record.args().to_string();
            if message.contains("Encountered an error in command") {
                CAPTURED.lock().expect("capture poisoned").push(message);
            }
        }
        fn flush(&self) {}
    }

    fn captured_command_errors(run: impl FnOnce()) -> Vec<String> {
        LOGGER.get_or_init(|| {
            log::set_boxed_logger(Box::new(CapturedLog)).expect("no other logger in this binary");
            log::set_max_level(log::LevelFilter::Trace);
        });
        CAPTURED.lock().expect("capture poisoned").clear();
        run();
        CAPTURED.lock().expect("capture poisoned").clone()
    }

    /// Ask [`despawn_or_die`] to remove the same entity twice in one frame —
    /// exactly what the live server produces when a unique id shows up in two
    /// group despawn batches, or in a batch and a `0x3016`, inside one network
    /// read (#430: 59 such errors in a 15-minute session, in bursts of 8 in
    /// the same millisecond). The first half of the test is the control: the
    /// plain `despawn` reports that duplicate, which is the error the issue
    /// counted. The second half is the fix: through `despawn_or_die` the same
    /// duplicate reports nothing, and the entity is still gone.
    ///
    /// Both halves live in one test because the log capture is process-global.
    /// `run_system_once` applies the commands inline, so the capture is not
    /// racing a frame.
    #[test]
    fn a_repeated_server_despawn_is_not_reported_as_an_error() {
        fn plain_despawn_twice(target: Res<DespawnTarget>, mut commands: Commands) {
            commands.entity(target.0).despawn();
            commands.entity(target.0).despawn();
        }
        fn despawn_twice(
            target: Res<DespawnTarget>,
            death_check: DeathCheck,
            mut died: MessageWriter<EntityDied>,
            mut commands: Commands,
        ) {
            despawn_or_die(target.0, &death_check, &mut died, &mut commands);
            despawn_or_die(target.0, &death_check, &mut died, &mut commands);
        }

        let mut world = World::new();
        let entity = world.spawn_empty().id();
        world.insert_resource(DespawnTarget(entity));
        let control = captured_command_errors(|| {
            world
                .run_system_once(plain_despawn_twice)
                .expect("system runs and its commands are applied");
        });
        assert_eq!(
            control.len(),
            1,
            "control: the plain despawn reports the duplicate — {control:?}"
        );

        let mut world = World::new();
        world.init_resource::<Messages<EntityDied>>();
        let entity = world.spawn_empty().id();
        world.insert_resource(DespawnTarget(entity));
        let reported = captured_command_errors(|| {
            world
                .run_system_once(despawn_twice)
                .expect("system runs and its commands are applied");
        });

        assert!(
            world.get_entity(entity).is_err(),
            "the entity is gone after the first despawn"
        );
        assert!(
            reported.is_empty(),
            "the duplicate despawn was reported: {reported:?}"
        );
    }

    /// A dead player the server takes away is gone at once. A monster a killing blow
    /// was seen on stays as a corpse.
    #[test]
    fn a_dead_player_leaves_no_corpse() {
        fn despawn(
            target: Res<DespawnTarget>,
            death_check: DeathCheck,
            mut died: MessageWriter<EntityDied>,
            mut commands: Commands,
        ) {
            despawn_or_die(target.0, &death_check, &mut died, &mut commands);
        }
        for (kind, stays) in [(RemoteEntity::Player, false), (RemoteEntity::Monster, true)] {
            let mut world = World::new();
            world.init_resource::<Messages<EntityDied>>();
            let entity = world.spawn((kind, Slain)).id();
            world.insert_resource(DespawnTarget(entity));
            world.run_system_once(despawn).expect("the system runs");
            assert_eq!(world.get_entity(entity).is_ok(), stays);
        }
    }

    /// The world after `entity` came into view.
    fn in_view(tables: Tables, entity: SpawnedEntity) -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ));
        app.world_mut()
            .run_system_once(move |mut commands: Commands, assets: Res<AssetServer>| {
                spawn_remote_entity(
                    &mut commands,
                    &assets,
                    &tables,
                    &WorldOrigin::default(),
                    entity.clone(),
                    false,
                );
            })
            .expect("the spawn runs");
        app
    }

    /// The record of a champion, and the table with its row: 1031 `MaxHP`, and 80 percent
    /// of the size of its model.
    fn champion() -> (Tables, SpawnedEntity) {
        const REF: u32 = 1;
        let mut row = vec![String::from("0"); 105];
        row[2] = "MOB_CH_CHAKJI".to_string();
        (row[4], row[52]) = ("xxx".to_string(), "xxx".to_string()); // no model
        row[48] = "80".to_string(); // Scale, in percent
        row[59] = "1031".to_string(); // MaxHP
        let rows = [(REF as i32, crate::assets::textdata::test_row(row))];
        let tables = Tables {
            character_data: crate::plugins::textdata::ClientCharacterData::from_table(
                CharacterData(rows.into_iter().collect()),
            ),
            ..default()
        };
        let champion = SpawnedEntity {
            ref_id: REF,
            unique_id: 7,
            position: packets::agent::character_data::SpawnPosition {
                region: 0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                heading: 0,
            },
            name: None,
            guild: None,
            movement: None,
            state: None,
            spawn_rarity: Some(1),
            talk_options: Vec::new(),
            interaction: None,
            kind: SpawnKind::Monster { extra: None },
        };
        (tables, champion)
    }

    /// A champion's HP bar starts at twice its row's `MaxHP`. The numbers are
    /// a captured champion's: a rarity-0 row of 1031 `MaxHP`, spawned with
    /// byte 1, whose select answer carried 2062 HP [V capture, peer vSRO].
    /// The row's own column says 0, so only the spawn's byte gives the factor.
    /// It is half again as big as its row says [F OpenVSRO, e404152d5].
    #[test]
    fn a_champion_has_more_hp_and_is_bigger_than_its_row_says() {
        let (tables, champion) = champion();
        let mut app = in_view(tables, champion);
        let mut monsters = app.world_mut().query::<(&EntityVitals, &Transform)>();
        let (vitals, at) = monsters
            .single(app.world())
            .expect("one monster with vitals");
        assert_eq!((vitals.hp, vitals.max_hp), (2062, 2062));
        assert!((at.scale.y - 1.2).abs() < 1e-6, "{}", at.scale.y);
    }

    /// One that is on its way when it comes into view walks on.
    #[test]
    fn who_comes_into_view_on_its_way_walks_on() {
        let bound_for = |way: EntityMovement| {
            let (tables, mut monster) = champion();
            monster.movement = Some(way);
            let mut app = in_view(tables, monster);
            let mut walks = app.world_mut().query::<&RemoteMovement>();
            walks.single(app.world()).expect("one monster").target
        };
        let to_the_next_region = EntityMovement {
            has_destination: true,
            dest_region: Some(0x0001),
            dest_x: Some(20),
            dest_y: Some(0xFFB3),
            dest_z: Some(30),
            ..default()
        };
        let goal = Vec3::new(-1940.0, 0.0, 30.0);
        assert_eq!(bound_for(to_the_next_region), Some(goal));
        let north = |source| EntityMovement {
            source: Some(source),
            angle: Some(0x4000),
            ..default()
        };
        assert_eq!(bound_for(north(0)), None);
        let goal = bound_for(north(1)).expect("it goes on in that direction");
        assert!(goal.z > 100_000.0 && goal.x.abs() < 1.0, "{goal}");
    }

    /// Sent off in a direction, the character and anyone else walk on until they are told
    /// to stand.
    #[test]
    fn a_direction_leads_on() {
        let mut app = App::new();
        app.add_message::<MovementResponse>()
            .init_resource::<NetworkEntities>()
            .init_resource::<WorldOrigin>()
            .init_resource::<ActiveAttack>()
            .init_resource::<EquippedWeapon>()
            .init_resource::<PlayerCommands>()
            .insert_resource(LocalPlayer {
                unique_id: Some(1),
                ..default()
            })
            .add_systems(Update, on_movement_response);
        let here = Transform::from_xyz(5.0, 2.0, 7.0);
        app.world_mut().spawn((Player, NetworkId(1), here));
        let other = (NetworkId(2), RemoteMovement::default(), here);
        let other = app.world_mut().spawn(other).id();
        let mut sent_west = |moving| {
            for unique_id in [1, 2] {
                app.world_mut().write_message(MovementResponse {
                    unique_id,
                    angle: 0x8000,
                    moving,
                    ..default()
                });
            }
            app.update();
            let own = app.world().resource::<PlayerCommands>().move_destination();
            [
                own,
                app.world().get::<RemoteMovement>(other).unwrap().target,
            ]
        };
        for goal in sent_west(true) {
            let way = goal.expect("it goes on in that direction") - here.translation;
            // The client mirrors x.
            assert!(way.x > 100_000.0 && way.z.abs() < 1.0, "{way}");
        }
        assert_eq!(sent_west(false), [None, None]);
    }

    /// One that is shown a little off its place goes on undisturbed. Further off it is put
    /// there, and still goes where it was going.
    #[test]
    fn who_is_shown_far_from_its_place_is_put_there() {
        let mut app = App::new();
        app.add_message::<EntityPositionUpdate>()
            .init_resource::<NetworkEntities>()
            .init_resource::<WorldOrigin>()
            .add_systems(Update, on_entity_position_update);
        let target = Some(Vec3::new(-900.0, 0.0, 0.0));
        let walk = RemoteMovement {
            target,
            ..default()
        };
        let body = (NetworkId(2), walk, Transform::default());
        let body = app.world_mut().spawn(body).id();
        let shown = [50.0, 51.0, 60.0].map(|x| {
            app.world_mut().write_message(EntityPositionUpdate {
                region: 0,
                x,
                y: 0.0,
                z: 0.0,
                heading: 0,
                unique_id: 2,
            });
            app.update();
            let body = app.world().entity(body);
            assert_eq!(body.get::<RemoteMovement>().unwrap().target, target);
            body.get::<Transform>().unwrap().translation.x
        });
        // The client mirrors x.
        assert_eq!(shown, [0.0, -51.0, -51.0]);
    }

    /// What goes out when the player, on foot or on `mount`, is sent `off` from where it is.
    fn asked_for(off: Vec3, mount: Option<u32>) -> Vec<(u16, Vec<u8>)> {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut world = World::new();
        world.spawn((connection, AgentConnection));
        world.init_resource::<WorldOrigin>();
        world.init_resource::<Messages<PlayerMoveOrder>>();
        world.insert_resource(RiderState(mount));
        let horse = |unique_id| CosStatus {
            unique_id,
            ref_id: 2137,
            kind: CosKind::Vehicle,
            name: None,
            hp: 100,
            hp_max: 100,
            local_only: false,
        };
        world.insert_resource(ActiveCosList(mount.map(horse).into_iter().collect()));
        // 400 into the sixth region both ways; the client mirrors x
        let here = Vec3::new(-10_000.0, 0.0, 10_000.0);
        world.spawn((Player, Transform::from_translation(here)));
        world.write_message(PlayerMoveOrder(here + off));
        let sent = world.run_system_once(send_movement_request);
        sent.expect("the system runs");
        queued::<AgentConnection>(&mut world)
    }

    #[test]
    fn a_place_out_of_reach_is_asked_for_as_a_direction() {
        let place = |region_z, z| MovementRequest::ToLocation {
            region: region_id(5, region_z),
            x: 400,
            y: 0,
            z,
        };
        let north = MovementRequest::ToAngle { angle: 0x4000 };
        for (off, request) in [
            (1000.0, place(5, 1400)),
            (3000.0, place(6, 1480)),
            (4000.0, north),
        ] {
            let request = Bytes::from(request).to_vec();
            assert_eq!(asked_for(Vec3::Z * off, None), [(0x7021, request)]);
        }
        let west = PetActionRequest::MovementToAngle {
            pet_unique_id: 7,
            angle: 0x8000,
        };
        let west = Bytes::from(west).to_vec();
        assert_eq!(asked_for(Vec3::X * 4000.0, Some(7)), [(0x70C5, west)]);
    }

    /// A mercenary shows the guild of its owner as a player does, and not the owner's name
    /// beside its own.
    #[test]
    fn a_mercenary_has_the_guild_of_its_owner_over_its_head() {
        const SOLDIER: u32 = 1;
        const OWNER: u32 = 2;
        let character = |type_ids: [&str; 4]| {
            let mut row = vec![String::from("0"); 105];
            (row[4], row[52]) = ("xxx".to_string(), "xxx".to_string()); // no model
            for (column, id) in (9..).zip(type_ids) {
                row[column] = id.to_string();
            }
            crate::assets::textdata::test_row(row)
        };
        let rows = [
            (SOLDIER as i32, character(["1", "2", "3", "5"])),
            (OWNER as i32, character(["1", "1", "0", "0"])),
        ];
        let tables = Tables {
            character_data: crate::plugins::textdata::ClientCharacterData::from_table(
                CharacterData(rows.into_iter().collect()),
            ),
            ..default()
        };
        let mercenary = SpawnedEntity {
            ref_id: SOLDIER,
            spawn_rarity: None,
            kind: SpawnKind::Cos {
                kind: CosKind::Fellow,
                pet_name: None,
                owner_name: Some("OpenRoad".to_string()),
                owner_bytes: Some((4, Some(0), Some(OWNER))),
                owner_uid: Some(1),
            },
            ..champion().1
        };
        let mut app = in_view(tables, mercenary);
        let mut plates = app
            .world_mut()
            .query::<(&GuildTag, Option<&crate::plugins::cos::CosOwner>)>();
        let (guild, owner) = plates.single(app.world()).expect("the mercenary");
        assert_eq!(guild.name, "OpenRoad");
        assert!(owner.is_none());
    }

    /// What a skill leaves on the ground has the uid its despawn names, and
    /// says of which skill it is.
    #[test]
    fn what_a_skill_leaves_on_the_ground_spawns() {
        let (_, champion) = champion();
        let circle = SpawnedEntity {
            ref_id: packets::agent::entity_spawn::NO_MODEL,
            unique_id: 9,
            spawn_rarity: None,
            kind: SpawnKind::Skill {
                unknown: 0x54,
                skill_id: 155,
            },
            ..champion
        };
        let mut app = in_view(Tables::default(), circle);
        let mut objects = app.world_mut().query::<(&NetworkId, &SkillObject)>();
        let (uid, skill) = objects.single(app.world()).expect("one object");
        assert_eq!((uid.0, skill.0), (9, 155));
    }

    /// The flat 80 this classifier replaced, reproduced exactly for the
    /// unarmed/melee reach — the change is meant to generalise the rule, not
    /// to move the melee case.
    #[test]
    fn the_melee_classification_radius_is_unchanged() {
        use crate::plugins::combat::ATTACK_GAP_STOP;

        assert!(is_attack_approach(79.9, ATTACK_GAP_STOP));
        assert!(!is_attack_approach(80.1, ATTACK_GAP_STOP));
    }

    /// The defect: a bow approach stops ~160 out, so a flat 80 called it
    /// ordinary travel — neither projecting it onto our line to the monster
    /// nor letting the "already inside the ring, hold position" branch run,
    /// which is the branch that actually parks a bow user.
    #[test]
    fn a_bow_approach_is_classified_as_an_approach() {
        use crate::plugins::combat::ATTACK_GAP_STOP;

        assert!(is_attack_approach(170.0, 180.0));
        assert!(
            !is_attack_approach(170.0, ATTACK_GAP_STOP),
            "this is what it used to do"
        );
    }

    #[test]
    fn distant_travel_during_an_engagement_is_still_travel() {
        assert!(!is_attack_approach(400.0, 180.0));
    }

    const GATE: u32 = 2094;

    /// Tables that know one gate building and nothing else.
    struct OneGate;

    impl RefResolver for OneGate {
        fn resolve(&self, ref_id: u32) -> RefType {
            if ref_id == GATE {
                RefType::Structure
            } else {
                RefType::Unknown
            }
        }
        fn item_is_equipment(&self, _: u32) -> bool {
            false
        }
        fn item_is_suit(&self, _: u32) -> bool {
            false
        }
        fn skill_is_aura(&self, _: u32) -> bool {
            false
        }
    }

    /// A gate-building record, the one of fixed width (36 bytes): ref id,
    /// unique id, then position and tail, left zero.
    fn gate(uid: u32) -> Vec<u8> {
        let mut record = GATE.to_le_bytes().to_vec();
        record.extend_from_slice(&uid.to_le_bytes());
        record.resize(36, 0);
        record
    }

    /// The packets of one group whose data the server sent in `parts`.
    fn group(kind: u8, count: u16, parts: &[&[u8]]) -> Vec<Packet> {
        let mut packets = vec![Packet::GroupEntitySpawnBegin(GroupEntitySpawnBegin {
            kind,
            count,
        })];
        packets.extend(parts.iter().map(|part| {
            Packet::GroupEntitySpawnData(GroupEntitySpawnData {
                raw: Bytes::copy_from_slice(part),
            })
        }));
        packets.push(Packet::GroupEntitySpawnEnd(GroupEntitySpawnEnd));
        packets
    }

    /// Read the packets as `on_group_spawn` does: the unique ids each group
    /// they end comes out with, in wire order.
    fn read_groups(packets: &[Packet]) -> Vec<Vec<u32>> {
        let mut buffer = GroupSpawnBuffer::default();
        packets
            .iter()
            .filter_map(|packet| {
                let (spawning, count, raw) = buffer.read(packet)?;
                let parsed = parse_group_spawn(raw, spawning, count, &OneGate);
                let spawned = parsed.spawns.iter().map(|entity| entity.unique_id);
                Some(parsed.despawns.iter().copied().chain(spawned).collect())
            })
            .collect()
    }

    /// The defect: each 0x3019 was read on its own with the whole group's
    /// count, so a cut inside a record lost that record and the rest.
    #[test]
    fn a_record_split_across_two_data_packets_is_read_whole() {
        let uids: [u8; 12] = [1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0];
        // the cut falls inside the second uid
        let packets = group(GROUP_DESPAWN, 3, &[&uids[..6], &uids[6..]]);
        assert_eq!(read_groups(&packets), [vec![1, 2, 3]]);
    }

    /// A begin starts a new buffer, so a group reads none of the last one's
    /// bytes; the spawn group is cut inside its second record.
    #[test]
    fn each_group_reads_only_its_own_data() {
        let gates = [gate(1), gate(2), gate(3)].concat();
        let mut packets = group(GROUP_DESPAWN, 1, &[&[7, 0, 0, 0]]);
        packets.extend(group(GROUP_SPAWN, 3, &[&gates[..54], &gates[54..]]));
        assert_eq!(read_groups(&packets), [vec![7], vec![1, 2, 3]]);
    }
}
