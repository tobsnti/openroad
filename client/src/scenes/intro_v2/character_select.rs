use std::f32::consts::PI;
use std::time::Duration;

use bevy::camera::primitives::Aabb;
use bevy::ecs::query::QueryFilter;
use bevy::picking::hover::Hovered;
use bevy::picking::mesh_picking::ray_cast::RayCastBackfaces;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Activate;
use bevy_tweening::TweenAnim;

use packets::agent::prelude::*;
use sro_ui::bind::WindowSpec;
use sro_ui::windows::Windows;

use crate::assets::bmt::sheen::ShineColor;
use crate::assets::char_select_scene::flight_anim;
use crate::net::connection::AgentConnection;
use crate::net::out::NetOut;
use crate::plugins::camera::CinematicCamera2;
use crate::plugins::cursor::interactions::entity_select::{
    merged_subtree_bounds, HitProxyVolume, HIT_PROXY_MIN_EXTENT, HIT_PROXY_PADDING,
};
use crate::plugins::dynamic_resource_loader::{
    hang_item, AttachmentShine, MirroredResource, PreferredAnimationGroup, UnloadedResource,
};
use crate::plugins::map::terrain::Terrain;
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::player::fade::SeeThrough;
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::{set_world_origin, WorldOrigin};
use crate::scenes::SceneState;
use crate::util::mesh::mirrored;
use crate::util::tweening_ext::keyframe_tween;

use super::char_buttons_window::{CharButtons, CharButtonsWindow};
use super::char_delete_window::{
    minutes_left, CharDeleteWindow, CharRemainWindow, DeleteRemain, DeleteWarning,
};
use super::char_info_window::{CharInfo, CharInfoWindow, Shown};
use super::char_loading_window::CharLoadingWindow;
use super::chrome::InfoTextV2Update;
use super::error_text::lobby_failure_line;
use super::fade::{FadeToBlack, FadeToBlackTimer};
use super::pose::missing;
use super::region_select::{Idol, StageProp};
use super::scene_data::ActiveCharSelectSceneV2;
use super::{fill_placeholders, unescape_newlines, IntroV2State};

/// Root marker of the button row window, for its fade-in.
#[derive(Component, Default, Clone)]
pub struct CharSelectControls;

/// Marker on the Start button, used to re-enable it when a join fails.
#[derive(Component, Default, Clone)]
pub struct StartButton;

/// A 3d character preview spawned from the character list response.
#[derive(Component, Default, Copy, Clone)]
pub struct SelectableCharacterV2;

/// The lobby data of a character preview, kept on the root entity for the
/// info box and the delete/join requests.
#[derive(Component, Clone)]
pub struct CharacterInfoV2(pub LobbyCharacter);

/// The clicked character preview. Its presence drives the whole selection
/// UI (info box, Start/Delete/Cancel row) via run conditions, mirroring the
/// captcha's resource-presence pattern.
#[derive(Resource)]
pub struct SelectedCharacterV2(pub Entity);

/// The shared material a hover-highlighted mesh had before it was swapped
/// for a tinted clone; restored when the pointer leaves.
#[derive(Component)]
pub struct OriginalMaterial(pub Handle<StandardMaterial>);

/// Set while a world join is in flight. Doubles as the signal for the
/// CharacterList exit systems to keep the agent connection alive, because the
/// world scene keeps talking to the same agent server.
#[derive(Resource)]
pub struct PendingWorldJoin {
    #[allow(dead_code)]
    pub character_name: String,
}

/// The full lobby data of the character being joined, carried across the scene
/// transition so the game scene can assemble the *actual* selected character
/// (model + equipment, named after it) instead of a hardcoded default. Consumed
/// and removed by the game scene once the player is spawned.
#[derive(Resource, Clone)]
pub struct JoiningCharacter(pub LobbyCharacter);

/// The last list: whom it named, with or without a model here, and when it came.
#[derive(Resource)]
pub struct Roster {
    names: Vec<String>,
    at: Duration,
}

/// An account holds four characters [F original client, 1.188].
const MAX_CHARACTERS: usize = 4;
/// The lobby's own code for an account that is full.
const ERROR_ROSTER_FULL: u16 = 0x0405;

fn roster_full(characters: usize) -> bool {
    characters >= MAX_CHARACTERS
}

/// Camera flight time when zooming onto or away from a character.
const CAMERA_ZOOM_DURATION: Duration = Duration::from_millis(700);

// Zoom framing, in world units of an (unscaled) ~19-unit-tall character
// model: the camera stops this far in front of the clicked character at
// roughly head height, looking at the upper body — the vanilla close-up
// (torso + head filling the frame at fov 1.0).
const CAMERA_ZOOM_DISTANCE: f32 = 14.0;
const CAMERA_ZOOM_HEIGHT: f32 = 15.0;
const CHAR_FOCUS_HEIGHT: f32 = 14.0;
/// How much lower the camera goes to one that sits, and how long it takes when
/// the selected one sits down or gets up [F original client, 1.188].
const SITS_LOWER: f32 = 7.0;
const REFRAME_DURATION: Duration = Duration::from_secs(1);

