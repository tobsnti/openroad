//! Restore and record the positions of the windows the original persists.
//!
//! Idea: `hud/game_window.rs` gives every framed window a title-bar drag, and
//! until now the client threw the result away on despawn — reopening a window
//! always snapped it back to its spawn anchor. The original remembers ten of
//! its windows in `wndpos.dat`; we reproduce that *set* through
//! [`WndPosSlot`] and store the anchor in `user_settings.yaml` instead of the
//! original's file (see `settings::window_positions` for why).
//!
//! A window opts in by carrying [`PersistedWindow`] on its root. A window that
//! carries a [`Stand`] has a place of its own until the player drags it. The rest
//! is two systems and an observer:
//!
//! * **stand** — put a new window where the original has it, and again when the
//!   resolution changes or the minimap gets its place. The pages at the right
//!   stand under the minimap and above the underbar, which the original's rule
//!   does not know.
//! * **restore** — on spawn, apply the saved anchor if there is one. It rides
//!   `Added<PersistedWindow>` rather than a load-time latch, so a window that
//!   opens after the settings file loads still gets its position (#647: the
//!   apply mechanism is change detection, never `Plugin::build`).
//! * **record** — when the player lets go of a title bar, copy the anchor of
//!   *that* window into [`GameOptions`]. Writing during the drag would push a
//!   new value every frame, and `persistence::save_on_change` would rewrite
//!   the settings file every frame with it.
//!
//! **The restore is clamped, and that clamp is ours, not the data's.** A saved
//! position can be off-screen — the original's own sample stores `y = -8`, and
//! a resolution change can strand a window far outside the viewport. Since our
//! title bar *is* the drag handle, an off-screen title bar is an unrecoverable
//! window for a player who cannot drag it back (WCAG 2.2 AA, and
//! `docs/re/ui/wndpos-persistence.md` §8 step 5 calls for exactly this). So the
//! restore keeps the title bar reachable. No fidelity is lost: we never load
//! the original's file, so its legal negative offsets never reach this code.

use bevy::prelude::*;
use bevy::ui::UiSystems;
use sro_ui::screen::UiScreen;

use crate::plugins::hud::game_window::{anchor_of, ChromeDragTarget};
use crate::plugins::hud::minimap::MinimapRoot;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::underbar::ui::BAR_H;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::settings::window_positions::WndPosSlot;

/// Marks a window root whose position is remembered, and which slot it is.
#[derive(Component, Debug, Clone, Copy)]
pub struct PersistedWindow(pub WndPosSlot);

/// Where the original puts a window, for as long as the player has not dragged it
/// [F OpenVSRO, e404152d5: `CGInterface::ArrangeWindows`, `CIFMainPopup::SetPanel`].
#[derive(Component, Debug, Clone, Copy)]
pub enum Stand {
    /// At the right, between the minimap and the underbar: the bag and the pages of its frame.
    Right,
    /// At the left: the character page of that frame.
    Left,
    /// At the left and halfway up: a shop, a storage, the window of an NPC.
    LeftMiddle,
    /// In the middle of the screen: what an NPC shows besides its own window.
    Middle,
}

/// The gap to the side of the screen, in window units (`SCREEN_MARGIN`).
const SIDE_GAP: f32 = 80.0;

/// The room below the pages of the main window, in window units.
const BOTTOM_GAP: f32 = 200.0;

impl Stand {
    /// The `(right, top)` anchor of a window of `size` in a `viewport`, at HUD scale `s`.
    /// `minimap_bottom` is where the minimap ends, in the same units, or 0 without one.
    fn anchor(
        self,
        size: (f32, f32),
        viewport: (f32, f32),
        s: f32,
        minimap_bottom: f32,
    ) -> (f32, f32) {
        let at_right = SIDE_GAP * s;
        let at_left = viewport.0 - size.0 - SIDE_GAP * s;
        let low = viewport.1 - size.1 - BOTTOM_GAP * s;
        let halfway = (viewport.1 - size.1) / 2.0;
        let anchor = match self {
            // Ours, not the original's (ADR-0009): its rule clears the minimap from a screen
            // 798 units high (408 + 200 + 190); at HUD scale 1.5 a 1440 x 900 screen has 600.
            // Under the minimap, or where there is no room for both just above the underbar,
            // whose quick slots a dragged item has to reach.
            Stand::Right => (
                at_right,
                low.max(minimap_bottom.min(viewport.1 - size.1 - BAR_H * s)),
            ),
            Stand::Left => (at_left, low),
            Stand::LeftMiddle => (at_left, halfway),
            Stand::Middle => ((viewport.0 - size.0) / 2.0, halfway),
        };
        clamp_anchor(anchor, size, viewport)
    }
}

