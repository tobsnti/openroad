use crate::plugins::cos::{interacts_as_character, CosEntity};
use crate::plugins::cursor::interactions::entity_select::HoveredEntity;
use crate::plugins::foes::Foes;
use crate::plugins::net::entities::{CharacterRef, RemoteEntity};
use crate::plugins::net::stall::StallOwner;
use crate::plugins::textdata::Tables;
use bevy::asset::LoadState;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::ui::OverflowAxis;
use bevy::window::{CursorIcon, CustomCursor, CustomCursorImage};
use bevy_egui::EguiContexts;

pub mod interactions;
pub mod pickable_mesh_picking;

/// The camera the cursor ray is cast from. Its ray is what every click
/// consumer reads: entity selection (`interactions::entity_select`) and
/// click-to-move (`plugins::nav::decal`).
#[derive(Component, Default)]
pub struct GameCursorCamera {
    pub(crate) cursor_ray: Option<Ray3d>,
}

/// What the player carries on the cursor: an item, a skill. The click that puts it down is no
/// step (`plugins::nav::decal`).
#[derive(Component, Default)]
pub struct Carried;

/// True when the pointer is over a pickable UI node. A click there belongs to
/// the window under it, so it must not also reach the world: neither as a move
/// order (`plugins::nav::decal`) nor as the target menu (`hud::target_menu`).
pub fn pointer_over_ui(hover_map: Res<HoverMap>, ui_nodes: Query<(), With<Node>>) -> bool {
    hover_map
        .values()
        .flat_map(|hits| hits.keys())
        .any(|entity| ui_nodes.contains(*entity))
}

/// A node that does something of its own with the wheel, as a map that it zooms.
#[derive(Component)]
pub struct TakesWheel;

/// True when the pointer is over a list that scrolls or over what [`TakesWheel`]. The wheel moves
/// that then, and the camera stays where it is. Over the rest of a window it is the camera's, as in
/// the original
/// [F OpenVSRO, e404152d5: `CIFScrollManager::OnMouseWheel`, `CGWnd::OnMouseWheel`].
pub fn pointer_over_wheel_taker(
    hover_map: Res<HoverMap>,
    nodes: Query<(&Node, Has<TakesWheel>)>,
    parents: Query<&ChildOf>,
) -> bool {
    let takes = |entity| {
        let node = nodes.get(entity);
        node.is_ok_and(|(node, takes)| takes || node.overflow.y == OverflowAxis::Scroll)
    };
    hover_map
        .values()
        .flat_map(|hits| hits.keys())
        .any(|entity| takes(*entity) || parents.iter_ancestors(*entity).any(takes))
}

/// Which cursor image is (or should be) shown, resolved from the hover target.
/// What shows which follows the original's cursor of the object under the mouse
/// [F OpenVSRO, e404152d5: CGInterface::OnTimer]. The original keeps its
/// pictures in its executable, not in its data, so ours are cut from our own
/// sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorKind {
    Default,
    /// Sword — hovering a monster.
    Attack,
    /// Chat bubble — hovering an NPC.
    Talk,
    /// Open hand — hovering an item on the ground.
    PickUp,
    /// Closed hand — the same while the left button is down.
    PickUpPressed,
    /// Amulet — hovering a teleport gate.
    Teleport,
    /// Bag — hovering a player who keeps a stall.
    Stall,
    /// Arrow with a cross — an item is armed and waiting for the player to click
    /// what it acts on (`hud::inventory::use_on_item` — pet revival and its
    /// siblings). Unlike the others this is **not** a function of what is
    /// hovered: it wins over them for as long as the item stays armed, which is
    /// what makes the mode visible.
    Targeting,
}