/// Additive emissive tint of the hover highlight.
const HOVER_EMISSIVE: LinearRgba = LinearRgba::rgb(0.15, 0.12, 0.05);

/// The lineup outlives its state while the region board is up, but takes no
/// clicks then. The UI preview has no such state and is always open.
fn lineup_open(state: Option<Res<State<IntroV2State>>>) -> bool {
    state.is_none_or(|state| *state.get() == IntroV2State::CharacterList)
}

/// `Activate` observer of Create: on to the region selection, or the
/// original's notice when the account is full.
pub fn on_create_activate(
    _activate: On<Activate>,
    fade_timer: Option<Res<FadeToBlackTimer>>,
    state: Option<Res<State<IntroV2State>>>,
    roster: Option<Res<Roster>>,
    tables: Res<Tables>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut next_state: ResMut<NextState<IntroV2State>>,
    mut commands: Commands,
) {
    // Ignore the click while the Cancel fade is in flight: the fade overlay
    // doesn't block picking, and the queued LoginForm switch would then fire
    // from inside CharacterCreate, skipping the CharacterList exit chain that
    // restores camera/origin/connection.
    if fade_timer.is_some() || !lineup_open(state) {
        return;
    }
    if roster.is_some_and(|roster| roster_full(roster.names.len())) {
        if let Some(line) = lobby_failure_line(&tables.ui_strings, ERROR_ROSTER_FULL) {
            let line = fill_placeholders(&line, &[MAX_CHARACTERS as u32]);
            info_text_writer.write(InfoTextV2Update(line));
        }
        return;
    }
    // Keep the agent connection across the sub-state switch so
    // Create/CheckName can use it (see disconnect_from_agent_server).
    commands.insert_resource(super::character_create::EnteringCharacterCreate);
    next_state.set(IntroV2State::RegionSelect);
}

/// `Activate` observer of Cancel in the character list: back to the login.
pub fn on_back_activate(
    _activate: On<Activate>,
    state: Option<Res<State<IntroV2State>>>,
    mut fade_writer: MessageWriter<FadeToBlack>,
    mut commands: Commands,
) {
    if !lineup_open(state) {
        return;
    }
    fade_writer.write(FadeToBlack);
    commands.insert_resource(FadeToBlackTimer::to(IntroV2State::LoginForm));
}

/// The button row, showing Create and Cancel until a character is picked.
pub fn open_char_buttons(mut row: ResMut<CharButtons>, mut windows: Windows) {
    *row = CharButtons::List;
    windows.open(CharButtonsWindow::ID);
}

pub fn request_character_list(out: NetOut) {
    send_character_list_request(&out);
}

fn send_character_list_request(out: &NetOut) {
    out.send(CharacterSelectionActionRequest {
        action: CharacterSelectionAction::List,
        name: None,
        create: None,
    });
}

/// A fresh entry into character selection never has a join in flight; a
/// stale [`PendingWorldJoin`] (e.g. from a previous session that never made
/// it into the world) would block the Start button forever. Nor is there a
/// roster yet: the last one may be another account's.
pub fn reset_join_state(mut commands: Commands) {
    commands.remove_resource::<PendingWorldJoin>();
    commands.remove_resource::<Roster>();
    commands.insert_resource(DeleteWarning::default());
}

/// The mesh raycast backend runs with `require_markers`, so the char-select
/// camera must opt in to mesh picking explicitly.
pub fn enable_mesh_picking_camera(
    cam_query: Query<Entity, (With<CinematicCamera2>, Without<MeshPickingCamera>)>,
    mut commands: Commands,
) {
    for entity in cam_query.iter() {
        commands.entity(entity).insert(MeshPickingCamera);
    }
}

/// Anchor the floating world origin on the char-select location so the camera,
/// the lined-up characters and the surrounding terrain live at small
/// render-space coordinates (see `world_origin`). First system of the
/// `OnEnter(CharacterList)` chain — everything below places entities.
pub fn set_origin_to_char_select(
    char_select_scene: Res<ActiveCharSelectSceneV2>,
    mut origin: ResMut<WorldOrigin>,
    mut terrain: Query<&mut Transform, With<Terrain>>,
) {
    let anchor = char_select_scene.0.cam_base() * Vec3::new(-1.0, 1.0, 1.0);
    set_world_origin(anchor, &mut origin, &mut terrain);
}

pub fn start_camera_animation(
    mut cam_query: Query<(Entity, &mut Transform), With<CinematicCamera2>>,
    mut commands: Commands,
    char_select_scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
) {
    let Ok((entity, mut transform)) = cam_query.single_mut() else {
        return;
    };

    let keys = char_select_scene.0.row_flight(origin.0);
    if let Some(first) = keys.first() {
        *transform = first.shot.pose();
    }
    let flight = flight_anim(&keys);
    commands.entity(entity).insert(TweenAnim::new(flight));
}