/// How much of a restored window must stay inside the viewport for its title
/// bar to remain grabbable. One title-bar height's worth of chrome.
const MIN_VISIBLE_PX: f32 = 48.0;

pub struct WindowPositionsPlugin;

impl Plugin for WindowPositionsPlugin {
    fn build(&self, app: &mut App) {
        // before the layout, so that a window is never drawn anywhere else first
        app.add_systems(
            PostUpdate,
            (stand_windows, restore_window_positions)
                .chain()
                .before(UiSystems::Layout),
        );
    }
}

/// Clamp a saved `(right, top)` anchor so the title bar stays reachable in a
/// `viewport`-sized window for a window of `size`.
///
/// The root is right/top anchored, so the window spans
/// `x = viewport.0 - right - width ..= viewport.0 - right`.
pub fn clamp_anchor(anchor: (f32, f32), size: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    let (right, top) = anchor;
    // at least MIN_VISIBLE_PX of the window inside the left and right edges
    let right_min = MIN_VISIBLE_PX - size.0;
    let right_max = (viewport.0 - MIN_VISIBLE_PX).max(right_min);
    // the title bar sits at the very top of the window, so it must not go
    // above the viewport at all — unlike the side edges there is nothing left
    // to grab once it does
    let top_max = (viewport.1 - MIN_VISIBLE_PX).max(0.0);
    (right.clamp(right_min, right_max), top.clamp(0.0, top_max))
}

/// The screen in UI pixels, the units of `Val::Px`.
fn viewport_size(screen: &UiScreen) -> (f32, f32) {
    screen
        .size()
        .map_or((1280.0, 720.0), |size| (size.x, size.y))
}

/// Where the minimap ends, in the units of the anchor (its node is in `Val::Px`, like the
/// windows'), or 0 while it has no place yet: `build_minimap` gives it one once its files load.
fn bottom_of_minimap(minimap: &Query<&Node, (With<MinimapRoot>, Without<Stand>)>) -> f32 {
    let Ok(node) = minimap.single() else {
        return 0.0;
    };
    match (node.top, node.height) {
        (Val::Px(top), Val::Px(height)) => top + height,
        _ => 0.0,
    }
}

/// Put the windows nobody has dragged where they stand.
fn stand_windows(
    screen: UiScreen,
    mut windows: Query<(Ref<Stand>, &mut Node)>,
    minimap: Query<&Node, (With<MinimapRoot>, Without<Stand>)>,
    mut last: Local<(f32, f32)>,
    mut last_minimap_bottom: Local<f32>,
) {
    let viewport = viewport_size(&screen);
    let resized = std::mem::replace(&mut *last, viewport) != viewport;
    let minimap_bottom = bottom_of_minimap(&minimap);
    let minimap_moved =
        std::mem::replace(&mut *last_minimap_bottom, minimap_bottom) != minimap_bottom;
    for (stand, mut node) in windows.iter_mut() {
        if !resized && !minimap_moved && !stand.is_added() {
            continue;
        }
        let (Val::Px(w), Val::Px(h)) = (node.width, node.height) else {
            continue;
        };
        let (right, top) = stand.anchor((w, h), viewport, hud_scale(), minimap_bottom);
        node.right = Val::Px(right);
        node.top = Val::Px(top);
    }
}

/// Apply the saved anchor to a window that just spawned.
fn restore_window_positions(
    options: Res<GameOptions>,
    screen: UiScreen,
    mut windows: Query<(Entity, &PersistedWindow, &mut Node), Added<PersistedWindow>>,
    mut commands: Commands,
) {
    if windows.is_empty() {
        return;
    }
    let viewport = viewport_size(&screen);
    for (root, persisted, mut node) in windows.iter_mut() {
        let Some(anchor) = options.windows.get(persisted.0) else {
            continue;
        };
        let (Val::Px(w), Val::Px(h)) = (node.width, node.height) else {
            continue;
        };
        let (right, top) = clamp_anchor(anchor, (w, h), viewport);
        node.right = Val::Px(right);
        node.top = Val::Px(top);
        commands.entity(root).remove::<Stand>();
    }
}

