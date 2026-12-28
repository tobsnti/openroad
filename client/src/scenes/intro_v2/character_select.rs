use std::f32::consts::PI;
use std::time::Duration;

use bevy::camera::primitives::Aabb;
use bevy::picking::hover::Hovered;
use bevy::picking::mesh_picking::ray_cast::RayCastBackfaces;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Activate;
use bevy_tweening::TweenAnim;

use packets::agent::prelude::*;
use sro_ui::windows::Windows;

use crate::assets::bmt::sheen::ShineColor;
use crate::assets::FontAssets;
use crate::net::connection::AgentConnection;
use crate::net::out::NetOut;
use crate::plugins::camera::CinematicCamera2;
use crate::plugins::cursor::interactions::entity_select::{
    merged_subtree_bounds, HitProxyVolume, HIT_PROXY_MIN_EXTENT, HIT_PROXY_PADDING,
};
use crate::plugins::dynamic_resource_loader::{
    hang_item, AttachmentShine, MirroredResource, PreferredAnimationGroup, UnloadedResource,
};
use crate::plugins::hud::layer;
use crate::plugins::map::terrain::Terrain;
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::{ButtonSound, ImageButtonStyle};
use crate::plugins::ui_v2::widgets::{image_button, label};
use crate::plugins::world_origin::{set_world_origin, WorldOrigin};
use crate::scenes::SceneState;
use crate::util::mesh::mirrored;
use crate::util::tweening_ext::keyframe_tween;

use super::assets::IntroV2Assets;
use super::char_delete_window::{CharDeleteWindow, CharRemainWindow, DeleteRemain, DeleteWarning};
use super::char_info_window::{CharInfo, CharInfoWindow, Shown};
use super::chrome::InfoTextV2Update;
use super::error_text::lobby_failure_line;
use super::fade::{FadeToBlack, FadeToBlackTimer};
use super::login_form::main_button_style;
use super::scene_data::ActiveCharSelectSceneV2;
use super::{IntroV2State, IntroV2Ui};

/// Root marker of the Create/Cancel button row.
#[derive(Component, Default, Clone)]
pub struct CharSelectControls;

/// Root marker of the Start/Delete/Cancel button row shown while a character
/// is selected.
#[derive(Component, Default, Clone)]
pub struct SelectedCharControls;

/// Marker on the Start button, used to re-enable it when a join fails.
#[derive(Component, Default, Clone)]
pub struct StartButton;

/// Root marker of the fullscreen loading overlay shown while joining the
/// world.
#[derive(Component, Default, Clone)]
pub struct JoinLoadingOverlay;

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

/// Camera flight time when zooming onto or away from a character.
const CAMERA_ZOOM_DURATION: Duration = Duration::from_millis(700);

// Zoom framing, in world units of an (unscaled) ~19-unit-tall character
// model: the camera stops this far in front of the clicked character at
// roughly head height, looking at the upper body — the vanilla close-up
// (torso + head filling the frame at fov 1.0).
const CAMERA_ZOOM_DISTANCE: f32 = 14.0;
const CAMERA_ZOOM_HEIGHT: f32 = 15.0;
const CHAR_FOCUS_HEIGHT: f32 = 14.0;

/// Additive emissive tint of the hover highlight.
const HOVER_EMISSIVE: LinearRgba = LinearRgba::rgb(0.15, 0.12, 0.05);

pub fn control_buttons(assets: &IntroV2Assets, fonts: &FontAssets) -> impl Scene {
    let font = fonts.nine.clone();
    let cancel_font = fonts.nine.clone();
    let button_sound = assets.sound_button_sound_a.clone();
    let cancel_sound = button_sound.clone();

    bsn! {
        CharSelectControls
        Name("Character Select Controls V2")
        Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Row,
            bottom: percent(7.5),
            right: percent(1),
            column_gap: px(15),
        }
        Children [
            @image_button(main_button_style(assets), MAIN_BUTTON_W, MAIN_BUTTON_H)
            ImageNode { color: Color::NONE }
            ButtonSound({button_sound})
            Children [ @label("Create", font, 16.0) ]
            on(|_activate: On<Activate>,
                fade_timer: Option<Res<FadeToBlackTimer>>,
                mut next_state: ResMut<NextState<IntroV2State>>,
                mut commands: Commands| {
                // Ignore the click while the Cancel fade is in flight: the
                // fade overlay doesn't block picking, and the queued
                // LoginForm switch would then fire from inside
                // CharacterCreate, skipping the CharacterList exit chain
                // that restores camera/origin/connection.
                if fade_timer.is_some() {
                    return;
                }
                // Keep the agent connection across the sub-state switch so
                // Create/CheckName can use it (see disconnect_from_agent_server).
                commands.insert_resource(super::character_create::EnteringCharacterCreate);
                next_state.set(IntroV2State::RegionSelect);
            })
        --
            @image_button(main_button_style(assets), MAIN_BUTTON_W, MAIN_BUTTON_H)
            ImageNode { color: Color::NONE }
            ButtonSound({cancel_sound})
            Children [ @label("Cancel", cancel_font, 16.0) ]
            on(|_activate: On<Activate>,
                mut fade_writer: MessageWriter<FadeToBlack>,
                mut commands: Commands| {
                fade_writer.write(FadeToBlack);
                commands.insert_resource(FadeToBlackTimer::to(IntroV2State::LoginForm));
            })
    ]
    }
}