/// Spawns a 3d preview per character from the list response. Port of the
/// old `on_char_selection_action_response`.
pub fn on_char_selection_action_response(
    char_select_scene: Res<ActiveCharSelectSceneV2>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut reader: MessageReader<CharacterSelectionActionResponse>,
    mut commands: Commands,
    origin: Res<WorldOrigin>,
    time: Res<Time<Real>>,
    existing_characters: Query<(Entity, &CharacterInfoV2, &Transform)>,
    cam_query: Query<(Entity, &Transform), With<CinematicCamera2>>,
    selected: Option<Res<SelectedCharacterV2>>,
    roster: Option<Res<Roster>>,
    mut warning: ResMut<DeleteWarning>,
    mut windows: Windows,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
) {
    let char_data = &tables.character_data;
    for res in reader.read() {
        if let Some(err) = res.error_code {
            error!("[CharacterSelectionAction] Error : {}", err);
            // A rejected list request carries no roster. Rendering on past it
            // used to build the lineup from whatever the last frame held.
            if warning.waiting && res.action == CharacterSelectionAction::List {
                warning.waiting = false;
                if let Some(line) = lobby_failure_line(&tables.ui_strings, err) {
                    info_text_writer.write(InfoTextV2Update(line));
                }
            }
            continue;
        }

        // Characters are lined up between the start and end offsets on the
        // X axis (see the old character_scene.rs for the reference values).
        let begin = char_select_scene.0.char_start_offset() * Vec3::new(-1.0, 1.0, 1.0);
        let end = char_select_scene.0.char_end_offset() * Vec3::new(-1.0, 1.0, 1.0);
        let dir = end - begin;

        let start =
            origin.to_render(char_select_scene.0.cam_base() * Vec3::new(-1.0, 1.0, 1.0)) + begin;
        if let Some(characters) = &res.characters {
            let names: Vec<String> = characters
                .characters
                .iter()
                .map(|c| c.name.clone())
                .collect();
            let same = roster.as_ref().is_some_and(|roster| roster.names == names);
            commands.insert_resource(Roster {
                names,
                at: time.elapsed(),
            });
            if warning.waiting {
                warning.waiting = false;
                windows.close(CharDeleteWindow::ID);
            }
            // The same characters again, after a delete or a restore: the
            // figures and the selection stay, and who changed is told so.
            if same && !existing_characters.is_empty() {
                for (figure, info, place) in &existing_characters {
                    let mut listed = characters.characters.iter();
                    let Some(now) = listed.find(|c| c.name == info.0.name) else {
                        continue;
                    };
                    if now.is_deleting == info.0.is_deleting
                        && now.deletion_time == info.0.deletion_time
                    {
                        continue;
                    }
                    commands.entity(figure).insert(CharacterInfoV2(now.clone()));
                    if selected
                        .as_ref()
                        .is_some_and(|selected| selected.0 == figure)
                    {
                        zoom_in_camera(
                            &cam_query,
                            place,
                            now.is_deleting,
                            REFRAME_DURATION,
                            &mut commands,
                        );
                    }
                }
                continue;
            }
            // Another lineup: spawning without clearing first would stack it on
            // top of the last one.
            if selected.is_some() {
                zoom_out_camera(&cam_query, &char_select_scene, &origin, &mut commands);
                commands.remove_resource::<SelectedCharacterV2>();
            }
            for (figure, ..) in &existing_characters {
                commands.entity(figure).despawn();
            }
            for (i, char) in characters.characters.iter().enumerate() {
                // Passive RE evidence (EP-RE #239): log every lobby char's
                // server-sent scale byte + stats.
                info!(
                    "lobby char '{}': ref {}, scale 0x{:02X} ({}), level {}, str {}, int {}, hp {}, mp {}",
                    char.name,
                    char.ref_obj_id,
                    char.scale,
                    char.scale,
                    char.level,
                    char.str,
                    char.int,
                    char.hp,
                    char.mp,
                );
                let ref_char_id = char.ref_obj_id as i32;
                let Some(char_data) = char_data.get(&ref_char_id) else {
                    warn!(
                        "lobby char '{}': no characterdata row for ref {ref_char_id} (missing/skipped shard?); not rendering this character",
                        char.name
                    );
                    continue;
                };
                let offset = (dir / (characters.count as f32 + 1.0)) * (i as f32 + 1.0);
                let char_entity = spawn_lobby_character(
                    &mut commands,
                    &asset_server,
                    char,
                    char_data.resource_path(),
                    start + offset,
                );

                attach_equipment(
                    &mut commands,
                    &asset_server,
                    &tables,
                    char_entity,
                    char.char_items
                        .iter()
                        .chain(char.avatar_items.iter())
                        .map(|item| (item.id, Some(item.plus))),
                );
            }
        }
    }
}