/// Record where the player let go of a window. An observer on its title bar: the pages
/// of the main window share a slot, so the ones that were not dragged must not write it.
pub(super) fn record_dragged_window(
    drag: On<PointerDragEnd>,
    targets: Query<&ChromeDragTarget>,
    windows: Query<(&PersistedWindow, &Node)>,
    mut options: ResMut<GameOptions>,
) {
    let Ok(target) = targets.get(drag.entity) else {
        return;
    };
    let Ok((persisted, node)) = windows.get(target.0) else {
        return;
    };
    let Some(anchor) = anchor_of(node) else {
        return;
    };
    // bypass_change_detection: writing the map is what decides whether the
    // settings file is rewritten, so only a real move may mark it changed
    let moved = options
        .bypass_change_detection()
        .windows
        .set(persisted.0, anchor);
    if moved {
        options.set_changed();
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use bevy::ui::UiScale;
    use bevy::window::PrimaryWindow;

    /// The bag stands at the right and the shop at the left, so what is bought or sold
    /// can be dragged from one to the other.
    #[test]
    fn the_bag_and_the_shop_never_overlap() {
        let screen = (1440.0, 900.0);
        for s in [1.0, 1.5] {
            let (bag, shop) = ((388.0 * s, 408.0 * s), (254.0 * s, 370.0 * s));
            let (bag_right, _) = Stand::Right.anchor(bag, screen, s, 0.0);
            let (shop_right, _) = Stand::LeftMiddle.anchor(shop, screen, s, 0.0);
            assert_eq!(bag_right, 80.0 * s);
            assert_eq!(screen.0 - shop_right - shop.0, 80.0 * s);
            assert!(bag_right + bag.0 < shop_right);
        }
        assert_eq!(
            Stand::Right.anchor((388.0, 408.0), screen, 1.0, 0.0),
            (80.0, 900.0 - 408.0 - 200.0)
        );
    }

    /// At the shipped HUD scale of 1.5 the original's rule puts the bag over the minimap on a
    /// screen 900 or 1080 high. It stands under the minimap instead, or just above the underbar
    /// where that leaves no room, and where the rule put it when that already cleared the minimap.
    #[test]
    fn the_bag_stands_under_the_minimap() {
        let s = 1.5;
        let bag = (388.0 * s, 408.0 * s);
        // the minimap's register rect `892,6,140,184` (`ginterface.txt:807`): top 6, height 184
        let minimap_bottom = (6.0 + 184.0) * s;
        for (screen, top) in [
            // under the minimap, which ends 285 down
            ((1920.0, 1080.0), 285.0),
            // the original's rule: 1440 - 612 - 300
            ((2560.0, 1440.0), 528.0),
            // no room for both: above the underbar, which is 78 high (900 - 612 - 78)
            ((1440.0, 900.0), 210.0),
            ((1280.0, 720.0), 30.0),
        ] {
            let anchor = Stand::Right.anchor(bag, screen, s, minimap_bottom);
            assert_eq!(anchor, (80.0 * s, top), "{screen:?}");
            assert!(
                anchor.1 + bag.1 <= screen.1 - BAR_H * s,
                "{screen:?}: covers the underbar"
            );
        }
    }

    /// The minimap has no place until its files have loaded (`build_minimap`), and a window
    /// is placed when it spawns: the bag moves under the minimap once that has its place.
    /// The screen is 570 high so that for every HUD scale from 1 to 2.25 the original's rule
    /// stands above the minimap's edge (310) and the underbar leaves room below it.
    #[test]
    fn the_bag_moves_under_a_minimap_that_is_placed_after_it() {
        let mut app = App::new();
        app.init_resource::<UiScale>()
            .add_systems(Update, stand_windows);
        app.world_mut().spawn((
            Window {
                resolution: (1000, 570).into(),
                ..default()
            },
            PrimaryWindow,
        ));
        let minimap = app.world_mut().spawn((MinimapRoot, Node::default())).id();
        let bag = Node {
            width: Val::Px(100.0),
            height: Val::Px(100.0),
            ..default()
        };
        let bag = app.world_mut().spawn((bag, Stand::Right)).id();
        let top = |app: &App| anchor_of(app.world().get::<Node>(bag).unwrap()).unwrap().1;
        app.update();
        let before = top(&app);
        {
            let mut node = app.world_mut().get_mut::<Node>(minimap).unwrap();
            node.top = Val::Px(10.0);
            node.height = Val::Px(300.0);
        }
        app.update();
        assert!(before < 310.0);
        assert_eq!(top(&app), 310.0);
    }

    /// A window follows the resolution until the player drags it.
    #[test]
    fn a_dragged_window_keeps_its_place() {
        let mut app = App::new();
        app.init_resource::<UiScale>()
            .add_systems(Update, stand_windows);
        let screen = app
            .world_mut()
            .spawn((
                Window {
                    resolution: (1440, 900).into(),
                    ..default()
                },
                PrimaryWindow,
            ))
            .id();
        let bag = Node {
            width: Val::Px(388.0),
            height: Val::Px(408.0),
            ..default()
        };
        let still = app.world_mut().spawn((bag.clone(), Stand::Right)).id();
        let dragged = app.world_mut().spawn((bag, Stand::Right)).id();
        let anchor = |app: &App, root| anchor_of(app.world().get::<Node>(root).unwrap());
        app.update();
        let before = anchor(&app, dragged);
        app.world_mut().entity_mut(dragged).remove::<Stand>();
        app.world_mut()
            .get_mut::<Window>(screen)
            .unwrap()
            .resolution
            .set(1024.0, 768.0);
        app.update();
        assert_eq!(anchor(&app, dragged), before);
        assert_ne!(anchor(&app, still), before);
    }

    /// A window in the middle stays in the middle at UiScale 1.5. Bevy draws
    /// `Val::Px` times `UiScale`, so the drawn window is its node's rect times
    /// 1.5 in a 1440 x 900 window, measured from the right and top edges.
    #[test]
    fn a_window_in_the_middle_stays_there_under_ui_scale() {
        let mut app = App::new();
        app.insert_resource(UiScale(1.5))
            .add_systems(Update, stand_windows);
        app.world_mut().spawn((
            Window {
                resolution: (1440, 900).into(),
                ..default()
            },
            PrimaryWindow,
        ));
        let size = Vec2::new(300.0, 200.0);
        let window = Node {
            width: Val::Px(size.x),
            height: Val::Px(size.y),
            ..default()
        };
        let root = app.world_mut().spawn((window, Stand::Middle)).id();
        app.update();
        let (right, top) = anchor_of(app.world().get::<Node>(root).unwrap()).unwrap();
        let drawn = 1.5 * size;
        let centre = Vec2::new(
            1440.0 - 1.5 * right - drawn.x / 2.0,
            1.5 * top + drawn.y / 2.0,
        );
        assert_eq!(centre, Vec2::new(720.0, 450.0));
    }

    /// A window saved at a sane position is restored verbatim.
    #[test]
    fn a_sane_anchor_survives_the_clamp() {
        let anchor = clamp_anchor((120.0, 80.0), (400.0, 300.0), (1920.0, 1080.0));
        assert_eq!(anchor, (120.0, 80.0));
    }

    /// A position saved on a wider screen, or dragged past an edge, must not
    /// strand the title bar outside the viewport — our title bar is the only
    /// drag handle, so an unreachable one is an unrecoverable window.
    #[test]
    fn an_offscreen_anchor_keeps_the_title_bar_reachable() {
        let viewport = (800.0, 600.0);
        let size = (400.0, 300.0);
        // saved on a 1920-wide screen: `right` far beyond this viewport
        let (right, _) = clamp_anchor((1600.0, 40.0), size, viewport);
        assert!(right <= viewport.0 - MIN_VISIBLE_PX);
        // dragged off the right edge: still MIN_VISIBLE_PX of window on screen
        let (right, _) = clamp_anchor((-900.0, 40.0), size, viewport);
        assert_eq!(right, MIN_VISIBLE_PX - size.0);
        assert!(viewport.0 - right - size.0 <= viewport.0 - MIN_VISIBLE_PX);
        // above the top edge, and below the bottom edge
        assert_eq!(clamp_anchor((10.0, -50.0), size, viewport).1, 0.0);
        assert_eq!(
            clamp_anchor((10.0, 5000.0), size, viewport).1,
            viewport.1 - MIN_VISIBLE_PX
        );
    }

    /// A viewport smaller than the margin must still produce a finite, ordered
    /// clamp rather than panicking on an inverted range.
    #[test]
    fn a_tiny_viewport_does_not_invert_the_clamp() {
        let anchor = clamp_anchor((10.0, 10.0), (400.0, 300.0), (20.0, 20.0));
        assert!(anchor.0.is_finite() && anchor.1.is_finite());
        assert_eq!(anchor.1, 0.0);
    }
}