/// The Start/Delete/Cancel row replacing [`control_buttons`] while a
/// character is selected. Spawned outside the `show_screen` fade flow, so
/// buttons and labels start fully visible.
pub(crate) fn selected_control_buttons(assets: &IntroV2Assets, fonts: &FontAssets) -> impl Scene {
    let start_font = fonts.nine.clone();
    let delete_font = fonts.nine.clone();
    let cancel_font = fonts.nine.clone();
    let start_sound = assets.sound_button_sound_a.clone();
    let delete_sound = start_sound.clone();
    let cancel_sound = start_sound.clone();

    bsn! {
        SelectedCharControls
        Name("Selected Character Controls V2")
        Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Row,
            bottom: percent(7.5),
            right: percent(1),
            column_gap: px(15),
        }
        Children [
            @image_button(main_button_style(assets), MAIN_BUTTON_W, MAIN_BUTTON_H)
            StartButton
            ButtonSound({start_sound})
            Children [ @label("Start", start_font, 16.0) TextColor(Color::WHITE) ]
            on(on_start_activate)
        --
            @image_button(main_button_style(assets), MAIN_BUTTON_W, MAIN_BUTTON_H)
            ButtonSound({delete_sound})
            Children [ @label("Delete", delete_font, 16.0) TextColor(Color::WHITE) ]
            on(on_delete_activate)
        --
            @image_button(main_button_style(assets), MAIN_BUTTON_W, MAIN_BUTTON_H)
            ButtonSound({cancel_sound})
            Children [ @label("Cancel", cancel_font, 16.0) TextColor(Color::WHITE) ]
            on(on_selection_cancel_activate)
    ]
    }
}

/// Control row for a character inside the deletion-pending window: the
/// original swaps Start/Delete for **Restore + Cancel**
/// (`UIO_CTL_CHARACTER_DELETE_CONDITION`, `resinfo/pscharacterselect.txt`), so
/// a pending character can only be recovered or deselected — not started, and
/// not deleted again.
pub(crate) fn deleting_control_buttons(
    assets: &IntroV2Assets,
    fonts: &FontAssets,
    ui_strings: &ClientUiStrings,
) -> impl Scene {
    let restore_font = fonts.nine.clone();
    let cancel_font = fonts.nine.clone();
    let restore_sound = assets.sound_button_sound_a.clone();
    let cancel_sound = restore_sound.clone();
    // Captions come from the user's own PK2 (`UIO_STT_CHAR_RECOVERY` =
    // "Restore"), not from invented wording.
    let restore_label = ui_strings
        .get_or("UIO_STT_CHAR_RECOVERY", "Restore")
        .to_string();

    bsn! {
        SelectedCharControls
        Name("Deleting Character Controls V2")
        Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Row,
            bottom: percent(7.5),
            right: percent(1),
            column_gap: px(15),
        }
        Children [
            @image_button(main_button_style(assets), 91.0, 41.0)
            ButtonSound({restore_sound})
            Children [ @label(&restore_label, restore_font, 16.0) TextColor(Color::WHITE) ]
            on(on_restore_activate)
        --
            @image_button(main_button_style(assets), 91.0, 41.0)
            ButtonSound({cancel_sound})
            Children [ @label("Cancel", cancel_font, 16.0) TextColor(Color::WHITE) ]
            on(on_selection_cancel_activate)
    ]
    }
}

fn spawn_default_controls(
    commands: &mut Commands,
    assets: &IntroV2Assets,
    fonts: &FontAssets,
    camera: Entity,
) {
    commands
        .spawn_scene(control_buttons(assets, fonts))
        .insert((UiTargetCamera(camera), IntroV2Ui));
}