/// Attaches each equipped item's 3d resource under `char_entity`, mirroring the
/// vanilla equip layer: the weapon selects the character's animation stance,
/// items with no 3d resource are skipped, and a `+N` item carries its shine
/// tier. Shared by the char-list previews and the creation screen; `plus` is
/// `None` for freshly-picked starter gear (no enhancement yet).
pub(super) fn attach_equipment(
    commands: &mut Commands,
    asset_server: &AssetServer,
    tables: &Tables,
    char_entity: Entity,
    items: impl Iterator<Item = (u32, Option<u8>)>,
) {
    for (id, plus) in items {
        let Some(item_row) = tables.item_data.get(&(id as i32)) else {
            warn!("no itemdata entry for equipped item: {}", id);
            continue;
        };
        // the equipped weapon decides which animation set the character plays
        // (e.g. the spear or bow stance)
        if let Some(group) = item_row.animation_group() {
            commands
                .entity(char_entity)
                .insert(PreferredAnimationGroup(group.to_string()));
        }
        // items without a 3d resource (e.g. pure stat items) cannot be rendered
        let Some(mut attachment) = hang_item(commands, asset_server, tables, char_entity, item_row)
        else {
            continue;
        };
        if let Some(color) = plus.and_then(ShineColor::for_opt_level) {
            attachment.insert(AttachmentShine(color));
        }
    }
}

/// Hidden click volume on a preview, and how many mesh AABBs it was built
/// from — rebuilt when more meshes stream in (body, then equipment).
#[derive(Component)]
pub struct PreviewHitProxy {
    sources: usize,
}

/// Give every character preview an invisible click volume sized from its
/// meshes' merged AABBs, the same recipe the world uses for entity clicks
/// (`entity_select::maintain_hit_proxies`).
///
/// The previews used to be picked by raycasting their actual triangles. That
/// needs the vertex data on the CPU, and skinned meshes are RENDER_WORLD-only
/// (see `SpawnResource`), so their CPU copy is gone after the GPU upload and a
/// triangle raycast would silently miss. The volume also matches the animated
/// silhouette better than the bind pose the raycast tested against. Picking
/// events on the volume bubble up to the root's `Hovered` and its
/// `on_character_clicked` observer like mesh hits did.
///
/// Walks every preview's subtree each frame: there are at most a handful of
/// previews, so this costs nothing worth tracking `Added<Aabb>` for.
#[allow(clippy::type_complexity)]
pub fn maintain_preview_hit_proxies(
    roots: Query<
        (Entity, &GlobalTransform, Option<&PreviewHitProxy>),
        Or<(With<SelectableCharacterV2>, With<Idol>)>,
    >,
    idols: Query<(), With<Idol>>,
    children: Query<&Children>,
    volumes: Query<(), With<HitProxyVolume>>,
    aabbs: Query<(&Aabb, &GlobalTransform)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut unit_cube: Local<Option<Handle<Mesh>>>,
    mut commands: Commands,
) {
    for (root, root_gt, proxy) in roots.iter() {
        let (sources, min, max) = merged_subtree_bounds(root, root_gt, &children, &volumes, &aabbs);
        if sources == 0 || proxy.is_some_and(|p| p.sources == sources) {
            continue;
        }
        for child in children.iter_descendants(root) {
            if volumes.contains(child) {
                commands.entity(child).despawn();
            }
        }
        let unit_cube = unit_cube
            .get_or_insert_with(|| meshes.add(Cuboid::new(1.0, 1.0, 1.0)))
            .clone();
        // the idols are 2 high and stand side by side
        let least = if idols.contains(root) {
            0.0
        } else {
            HIT_PROXY_MIN_EXTENT
        };
        let size = ((max - min) * HIT_PROXY_PADDING).max(Vec3::splat(least));
        let center = (min + max) / 2.0;
        commands.entity(root).insert(PreviewHitProxy { sources });
        commands.entity(root).with_children(|parent| {
            parent.spawn((
                HitProxyVolume,
                Mesh3d(unit_cube),
                Transform::from_translation(center).with_scale(size),
                Pickable::default(),
                // The previews are mirrored (scale.x = -1), which turns the
                // cube inside out for the raycast's backface culling.
                RayCastBackfaces,
                Visibility::Hidden,
            ));
        });
    }
}

