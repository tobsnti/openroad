//! The shared `msgbox2_window_` modal shell.
//!
//! Idea: every dialog-style popup in the original is **one art image with
//! absolutely-positioned children** — never the bordered `mframe_wnd_` chrome
//! that `hud/game_window.rs` builds. `docs/re/ui/message-box.md` §3 states it
//! after walking all 16 `ifmessagebox.txt` sections plus `ifconfirmbox.txt`,
//! `ifcheckconfirmwnd.txt` and `pscharacterselect.txt`'s `Warning`: every one
//! of them uses a dedicated static image or a tile composite, and none uses
//! `mframe_wnd_`. So this module owns a *shell*, not a frame ring — the
//! dimming scrim, the centred art plate, and the plate's interior arithmetic.
//!
//! Deliberately **not** a rows x cols layout model. The deleted
//! `plugins/ui/message_box.rs` (removed in `d5716e2`) modelled a dialog as a
//! grid; `message-box.md` §8-1 refutes that, because the data authors every
//! child at its own rect inside the plate.
//!
//! Interior arithmetic, from the art and confirmed by an authored rect:
//! `msgbox2_window_left_up.ddj` is **16x40** and `_left_down.ddj` **16x16**
//! (DDS headers, cited in PR #621), so the plate insets its interior by 16 at
//! the sides, 40 at the top and 16 at the bottom. `ifpartymatch.txt` closes it
//! independently: `GDR_PARTYMATCH_REGISTER` is `0,0,314,373` with `_MAIN_BG`
//! `16,40,282,317` — `314 - 32 == 282` and `373 - 40 - 16 == 317`
//! (`docs/re/ui/hud-party-matching.md` §3.10).

use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::*;

use crate::plugins::hud::game_window::{abs_node, art_piece, edge_image_mode};
use crate::plugins::hud::scale::hud_scale;

/// The 8 pieces of the `msgbox2_window_` ring, measured from their DDS headers:
/// the corners are 16 wide with a 40-tall top row and a 16-tall bottom row, the
/// mid pieces are 64 wide, and the two side pieces are 16x64.
pub const MODAL_FRAME_DIR: &str = "media://interface/messagebox/msgbox2_window_";

/// Side inset of the `msgbox2_window_` plate (`_left_up.ddj` is 16 wide).
pub const MODAL_SIDE: f32 = 16.0;
/// Top inset — the plate's top strip (`_left_up.ddj` is 40 tall).
pub const MODAL_TOP: f32 = 40.0;
/// Bottom inset (`_left_down.ddj` is 16 tall).
pub const MODAL_BOTTOM: f32 = 16.0;

/// Dimming scrim behind a modal.
///
/// **openroad convention, not the original's.** No dialog in the corpus
/// authors a backdrop, and the hosts that place these boxes carry degenerate
/// rects (`pstitle.txt:6` `GDR_CMB_CONFIRMBOX` is `0,0,1,1`), so both the
/// centring and the dimming are ours. It stays because it is also what makes
/// a modal modal: the scrim swallows clicks on the screen behind it.
pub const MODAL_SCRIM: Color = Color::srgba(0.0, 0.0, 0.0, 0.75);

/// Interior rect `(left, top, width, height)` of a plate of the given outer
/// size, in plate-local coordinates.
///
/// Dialogs whose resinfo tree authors child rects in *window* coordinates (the
/// usual case, and both current callers) do not need this — their rects are
/// already absolute inside the plate. It exists so the inset is stated once
/// rather than re-measured per dialog.
pub fn modal_interior(width: f32, height: f32) -> (f32, f32, f32, f32) {
    (
        MODAL_SIDE,
        MODAL_TOP,
        width - 2.0 * MODAL_SIDE,
        height - MODAL_TOP - MODAL_BOTTOM,
    )
}

/// The fullscreen scrim a modal sits on: click-blocking, dimming, and the
/// thing that centres the plate — by flex, for the reason spelled out on
/// [`modal_scrim_node`].
pub fn modal_scrim() -> impl Scene {
    bsn! {
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
        }
        BackgroundColor({MODAL_SCRIM})
    }
}