pub fn spawn_control_buttons(
    mut commands: Commands,
    assets: Res<IntroV2Assets>,
    fonts: Res<FontAssets>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found");
        return;
    };

    spawn_default_controls(&mut commands, &assets, &fonts, camera);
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
/// it into the world) would block the Start button forever.
pub fn reset_join_state(mut commands: Commands) {
    commands.remove_resource::<PendingWorldJoin>();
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

    let base = (char_select_scene.0.cam_base() + char_select_scene.0.cam_offset())
        * Vec3::new(-1.0, 1.0, 1.0);

    transform.translation = origin.to_render(base);
    commands.entity(entity).insert(TweenAnim::new(
        char_select_scene.0.get_init_camera_anim(origin.0),
    ));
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
    existing_characters: Query<Entity, With<SelectableCharacterV2>>,
) {
    let char_data = &tables.character_data;
    for res in reader.read() {
        if let Some(err) = res.error_code {
            error!("[CharacterSelectionAction] Error : {}", err);
            // A rejected list request carries no roster. Rendering on past it
            // used to build the lineup from whatever the last frame held.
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
            // The server sends a list response more than once — a failed
            // action can arrive twice byte-identical, 20 ms apart, and the
            // packet model says so (`CharacterSelectionActionResponse`).
            // Spawning without clearing first stacked a second lineup on top
            // of the first; the delete path has always cleared.
            for entity in existing_characters.iter() {
                commands.entity(entity).despawn();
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
    roots: Query<(Entity, &GlobalTransform, Option<&PreviewHitProxy>), With<SelectableCharacterV2>>,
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
        let size = ((max - min) * HIT_PROXY_PADDING).max(Vec3::splat(HIT_PROXY_MIN_EXTENT));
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
    transforms: Query<&Transform, With<SelectableCharacterV2>>,
    cam_query: Query<
        (Entity, &Transform),
        (With<CinematicCamera2>, Without<SelectableCharacterV2>),
    >,
    mut commands: Commands,
) {
    if selected.is_some() || click.button != PointerButton::Primary {
        return;
    }

    // the event bubbled up from a leaf mesh; `entity` is the propagation
    // target the observer sits on, i.e. the character root
    let root = click.entity;
    let Ok(char_transform) = transforms.get(root) else {
        return;
    };
    let Ok((cam_entity, cam_transform)) = cam_query.single() else {
        return;
    };

    // Like the vanilla client, the zoom targets the clicked character
    // itself, not an authored scene pose (the YAML select keyframes are
    // untuned and frame nothing): the camera stops in front of the
    // character — approaching from wherever the camera currently is — at
    // head height, looking at the upper body.
    let char_pos = char_transform.translation;
    let char_scale = char_transform.scale.y;
    let mut toward_cam = cam_transform.translation - char_pos;
    toward_cam.y = 0.0;
    let toward_cam = toward_cam.normalize_or(Vec3::Z);

    let target_pos =
        char_pos + toward_cam * CAMERA_ZOOM_DISTANCE + Vec3::Y * (CAMERA_ZOOM_HEIGHT * char_scale);
    let focus = char_pos + Vec3::Y * (CHAR_FOCUS_HEIGHT * char_scale);
    let target_rot = Transform::from_translation(target_pos)
        .looking_at(focus, Vec3::Y)
        .rotation;

    commands
        .entity(cam_entity)
        .insert(TweenAnim::new(keyframe_tween(
            cam_transform.translation,
            target_pos,
            cam_transform.rotation,
            target_rot,
            CAMERA_ZOOM_DURATION,
        )));
    commands.insert_resource(SelectedCharacterV2(root));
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
    let Some((end_pos, end_rot)) = char_select_scene.0.init_camera_end_pose(origin.0) else {
        return;
    };

    commands
        .entity(cam_entity)
        .insert(TweenAnim::new(keyframe_tween(
            cam_transform.translation,
            end_pos,
            cam_transform.rotation,
            end_rot,
            CAMERA_ZOOM_DURATION,
        )));
}

pub fn spawn_selection_ui(
    selected: Res<SelectedCharacterV2>,
    info_query: Query<&CharacterInfoV2>,
    controls: Query<Entity, With<CharSelectControls>>,
    tables: Res<Tables>,
    assets: Res<IntroV2Assets>,
    fonts: Res<FontAssets>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut char_info: ResMut<CharInfo>,
    mut remain: ResMut<DeleteRemain>,
    mut windows: Windows,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(info) = info_query.get(selected.0) else {
        return;
    };
    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found");
        return;
    };

    for entity in controls.iter() {
        commands.entity(entity).despawn();
    }
    char_info.0 = Some(Shown::of(&info.0, &tables.level_data));
    windows.open(CharInfoWindow::ID);
    // A character awaiting deletion gets Restore + Cancel instead of
    // Start/Delete/Cancel (#202), and the time it still has.
    if info.0.is_deleting {
        if let Some(minutes) = info.0.deletion_time {
            *remain = DeleteRemain::of(minutes, ui_strings);
            windows.open(CharRemainWindow::ID);
        }
        commands
            .spawn_scene(deleting_control_buttons(&assets, &fonts, &ui_strings))
            .insert((UiTargetCamera(camera), IntroV2Ui));
    } else {
        commands
            .spawn_scene(selected_control_buttons(&assets, &fonts))
            .insert((UiTargetCamera(camera), IntroV2Ui));
    }
}

/// Tears the selection UI down and brings the Create/Cancel row back once
/// the selection resource disappears (Cancel or successful deletion). The
/// respawned row starts transparent, so `show_screen::<CharSelectControls>`
/// is chained after this system to fade it in.
pub fn on_deselect(
    selection_ui: Query<Entity, With<SelectedCharControls>>,
    existing_controls: Query<(), With<CharSelectControls>>,
    mut windows: Windows,
    assets: Res<IntroV2Assets>,
    fonts: Res<FontAssets>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    for entity in selection_ui.iter() {
        commands.entity(entity).despawn();
    }
    for id in [
        CharInfoWindow::ID,
        CharDeleteWindow::ID,
        CharRemainWindow::ID,
    ] {
        windows.close(id);
    }

    // `resource_removed` can fire once spuriously when the state is
    // re-entered (the resource was dropped while this system wasn't
    // running), so never stack a second row onto an existing one.
    if !existing_controls.is_empty() {
        return;
    }
    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found");
        return;
    };
    spawn_default_controls(&mut commands, &assets, &fonts, camera);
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

/// The shared `warning_button.ddj` three-state style. Both confirm modals in
/// the intro (delete on char-select, create on char-create) sit on the same
/// 76x32 art, so they share one style rather than each minting their own.
pub(super) fn warning_button_style(assets: &IntroV2Assets) -> ImageButtonStyle {
    ImageButtonStyle {
        normal: assets.warning_button.clone(),
        hover: assets.warning_button_focus.clone(),
        press: assets.warning_button_press.clone(),
        ..Default::default()
    }
}

/// Button geometry from `resinfo/pscharacterselect.txt`: every `GDR_BTN_*` on
/// this screen is `0,0,92,41` (we had 91 wide).
const MAIN_BUTTON_W: f32 = 92.0;
const MAIN_BUTTON_H: f32 = 41.0;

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
    if windows.is_open(CharDeleteWindow::ID) {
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
    *warning = DeleteWarning::of(&info.0.name, &tables.ui_strings);
    windows.open(CharDeleteWindow::ID);
}

/// `Activate` observer of the warning's Delete button: sends the deletion
/// request and closes the warning; [`on_character_delete_response`] handles
/// the outcome.
pub fn on_delete_confirm_activate(
    _activate: On<Activate>,
    selected: Option<Res<SelectedCharacterV2>>,
    info_query: Query<&CharacterInfoV2>,
    out: NetOut,
    mut windows: Windows,
) {
    windows.close(CharDeleteWindow::ID);

    let Some(selected) = selected else {
        return;
    };
    let Ok(info) = info_query.get(selected.0) else {
        return;
    };

    out.send(CharacterSelectionActionRequest {
        action: CharacterSelectionAction::Delete,
        name: Some(info.0.name.clone()),
        create: None,
    });
}

/// `Activate` observer of the Restore button shown for a deletion-pending
/// character: sends action 5 with the character's name (same wire shape as
/// Delete). [`on_character_delete_response`] handles the outcome.
///
/// Restore undoes a destructive action rather than performing one, so it sends
/// directly. The original does also carry a confirm dialog for it
/// (`UIO_STT_CHAR_RECOVERY_CONFIRM`) — see the PR for why that is left out here.
pub fn on_restore_activate(
    _activate: On<Activate>,
    selected: Option<Res<SelectedCharacterV2>>,
    info_query: Query<&CharacterInfoV2>,
    out: NetOut,
) {
    let Some(selected) = selected else {
        return;
    };
    let Ok(info) = info_query.get(selected.0) else {
        return;
    };

    out.send(CharacterSelectionActionRequest {
        action: CharacterSelectionAction::Restore,
        name: Some(info.0.name.clone()),
        create: None,
    });
}

/// Handles the server's answer to a deletion or restore request: on success the
/// camera flies back out and the lobby is rebuilt from a fresh list request (a
/// deleted character then shows its deletion countdown state; a restored one is
/// back to normal).
pub fn on_character_delete_response(
    mut reader: MessageReader<CharacterSelectionActionResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    characters: Query<Entity, With<SelectableCharacterV2>>,
    out: NetOut,
    cam_query: Query<(Entity, &Transform), With<CinematicCamera2>>,
    char_select_scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    for res in reader.read() {
        let action = match res.action {
            CharacterSelectionAction::Delete => "deletion",
            CharacterSelectionAction::Restore => "restore",
            _ => continue,
        };

        if res.result == 1 {
            zoom_out_camera(&cam_query, &char_select_scene, &origin, &mut commands);
            commands.remove_resource::<SelectedCharacterV2>();
            for entity in characters.iter() {
                commands.entity(entity).despawn();
            }
            send_character_list_request(&out);
        } else {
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

/// Fullscreen overlay shown while the world join is in flight, reusing the
/// vanilla loading artwork.
fn join_loading_overlay(assets: &IntroV2Assets, fonts: &FontAssets) -> impl Scene {
    let background = assets.loading_background.clone();
    let font = fonts.nine.clone();

    bsn! {
        JoinLoadingOverlay
        Name("Join Loading Overlay V2")
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
        }
        BackgroundColor(Color::BLACK)
        layer::LOADING
        Pickable::IGNORE
        Children [
            ImageNode { image: {background} }
            Node { max_width: percent(100), max_height: percent(100) }
            Pickable::IGNORE
        --
            @label("Joining world...", font, 16.0)
            TextColor(Color::WHITE)
            Node { position_type: PositionType::Absolute, bottom: percent(10) }
    ]
    }
}

/// `Activate` observer of the Start button: sends the join request and
/// covers the screen with the loading overlay right away — deliberately no
/// fade animation.
pub fn on_start_activate(
    activate: On<Activate>,
    pending: Option<Res<PendingWorldJoin>>,
    selected: Option<Res<SelectedCharacterV2>>,
    info_query: Query<&CharacterInfoV2>,
    out: NetOut,
    assets: Res<IntroV2Assets>,
    fonts: Res<FontAssets>,
    cam_query: Query<Entity, With<Camera2d>>,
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
    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found");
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
    commands
        .spawn_scene(join_loading_overlay(&assets, &fonts))
        .insert((UiTargetCamera(camera), IntroV2Ui));
}

/// Handles the join response: enters the world scene on success, otherwise
/// tears the loading overlay down again and re-enables the Start button.
pub fn on_character_join_response(
    mut reader: MessageReader<CharacterJoinResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut next_scene: ResMut<NextState<SceneState>>,
    overlay_query: Query<Entity, With<JoinLoadingOverlay>>,
    start_buttons: Query<Entity, (With<StartButton>, With<InteractionDisabled>)>,
    tables: Res<Tables>,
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
            for entity in overlay_query.iter() {
                commands.entity(entity).despawn();
            }
            for entity in start_buttons.iter() {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
            commands.remove_resource::<PendingWorldJoin>();
        }
    }
}

pub fn despawn_controls(query: Query<Entity, With<CharSelectControls>>, mut commands: Commands) {
    for entity in query.iter() {
        commands.entity(entity).despawn();
    }
}

/// Despawns the selection UI (info box, Start/Delete/Cancel row, modal) and
/// drops the selection when the character list state is left.
pub fn despawn_selection_ui(
    query: Query<Entity, With<SelectedCharControls>>,
    mut windows: Windows,
    mut commands: Commands,
) {
    for entity in query.iter() {
        commands.entity(entity).despawn();
    }
    for id in [
        CharInfoWindow::ID,
        CharDeleteWindow::ID,
        CharRemainWindow::ID,
    ] {
        windows.close(id);
    }
    commands.remove_resource::<SelectedCharacterV2>();
}

pub fn despawn_characters(
    query: Query<Entity, With<SelectableCharacterV2>>,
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

    /// Every `GDR_BTN_*` on this screen is `0,0,92,41` in
    /// `resinfo/pscharacterselect.txt` — we rendered them 91 wide (#273).
    #[test]
    fn main_buttons_match_the_resinfo_rect() {
        assert_eq!((MAIN_BUTTON_W, MAIN_BUTTON_H), (92.0, 41.0));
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