/// Brightens a hovered character by swapping every mesh's material for an
/// emissive-tinted clone (and restoring the original on pointer-out). The
/// shared handles must never be mutated in place: they are loaded by asset
/// path, so a tint would bleed into every other user of the material.
/// Meshes that finish loading mid-hover stay untinted until the next hover
/// change, which is acceptable.
pub fn update_hover_highlight(
    hovered_roots: Query<(Entity, &Hovered), (With<SelectableCharacterV2>, Changed<Hovered>)>,
    children: Query<&Children>,
    mesh_materials: Query<&MeshMaterial3d<StandardMaterial>>,
    originals: Query<&OriginalMaterial>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (root, hovered) in hovered_roots.iter() {
        if hovered.0 {
            for entity in children.iter_descendants(root) {
                let Ok(material) = mesh_materials.get(entity) else {
                    continue;
                };
                if originals.contains(entity) {
                    continue;
                }
                let Some(mut tinted) = materials.get(&material.0).cloned() else {
                    continue;
                };
                tinted.emissive = tinted.emissive + HOVER_EMISSIVE;
                let tinted_handle = materials.add(tinted);
                commands.entity(entity).insert((
                    MeshMaterial3d(tinted_handle),
                    OriginalMaterial(material.0.clone()),
                ));
            }
        } else {
            restore_materials(root, &children, &originals, &mut commands);
        }
    }
}

fn restore_materials(
    root: Entity,
    children: &Query<&Children>,
    originals: &Query<&OriginalMaterial>,
    commands: &mut Commands,
) {
    for entity in children.iter_descendants(root) {
        if let Ok(original) = originals.get(entity) {
            commands
                .entity(entity)
                .insert(MeshMaterial3d(original.0.clone()))
                .remove::<OriginalMaterial>();
        }
    }
}

/// Selecting a character freezes the hover state (the pointer sits still, so
/// no `Changed<Hovered>` fires), so any active highlight is cleared here.
pub fn clear_highlights(tinted: Query<(Entity, &OriginalMaterial)>, mut commands: Commands) {
    for (entity, original) in tinted.iter() {
        commands
            .entity(entity)
            .insert(MeshMaterial3d(original.0.clone()))
            .remove::<OriginalMaterial>();
    }
}

/// `PointerClick` observer attached to each character root: marks the
/// character selected and flies the camera onto it.
pub fn on_character_clicked(
    click: On<PointerClick>,
    selected: Option<Res<SelectedCharacterV2>>,
    state: Option<Res<State<IntroV2State>>>,
    figures: Query<(&Transform, &CharacterInfoV2)>,
    cam_query: Query<(Entity, &Transform), With<CinematicCamera2>>,
    mut commands: Commands,
) {
    if selected.is_some() || !lineup_open(state) || click.button != PointerButton::Primary {
        return;
    }

    // the event bubbled up from a leaf mesh; `entity` is the propagation
    // target the observer sits on, i.e. the character root
    let root = click.entity;
    let Ok((char_transform, info)) = figures.get(root) else {
        return;
    };

    zoom_in_camera(
        &cam_query,
        char_transform,
        info.0.is_deleting,
        CAMERA_ZOOM_DURATION,
        &mut commands,
    );
    commands.insert_resource(SelectedCharacterV2(root));
}

/// Like the vanilla client, the zoom targets the character itself, not an
/// authored scene pose (the YAML select keyframes are untuned and frame
/// nothing): the camera stops in front of the character, approaching from
/// wherever it is, at head height, looking at the upper body. It goes lower to
/// one that `sits`.
fn zoom_in_camera<F: QueryFilter>(
    cam_query: &Query<(Entity, &Transform), F>,
    character: &Transform,
    sits: bool,
    duration: Duration,
    commands: &mut Commands,
) {
    let Ok((cam_entity, cam_transform)) = cam_query.single() else {
        return;
    };
    let target = close_up(character, cam_transform.translation, sits);
    commands
        .entity(cam_entity)
        .insert(TweenAnim::new(keyframe_tween(
            cam_transform.translation,
            target.translation,
            cam_transform.rotation,
            target.rotation,
            duration,
        )));
}

fn close_up(character: &Transform, camera: Vec3, sits: bool) -> Transform {
    let mut toward_cam = camera - character.translation;
    toward_cam.y = 0.0;
    let toward_cam = toward_cam.normalize_or(Vec3::Z);
    let lower = if sits { SITS_LOWER } else { 0.0 };
    let up = |height: f32| Vec3::Y * ((height - lower) * character.scale.y);
    let focus = character.translation + up(CHAR_FOCUS_HEIGHT);
    let place = character.translation + toward_cam * CAMERA_ZOOM_DISTANCE + up(CAMERA_ZOOM_HEIGHT);
    Transform::from_translation(place).looking_at(focus, Vec3::Y)
}

fn zoom_out_camera(
    cam_query: &Query<(Entity, &Transform), With<CinematicCamera2>>,
    char_select_scene: &ActiveCharSelectSceneV2,
    origin: &WorldOrigin,
    commands: &mut Commands,
) {
    let Ok((cam_entity, cam_transform)) = cam_query.single() else {
        return;
    };
    // Flying to the init animation's final keyframe (instead of remembering
    // the pre-zoom transform) keeps the target deterministic even when the
    // character was clicked mid-animation.
    let Some(rest) = char_select_scene.0.row_shot(origin.0) else {
        return;
    };
    let rest = rest.pose();

    commands
        .entity(cam_entity)
        .insert(TweenAnim::new(keyframe_tween(
            cam_transform.translation,
            rest.translation,
            cam_transform.rotation,
            rest.rotation,
            CAMERA_ZOOM_DURATION,
        )));
}