/// The centred art plate. The caller passes the art's **native** size, so the
/// plate is never rescaled — a scaled plate would move every child rect the
/// data authors.
pub fn modal_plate(art: Handle<Image>, width: f32, height: f32) -> impl Scene {
    bsn! {
        ImageNode { image: {art}, image_mode: NodeImageMode::Stretch }
        Node {
            width: px(width),
            height: px(height),
        }
    }
}

/// The scrim as a plain bundle, for the dialogs built with `commands.spawn`
/// rather than as a BSN scene. Same node, same colour as [`modal_scrim`] —
/// which stays because the scene-built callers compose it with `bsn!`.
/// The scrim also **centres** its plate, and that is the point rather than a
/// detail: a plate was centred by giving it `position_type: Absolute` plus
/// `margin: Auto`, which is not what auto margins do. CSS (and taffy with it)
/// centres an absolutely positioned box through its margins only when the
/// opposite insets are both definite; with `left`/`top` left at `Auto` the box
/// falls back to its static position, i.e. the parent's start corner. That is
/// what put `choice_confirm` in the top-left with its title bar off-screen
/// (`evidence/gallery-2026-10-23/choice_confirm.png`).
///
/// Flex centring has no such precondition, so the scrim does it and the plate
/// is an ordinary child ([`modal_plate_node`]). The plate's own children stay
/// absolute against the plate, which is unaffected either way.
pub fn modal_scrim_node() -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(MODAL_SCRIM),
    )
}

/// A centred plate of the given native size, as a plain bundle. The size is the
/// art's own: a rescaled plate would move every child rect the data authors.
///
/// `Pickable::IGNORE` because the plate is a **positioning container**, not a
/// surface: it carries no art of its own (the frame and the background are
/// separate children), so it has nothing to be clicked. Every other dialog in
/// this tree marks its plate the same way — `choice_confirm`, `petition`,
/// `quest_reward_confirm`, `academy_appraisal` and `appearance_change` — and
/// this helper was the one plate that did not. A click that misses a control
/// then falls through to the scrim, which is what swallows it.
pub fn modal_plate_node(width: f32, height: f32, s: f32) -> impl Bundle {
    (
        Node {
            // An ordinary flex child: [`modal_scrim_node`] centres it, which
            // the `Absolute` + `margin: Auto` pair it replaces did not.
            width: Val::Px(width * s),
            height: Val::Px(height * s),
            ..default()
        },
        Pickable::IGNORE,
    )
}

/// A child of a plate, from its rect inside the plate.
pub fn plate_node(rect: (f32, f32, f32, f32)) -> Node {
    abs_node(rect, hud_scale())
}

