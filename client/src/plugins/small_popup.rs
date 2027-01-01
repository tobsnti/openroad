//! The vanilla `mframe_wnd_` window frame, drawn by hand for the options window.
//!
//! Idea: windows of the window service get their frame, title and place from
//! `ginterface.txt`, so the "small popup" shell this module held (a copy of the
//! System window's chrome) has no user left — the System menu is such a window
//! now. One function stays, for the options window, until that moves onto the
//! service too (P24 S3); this module goes with it.

use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::*;

use crate::plugins::hud::game_window::edge_image_mode;

// The window frame is a 9-slice built from 8 `mframe_wnd_*` border pieces around
// a tiled centre (`com_bg_tile_b`). Border track sizes are the texture
// dimensions: left/right columns 40px, top row 68px, bottom row 48px.
const FRAME_DIR: &str = "media://interface/frame/mframe_wnd_";
const BG_TILE_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_b.ddj";
const FRAME_L: f32 = 40.0;
const FRAME_R: f32 = 40.0;
const FRAME_T: f32 = 68.0;
const FRAME_B: f32 = 48.0;

/// The 9-slice window frame: 8 `mframe_wnd_*` border pieces laid out in a 3x3
/// CSS grid (corners fixed to their texture size, edges filled as on every
/// other window) around a `com_bg_tile_b` centre that repeats. `pub(crate)`:
/// the options window reuses the same vanilla frame at its own size.
pub(crate) fn spawn_frame(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
) {
    let piece = |name: &str| ImageNode {
        image: asset_server.load(format!("{FRAME_DIR}{name}.ddj")),
        image_mode: edge_image_mode(name, 1.0),
        ..default()
    };
    let ground = ImageNode {
        image: asset_server.load(BG_TILE_DDJ),
        image_mode: NodeImageMode::Tiled {
            tile_x: true,
            tile_y: true,
            stretch_value: 1.0,
        },
        ..default()
    };
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                display: Display::Grid,
                grid_template_columns: vec![
                    RepeatedGridTrack::px(1, FRAME_L),
                    RepeatedGridTrack::flex(1, 1.0),
                    RepeatedGridTrack::px(1, FRAME_R),
                ],
                grid_template_rows: vec![
                    RepeatedGridTrack::px(1, FRAME_T),
                    RepeatedGridTrack::flex(1, 1.0),
                    RepeatedGridTrack::px(1, FRAME_B),
                ],
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|g| {
            // Row-major: TL, T, TR, L, centre, R, BL, B, BR.
            slice(g, piece("left_up"));
            slice(g, piece("mid_up"));
            slice(g, piece("right_up"));
            slice(g, piece("left_side"));
            slice(g, ground);
            slice(g, piece("right_side"));
            slice(g, piece("left_down"));
            slice(g, piece("mid_down"));
            slice(g, piece("right_down"));
        });
}

/// One grid cell of the frame, filled with its art.
fn slice(grid: &mut RelatedSpawnerCommands<ChildOf>, art: ImageNode) {
    grid.spawn((
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        art,
        Pickable::IGNORE,
    ));
}