/// Shows the selected character, once it is selected and again once a new list
/// changed it.
pub fn show_selection(
    selected: Res<SelectedCharacterV2>,
    info_query: Query<Ref<CharacterInfoV2>>,
    tables: Res<Tables>,
    mut char_info: ResMut<CharInfo>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut row: ResMut<CharButtons>,
    mut windows: Windows,
) {
    let Ok(info) = info_query.get(selected.0) else {
        return;
    };
    if !selected.is_added() && !info.is_changed() {
        return;
    }
    char_info.0 = Some(Shown::of(&info.0, &tables.level_data));
    windows.open(CharInfoWindow::ID);
    // A character awaiting deletion gets Restore + Cancel instead of
    // Start/Delete/Cancel (#202), the time it still has, and the notice of it
    // [F original client, 1.188].
    if !info.0.is_deleting {
        *row = CharButtons::Selected;
        windows.close(CharRemainWindow::ID);
        return;
    }
    *row = CharButtons::Deleting;
    let notice = tables.ui_strings.get_message_or(
        "UIO_STT_CHAR_DEL_WAITING",
        "The character is to be deleted.",
    );
    let notice = unescape_newlines(&notice).trim_end().to_string();
    info_text_writer.write(InfoTextV2Update(notice));
    if info.0.deletion_time.is_some() {
        windows.open(CharRemainWindow::ID);
    }
}

/// Counts the remaining time of the selected character down from the list that
/// told it.
pub fn count_down(
    time: Res<Time<Real>>,
    selected: Res<SelectedCharacterV2>,
    roster: Res<Roster>,
    info_query: Query<&CharacterInfoV2>,
    tables: Res<Tables>,
    mut remain: ResMut<DeleteRemain>,
) {
    let info = info_query.get(selected.0).ok();
    if let Some(minutes) = info.and_then(|info| info.0.deletion_time) {
        let minutes = minutes_left(minutes, time.elapsed().saturating_sub(roster.at));
        remain.set_if_neq(DeleteRemain::of(minutes, &tables.ui_strings));
    }
}

/// Tears the selection UI down and brings the Create/Cancel row back once
/// the selection resource disappears (Cancel or successful deletion).
pub fn on_deselect(mut row: ResMut<CharButtons>, mut windows: Windows) {
    *row = CharButtons::List;
    for id in [
        CharInfoWindow::ID,
        CharDeleteWindow::ID,
        CharRemainWindow::ID,
    ] {
        windows.close(id);
    }
}

/// `Activate` observer of the Cancel button in the selection underbar: flies
/// the camera back out and drops the selection ([`on_deselect`] restores the
/// UI).
pub fn on_selection_cancel_activate(
    _activate: On<Activate>,
    pending: Option<Res<PendingWorldJoin>>,
    cam_query: Query<(Entity, &Transform), With<CinematicCamera2>>,
    char_select_scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    mut commands: Commands,
) {
    if pending.is_some() {
        return;
    }

    zoom_out_camera(&cam_query, &char_select_scene, &origin, &mut commands);
    commands.remove_resource::<SelectedCharacterV2>();
}

/// The string that sends a character out of its guild or its academy before it can be
/// deleted. The class in either is 1 for a member, 2 for who leads it
/// [F OpenVSRO, e404152d5].
fn leave_first(guild_class: u8, academy_class: u8) -> Option<&'static str> {
    match (guild_class, academy_class) {
        (1, _) => Some("UIO_MSG_CHAR_DEL_WANNING_CONFIRM_MEMBER"),
        (2, _) => Some("UIO_MSG_CHAR_DEL_WANNING_CONFIRM_MASTER"),
        (0, 1) => Some("UIO_MSG_CHAR_DEL_WANNING_CONFIRM_STUDENT"),
        (0, 2) => Some("UIO_MSG_CHAR_DEL_WANNING_CONFIRM_GUARDIAN"),
        _ => None,
    }
}

/// `Activate` observer of the Delete button: opens the delete warning, or says what
/// the character has to leave first.
pub fn on_delete_activate(
    _activate: On<Activate>,
    selected: Option<Res<SelectedCharacterV2>>,
    info_query: Query<&CharacterInfoV2>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    tables: Res<Tables>,
    mut warning: ResMut<DeleteWarning>,
    mut windows: Windows,
) {
    if windows.is_open(CharDeleteWindow::ID) || warning.waiting {
        return;
    }
    let Some(selected) = selected else {
        return;
    };
    let Ok(info) = info_query.get(selected.0) else {
        return;
    };
    if let Some(key) = leave_first(info.0.guild_member_class, info.0.academy_member_class) {
        let line = tables
            .ui_strings
            .get_message_or(key, "Leave the guild or the academy first.");
        info_text_writer.write(InfoTextV2Update(line));
        return;
    }
    // Any other class does nothing [F original client, 1.188].
    if (info.0.guild_member_class, info.0.academy_member_class) != (0, 0) {
        return;
    }
    *warning = DeleteWarning::of(&info.0.name, false, &tables.ui_strings);
    windows.open(CharDeleteWindow::ID);
}