/// Spawn the 8-piece `msgbox2_window_` ring as children of a plate of
/// `width` x `height`, leaving the interior to the caller.
///
/// The two side pieces **tile** vertically rather than stretch, like those of
/// the windows (`edge_image_mode`). That is measured, not assumed:
/// `msgbox2_window_left_side.ddj` is 16x64 with exactly 16 distinct rows
/// repeating at a period of 16.
pub fn spawn_modal_frame(
    parent: &mut RelatedSpawnerCommands<ChildOf>,
    asset_server: &AssetServer,
    width: f32,
    height: f32,
    s: f32,
) {
    let inner_w = (width - 2.0 * MODAL_SIDE).max(0.0);
    let inner_h = (height - MODAL_TOP - MODAL_BOTTOM).max(0.0);
    let pieces: [(&str, (f32, f32, f32, f32)); 8] = [
        ("left_up", (0.0, 0.0, MODAL_SIDE, MODAL_TOP)),
        ("mid_up", (MODAL_SIDE, 0.0, inner_w, MODAL_TOP)),
        ("right_up", (width - MODAL_SIDE, 0.0, MODAL_SIDE, MODAL_TOP)),
        ("left_side", (0.0, MODAL_TOP, MODAL_SIDE, inner_h)),
        (
            "right_side",
            (width - MODAL_SIDE, MODAL_TOP, MODAL_SIDE, inner_h),
        ),
        (
            "left_down",
            (0.0, height - MODAL_BOTTOM, MODAL_SIDE, MODAL_BOTTOM),
        ),
        (
            "mid_down",
            (MODAL_SIDE, height - MODAL_BOTTOM, inner_w, MODAL_BOTTOM),
        ),
        (
            "right_down",
            (
                width - MODAL_SIDE,
                height - MODAL_BOTTOM,
                MODAL_SIDE,
                MODAL_BOTTOM,
            ),
        ),
    ];
    for (piece, rect) in pieces {
        let image = asset_server.load(format!("{MODAL_FRAME_DIR}{piece}.ddj"));
        parent.spawn(art_piece(image, edge_image_mode(piece, s), rect, s));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bevy::ui::{ComputedNode, UiGlobalTransform};

    use super::*;
    use crate::plugins::hud::window_smoke::layout_app;

    /// The insets are the art's, and one authored rect closes on them from the
    /// other side: `GDR_PARTYMATCH_REGISTER` `0,0,314,373` with `_MAIN_BG`
    /// `16,40,282,317` (`hud-party-matching.md` §3.10).
    #[test]
    fn the_plate_insets_match_the_msgbox2_art() {
        assert_eq!((MODAL_SIDE, MODAL_TOP, MODAL_BOTTOM), (16.0, 40.0, 16.0));
        assert_eq!(modal_interior(314.0, 373.0), (16.0, 40.0, 282.0, 317.0));
    }

    /// The two modals this shell now carries keep their own authored sizes —
    /// the shell owns the chrome, not the geometry (#664 acceptance 2).
    #[test]
    fn the_shell_does_not_own_dialog_sizes() {
        // captcha: 400x180 (`ifconfirmbox.txt` art), delete: 344x192
        // (`warning_delete.ddj`). Both are the caller's, and both are larger
        // than the insets they sit in.
        for (w, h) in [(400.0, 180.0), (344.0, 192.0)] {
            let (left, top, iw, ih) = modal_interior(w, h);
            assert_eq!((left, top), (MODAL_SIDE, MODAL_TOP));
            assert!(iw > 0.0 && ih > 0.0, "{w}x{h} has no interior");
        }
    }

    /// Centring is the scrim's job, not an auto margin's. A plate that asks
    /// for `position_type: Absolute` and `margin: Auto` lands in the top-left
    /// corner, because auto margins only centre against definite opposite
    /// insets -- `choice_confirm` showed exactly that
    /// (`evidence/gallery-2026-10-23/choice_confirm.png`).
    #[test]
    fn the_scrim_centres_and_the_plate_does_not_try_to() {
        let mut world = World::new();
        let scrim = world.spawn(modal_scrim_node()).id();
        let node = world.get::<Node>(scrim).unwrap();
        assert_eq!(node.justify_content, JustifyContent::Center);
        assert_eq!(node.align_items, AlignItems::Center);

        let plate = world.spawn(modal_plate_node(100.0, 50.0, 2.0)).id();
        let node = world.get::<Node>(plate).unwrap();
        assert_eq!(node.position_type, PositionType::Relative);
        assert_eq!(node.margin, UiRect::default());
        assert_eq!((node.width, node.height), (Val::Px(200.0), Val::Px(100.0)));
    }

    /// The size of the screen puts a plate anywhere, also between two pixels. A gap
    /// or an overlap in its three rows of three would be a fifth edge.
    #[test]
    fn the_frame_and_the_interior_touch_wherever_the_plate_lies() {
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        let server = app.world().resource::<AssetServer>().clone();
        let mut commands = app.world_mut().commands();
        let plates = [0.0, 0.25, 0.5, 0.75].map(|at| {
            let mut plate = commands.spawn(Node {
                position_type: PositionType::Absolute,
                left: Val::Px(at),
                top: Val::Px(at),
                ..default()
            });
            plate.with_children(|plate| {
                spawn_modal_frame(plate, &server, 439.0, 271.0, 1.5);
                plate.spawn(abs_node(modal_interior(439.0, 271.0), 1.5));
            });
            plate.id()
        });
        app.world_mut().flush();
        app.update();

        for plate in plates {
            let world = app.world();
            let (mut across, mut down) = (BTreeSet::new(), BTreeSet::new());
            for piece in world.get::<Children>(plate).unwrap().iter() {
                let middle = world.get::<UiGlobalTransform>(piece).unwrap().translation;
                let half = world.get::<ComputedNode>(piece).unwrap().size() / 2.0;
                for corner in [middle - half, middle + half] {
                    across.insert(corner.x.round() as i32);
                    down.insert(corner.y.round() as i32);
                }
            }
            assert_eq!((across.len(), down.len()), (4, 4), "{across:?} {down:?}");
        }
    }
}