/// Every cursor: its image in `assets/` and its click point. The tool
/// `tools/src/bin/cut_cursors.rs` cuts the images and prints the hotspots, each
/// on the tip of its sprite.
const CURSORS: [(CursorKind, &str, (u16, u16)); 8] = [
    (CursorKind::Default, "cursors/Cursor3.png", (1, 1)),
    (CursorKind::Attack, "cursors/cursor_attack.png", (1, 0)),
    (CursorKind::Talk, "cursors/cursor_talk.png", (5, 3)),
    (CursorKind::PickUp, "cursors/cursor_pick_up.png", (3, 1)),
    (
        CursorKind::PickUpPressed,
        "cursors/cursor_pick_up_pressed.png",
        (3, 1),
    ),
    (CursorKind::Teleport, "cursors/cursor_teleport.png", (2, 2)),
    (CursorKind::Stall, "cursors/cursor_stall.png", (2, 4)),
    (
        CursorKind::Targeting,
        "cursors/cursor_targeting.png",
        (1, 0),
    ),
];

/// The images of [`CURSORS`], in its order, loaded once at startup.
#[derive(Resource)]
struct GameCursors(Vec<Handle<Image>>);

impl GameCursors {
    /// Image + click-point hotspot of a kind.
    fn get(&self, kind: CursorKind) -> (&Handle<Image>, (u16, u16)) {
        let index = CURSORS
            .iter()
            .position(|(each, ..)| *each == kind)
            .expect("every cursor kind is in CURSORS");
        (&self.0[index], CURSORS[index].2)
    }
}

pub struct CursorPlugin;

impl Plugin for CursorPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, setup_cursor)
            .add_systems(Update, (update_cursor_icon, move_cursor))
            .add_plugins(interactions::CursorInteractionsPlugin)
            .add_plugins(interactions::entity_select::EntitySelectionPlugin)
            .add_plugins(interactions::npcs::NpcInteractionPlugin);
    }
}

fn setup_cursor(mut commands: Commands, asset_server: Res<AssetServer>) {
    let images = CURSORS.iter().map(|(_, path, _)| asset_server.load(*path));
    commands.insert_resource(GameCursors(images.collect()));
}

/// Swap the OS cursor with the hover context: sword over monsters, chat bubble
/// over NPCs, a hand over items on the ground, the amulet over teleport gates,
/// the bag over stalls, the plain arrow otherwise. Only touches the window when
/// the wanted kind changes (and its image finished loading) — also handles the
/// initial arrow apply on startup, since `applied` starts as `None`.
///
/// "NPC" here means a *dialog* NPC. A COS spawns as one and is not: see
/// [`interacts_as_character`].
fn update_cursor_icon(
    windows: Query<Entity, With<Window>>,
    cursors: Res<GameCursors>,
    asset_server: Res<AssetServer>,
    hovered: Res<HoveredEntity>,
    kinds: Query<(&RemoteEntity, Option<&CharacterRef>, Has<StallOwner>)>,
    cos: Query<(), With<CosEntity>>,
    foes: Foes,
    armed: Option<Res<crate::plugins::hud::inventory::use_on_item::PendingItemUse>>,
    mouse: Res<ButtonInput<MouseButton>>,
    tables: Option<Res<Tables>>,
    mut applied: Local<Option<CursorKind>>,
    mut commands: Commands,
) {
    // A gate is a building of the teleport table; it has no characterdata row.
    let gate = |reference: Option<&CharacterRef>| {
        reference
            .zip(tables.as_deref())
            .is_some_and(|(reference, tables)| {
                tables.teleport.owner_name_key(reference.0 as i32).is_some()
            })
    };
    // An armed item outranks the hover: the whole point of the mode is that
    // the cursor stops describing what is under it and starts describing what
    // the next click will do.
    let wanted = if armed.is_some_and(|armed| armed.is_armed()) {
        CursorKind::Targeting
    } else {
        match hovered.0 {
            Some(entity) => match kinds.get(entity) {
                _ if foes.contains(entity) => CursorKind::Attack,
                Ok((_, _, true)) => CursorKind::Stall,
                // Other characters get the plain cursor — and a COS counts as one,
                // so the talk cursor no longer appears over somebody's pet
                // promising a dialog that has no business existing.
                Ok((kind, ..)) if interacts_as_character(kind, cos.contains(entity)) => {
                    CursorKind::Default
                }
                Ok((RemoteEntity::Monster, ..)) => CursorKind::Attack,
                Ok((RemoteEntity::Npc, reference, _)) if gate(reference) => CursorKind::Teleport,
                Ok((RemoteEntity::Npc, ..)) => CursorKind::Talk,
                Ok((RemoteEntity::Item, ..)) if mouse.pressed(MouseButton::Left) => {
                    CursorKind::PickUpPressed
                }
                Ok((RemoteEntity::Item, ..)) => CursorKind::PickUp,
                _ => CursorKind::Default,
            },
            None => CursorKind::Default,
        }
    };
    if *applied == Some(wanted) {
        return;
    }
    let (handle, hotspot) = cursors.get(wanted);
    if !matches!(asset_server.load_state(handle), LoadState::Loaded) {
        return;
    }
    let Ok(window_entity) = windows.single() else {
        return;
    };
    commands
        .entity(window_entity)
        .insert(CursorIcon::Custom(CustomCursor::Image(CustomCursorImage {
            handle: handle.clone(),
            hotspot,
            ..default()
        })));
    *applied = Some(wanted);
}