/// `Activate` observer of the Restore button of a character that is to be
/// deleted: the same warning asks first, with the question of the restore.
pub fn on_restore_activate(
    _activate: On<Activate>,
    selected: Option<Res<SelectedCharacterV2>>,
    info_query: Query<&CharacterInfoV2>,
    tables: Res<Tables>,
    mut warning: ResMut<DeleteWarning>,
    mut windows: Windows,
) {
    if windows.is_open(CharDeleteWindow::ID) || warning.waiting {
        return;
    }
    let Some(info) = selected.and_then(|selected| info_query.get(selected.0).ok()) else {
        return;
    };
    *warning = DeleteWarning::of(&info.0.name, true, &tables.ui_strings);
    windows.open(CharDeleteWindow::ID);
}

/// `Activate` observer of the button that accepts the warning: sends the delete
/// or the restore. The warning stays open until the new list is there
/// [F original client, 1.188]; [`on_character_delete_response`] asks for it.
pub fn on_warning_accept_activate(
    _activate: On<Activate>,
    out: NetOut,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut warning: ResMut<DeleteWarning>,
) {
    if warning.waiting {
        return;
    }
    let action = if warning.restore {
        // the notice that the character waits to be deleted
        info_text_writer.write(InfoTextV2Update(String::new()));
        CharacterSelectionAction::Restore
    } else {
        CharacterSelectionAction::Delete
    };
    warning.waiting = out.send(CharacterSelectionActionRequest {
        action,
        name: Some(warning.name.clone()),
        create: None,
    });
}

/// Handles the server's answer to a deletion or restore request: on success a
/// fresh list says how the character stands now; on an error the warning stays
/// open and the notice line says why.
pub fn on_character_delete_response(
    mut reader: MessageReader<CharacterSelectionActionResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    out: NetOut,
    tables: Res<Tables>,
    mut warning: ResMut<DeleteWarning>,
) {
    let ui_strings = &tables.ui_strings;
    for res in reader.read() {
        let action = match res.action {
            CharacterSelectionAction::Delete => "deletion",
            CharacterSelectionAction::Restore => "restore",
            _ => continue,
        };

        if res.result == 1 {
            send_character_list_request(&out);
        } else {
            warning.waiting = false;
            let code = res.error_code.unwrap_or_default();
            warn!("character {action} rejected (error {code})");
            // The original's own row for the code, not a decimal. A code it
            // routes to its silent arm prints nothing here either.
            if let Some(line) = lobby_failure_line(&ui_strings, code) {
                info_text_writer.write(InfoTextV2Update(line));
            }
        }
    }
}

/// `Activate` observer of the Start button: sends the join request and
/// covers the screen with the loading screen right away — deliberately no
/// fade animation.
pub fn on_start_activate(
    activate: On<Activate>,
    pending: Option<Res<PendingWorldJoin>>,
    selected: Option<Res<SelectedCharacterV2>>,
    info_query: Query<&CharacterInfoV2>,
    out: NetOut,
    mut windows: Windows,
    mut commands: Commands,
) {
    if pending.is_some() {
        return;
    }
    let Some(selected) = selected else {
        return;
    };
    let Ok(info) = info_query.get(selected.0) else {
        return;
    };
    let join = CharacterJoinRequest {
        character_name: info.0.name.clone(),
    };
    if !out.send(join) {
        return;
    }

    // double-activation guard; also clear Pressed because the release
    // observer skips disabled buttons (same pattern as the Connect button)
    commands
        .entity(activate.entity)
        .insert(InteractionDisabled)
        .remove::<Pressed>();

    commands.insert_resource(PendingWorldJoin {
        character_name: info.0.name.clone(),
    });
    // Carry the picked character into the game scene, which assembles the
    // real model + equipment from it (see game_scene::spawn_selected_player).
    commands.insert_resource(JoiningCharacter(info.0.clone()));
    windows.open(CharLoadingWindow::ID);
}

/// Handles the join response: enters the world scene on success, otherwise
/// closes the loading screen again and re-enables the Start button.
pub fn on_character_join_response(
    mut reader: MessageReader<CharacterJoinResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut next_scene: ResMut<NextState<SceneState>>,
    start_buttons: Query<Entity, (With<StartButton>, With<InteractionDisabled>)>,
    tables: Res<Tables>,
    mut windows: Windows,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    for res in reader.read() {
        if res.result == 1 {
            // Enter the dedicated in-game scene, which assembles the selected
            // character (carried via JoiningCharacter) and shows its own
            // loading screen until terrain + player are ready.
            next_scene.set(SceneState::GameWorld);
        } else {
            let code = res.error.unwrap_or_default();
            error!("[CharacterJoin] failed with error {}", code);
            // The original reads a refused join through the same error table
            // as the lobby's create/delete/restore acks `[V original handler]`.
            if let Some(line) = lobby_failure_line(&ui_strings, code) {
                info_text_writer.write(InfoTextV2Update(line));
            }
            windows.close(CharLoadingWindow::ID);
            for entity in start_buttons.iter() {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
            commands.remove_resource::<PendingWorldJoin>();
        }
    }
}

/// Closes the windows of the selection (button row, loading screen, info box,
/// delete warning, remaining time) and drops the selection when the character list state is
/// left.
pub fn despawn_selection_ui(mut windows: Windows, mut commands: Commands) {
    for id in [
        CharButtonsWindow::ID,
        CharLoadingWindow::ID,
        CharInfoWindow::ID,
        CharDeleteWindow::ID,
        CharRemainWindow::ID,
    ] {
        windows.close(id);
    }
    commands.remove_resource::<SelectedCharacterV2>();
}

/// Takes the lineup away: the figures, the title over them and the map table.
pub fn despawn_lineup(
    query: Query<Entity, Or<(With<SelectableCharacterV2>, With<StageProp>)>>,
    mut commands: Commands,
) {
    for entity in query.iter() {
        commands.entity(entity).despawn();
    }
}

pub fn disconnect_from_agent_server(
    query: Query<Entity, With<AgentConnection>>,
    joining: Option<Res<PendingWorldJoin>>,
    entering_create: Option<Res<super::character_create::EnteringCharacterCreate>>,
    mut commands: Commands,
) {
    // A join in flight means this exit leads into the world scene, which keeps
    // talking to the same agent server. Entering the creation sub-state likewise
    // keeps the connection alive (Create/CheckName go over it).
    if joining.is_some() || entering_create.is_some() {
        return;
    }

    let Ok(entity) = query.single() else {
        return;
    };

    commands.entity(entity).despawn();
}

/// Spawn one lobby character, ready for the asynchronous resource loader.
///
/// IDEA. Pulled out of the character-list handler so the offline preview can
/// build the same entity the live path does. A preview that constructs its own
/// character proves only that the preview works; this way a regression in the
/// real spawn shows up in the window gallery.
///
/// Characters are mirrored on X like every other SRO resource so they render
/// with the correct handedness (weapon in the right hand). The mirror makes the
/// placement determinant negative, so the shared winding rule reverses their
/// meshes.
pub fn spawn_lobby_character(
    commands: &mut Commands,
    asset_server: &AssetServer,
    character: &LobbyCharacter,
    resource_path: Option<String>,
    translation: Vec3,
) -> Entity {
    let transform =
        Transform::from_translation(translation).with_rotation(Quat::from_rotation_y(PI));
    let mut char_commands = commands.spawn((
        mirrored(transform),
        MirroredResource,
        BodyShape(character.scale),
        Visibility::default(),
        SelectableCharacterV2,
        Hovered::default(),
        CharacterInfoV2(character.clone()),
        SeeThrough::at(missing(character.is_deleting)),
        Name::new(character.name.clone()),
    ));
    if let Some(path) = resource_path {
        char_commands.insert(UnloadedResource(asset_server.load(path)));
    }
    // picking events on the (asynchronously spawned) leaf meshes bubble up the
    // hierarchy to this root
    char_commands.observe(on_character_clicked);
    char_commands.id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fifth_character_has_no_place() {
        assert!(!roster_full(3));
        assert!(roster_full(4));
    }

    /// Whoever sits is looked at as squarely as one who stands, only lower.
    #[test]
    fn the_camera_goes_lower_to_one_that_sits() {
        let character = Transform::from_xyz(3.0, 5.0, -2.0).with_scale(Vec3::splat(1.1));
        let camera = Vec3::new(10.0, 40.0, 60.0);
        let [stands, sits] = [false, true].map(|sits| close_up(&character, camera, sits));
        let lower = stands.translation - sits.translation;
        assert!(lower.abs_diff_eq(Vec3::Y * SITS_LOWER * 1.1, 1e-4));
        assert!(stands.rotation.abs_diff_eq(sits.rotation, 1e-4));
    }

    /// The server deletes nobody who is in a guild or an academy, and the guild comes first.
    #[test]
    fn who_belongs_to_a_guild_or_an_academy_leaves_it_first() {
        assert_eq!(leave_first(0, 0), None);
        for (guild, academy, end) in [
            (1, 2, "MEMBER"),
            (2, 0, "MASTER"),
            (0, 1, "STUDENT"),
            (0, 2, "GUARDIAN"),
        ] {
            assert!(leave_first(guild, academy).unwrap().ends_with(end));
        }
    }
}