fn move_cursor(
    windows: Query<&Window>,
    mut cursor_cameras_query: Query<(&mut GameCursorCamera, &Camera, &GlobalTransform)>,
    mut egui_contexts: EguiContexts,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let position = window.cursor_position();

    // Suppress world interactions while the pointer is over an egui window
    // (debug panels): otherwise a click on the UI would fall through and, e.g.,
    // move the player. Leaving the ray `None` disables every ray-based cursor
    // interaction for this frame.
    let over_egui = egui_contexts
        .ctx_mut()
        .map(|ctx| ctx.is_pointer_over_egui() || ctx.egui_wants_pointer_input())
        .unwrap_or(false);

    for (mut game_cursor_camera, camera, camera_transform) in cursor_cameras_query.iter_mut() {
        if !camera.is_active || over_egui {
            game_cursor_camera.cursor_ray = None;
            continue;
        }

        let Some(position) = position else {
            game_cursor_camera.cursor_ray = None;
            continue;
        };

        game_cursor_camera.cursor_ray = camera.viewport_to_world(camera_transform, position).ok();
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::PointerId;

    #[test]
    fn the_wheel_belongs_to_the_list_around_the_row_under_the_pointer() {
        let mut world = World::new();
        for (overflow, of_the_list) in [(Overflow::scroll_y(), true), (Overflow::visible(), false)]
        {
            let around = world
                .spawn(Node {
                    overflow,
                    ..default()
                })
                .id();
            let row = world.spawn((Node::default(), ChildOf(around))).id();
            let hits = [(row, HitData::new(row, 0.0, None, None))];
            let mut hover_map = HoverMap::default();
            hover_map.insert(PointerId::Mouse, hits.into_iter().collect());
            world.insert_resource(hover_map);

            let is_taken = world.run_system_cached(pointer_over_wheel_taker);
            assert_eq!(is_taken.expect("the system runs"), of_the_list);
            world.entity_mut(around).insert(TakesWheel);
            let is_taken = world.run_system_cached(pointer_over_wheel_taker);
            assert!(is_taken.expect("the system runs"), "a map takes it, too");
        }
    }

    /// A missing cursor image compiles and runs: the asset server logs it once
    /// per start and that cursor never shows. So every image of the table must
    /// be in `assets/`, which `assets/.gitignore` has to let through.
    #[test]
    fn every_cursor_image_is_shipped() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        for (_, path, _) in CURSORS {
            assert!(
                assets.join(path).is_file(),
                "cursor image {path} is not in assets/"
            );
        }
    }
}
