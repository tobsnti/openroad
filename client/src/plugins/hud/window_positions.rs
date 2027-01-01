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
//! carries a [`Stand`] has a place of its own until the player drags it ([`Moved`]). The
//! rest is three systems and an observer:
//!
//! * **reset** — forget every place the player gave a window ([`ResetWindowPlaces`]) and
//!   put the windows back.
//!
//! * **stand** — put a new window where the original has it, and again when the
//!   resolution changes or the minimap gets its place. The pages at the right
//!   stand under the minimap and above the underbar, which the original's rule
//!   does not know.
//! * **restore** — on spawn, apply the saved anchor if there is one. It rides
//!   `Added<PersistedWindow>` rather than a load-time latch, so a window that
//!   opens after the settings file loads still gets its position (#647: the
//!   apply mechanism is change detection, never `Plugin::build`).
//! * **drop** — when the player lets go of a title bar, snap the window and copy the anchor of
//!   *that* window into [`GameOptions`]. Writing during the drag would push a
//!   new value every frame, and `persistence::save_on_change` would rewrite
//!   the settings file every frame with it.
//!
//! **No window gets out of reach** ([`keep_in_reach`]). Its title bar is the only handle
//! it has, so one that has left the screen could not be fetched back (WCAG 2.2 AA). One
//! system holds every window that has [`InReach`], whatever moved it: a drag, the place it
//! opens at, a smaller screen.

use bevy::prelude::*;
use bevy::ui::UiSystems;
use sro_ui::focus::is_shown;
use sro_ui::screen::UiScreen;
use sro_ui::windows::{WindowClosing, WindowLook};

use crate::core::keys::{FixedKey, FixedKeys};
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::game_window::{
    anchor_of, ChromeDragTarget, WindowAnchor, TITLE_RIGHT_RESERVED,
};
use crate::plugins::hud::minimap::MinimapRoot;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::underbar::ui::BAR_H;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::settings::window_positions::{ResetWindowPlaces, WindowPositions, WndPosSlot};

/// Marks a window root whose position is remembered, and which slot it is.
#[derive(Component, Debug, Clone, Copy)]
pub struct PersistedWindow(pub WndPosSlot);

/// The player has given this window its place; `from` is the anchor it had before.
#[derive(Component, Debug, Clone, Copy)]
pub struct Moved {
    pub from: (f32, f32),
}

/// Where the original puts a window, for as long as the player has not [`Moved`] it
/// [F OpenVSRO, e404152d5: `CGInterface::ArrangeWindows`, `CIFMainPopup::SetPanel`].
#[derive(Component, Debug, Clone, Copy)]
pub enum Stand {
    /// At the right, between the minimap and the underbar: the bag and the pages of its frame.
    Right,
    /// At the left: the character page of that frame.
    Left,
    /// At the left and halfway up: a shop, a storage, a stall, the window of an NPC.
    LeftMiddle,
    /// In the middle of the screen: what an NPC shows besides its own window.
    Middle,
}

/// The gap to the side of the screen, in window units (`SCREEN_MARGIN`).
const SIDE_GAP: f32 = 80.0;

/// The width of the bag, in window units (`GDR_MAINPOPUP`).
const BAG_W: f32 = 388.0;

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
        // Ours (ADR-0009): a window too wide to keep the gap and leave the bag free stands
        // nearer to the edge. What is sold is dragged from one to the other.
        let beside_the_bag = viewport.0 - at_right - BAG_W * s - size.0;
        let at_left = viewport.0 - size.0 - beside_the_bag.clamp(0.0, SIDE_GAP * s);
        let low = viewport.1 - size.1 - BOTTOM_GAP * s;
        let halfway = (viewport.1 - size.1) / 2.0;
        match self {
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
        }
    }
}

/// On the root of everything the player moves: [`keep_in_reach`] holds it.
#[derive(Component, Default)]
pub struct InReach;

/// How much of a window stays on the screen, in window units. The original pulls one back
/// whose edge is this close to the other side [F OpenVSRO, e404152d5].
const EDGE: f32 = 24.0;

pub struct WindowPositionsPlugin;

impl Plugin for WindowPositionsPlugin {
    fn build(&self, app: &mut App) {
        // before the layout, so that a window is never drawn anywhere else first
        app.add_message::<ResetWindowPlaces>().add_systems(
            PostUpdate,
            (
                reset_window_places,
                stand_windows,
                restore_window_positions,
                keep_in_reach,
            )
                .chain()
                .before(UiSystems::Layout),
        );
    }
}

/// The nearest place to `corner` where a window can still be taken by its title bar. The
/// whole bar stays below the upper edge, and at the left there is some of it beside the
/// close button.
fn in_reach(corner: Vec2, size: Vec2, screen: Vec2, s: f32) -> Vec2 {
    let left = ((TITLE_RIGHT_RESERVED + EDGE) * s - size.x).min(0.0);
    corner.clamp(Vec2::new(left, 0.0), (screen - EDGE * s).max(Vec2::ZERO))
}

/// Where a window opens that belongs at `corner`, or goes when the screen changes: one that
/// is out of reach there comes back whole, as in the original.
fn pulled_in(corner: Vec2, size: Vec2, screen: Vec2, s: f32) -> Vec2 {
    let whole = corner.clamp(Vec2::ZERO, (screen - size).max(Vec2::ZERO));
    let fits = corner.cmpeq(in_reach(corner, size, screen, s));
    Vec2::select(fits, corner, whole)
}

/// The upper left corner of a window and its size. A box counts from the middle of the
/// screen, where its scrim puts it. `None` for what hangs on a share of the screen.
fn rect_of(node: &Node, screen: Vec2) -> Option<(Vec2, Vec2)> {
    let (Val::Px(w), Val::Px(h)) = (node.width, node.height) else {
        return None;
    };
    let size = Vec2::new(w, h);
    let corner = match (node.position_type, node.left, node.right, node.top) {
        (PositionType::Relative, left, _, top) => {
            let off = |side| if let Val::Px(by) = side { by } else { 0.0 };
            (screen - size) / 2.0 + Vec2::new(off(left), off(top))
        }
        (_, Val::Px(left), _, Val::Px(top)) => Vec2::new(left, top),
        (_, _, Val::Px(right), Val::Px(top)) => Vec2::new(screen.x - right - w, top),
        _ => return None,
    };
    Some((corner, size))
}

/// Moves a window, whichever side it hangs from.
fn move_by(node: &mut Node, by: Vec2) {
    let moved = |side: Val, by: f32| match side {
        Val::Px(at) => Val::Px(at + by),
        _ => Val::Px(by),
    };
    if node.position_type == PositionType::Relative || node.left != Val::Auto {
        node.left = moved(node.left, by.x);
    } else {
        node.right = moved(node.right, -by.x);
    }
    node.top = moved(node.top, by.y);
}

fn keep_in_reach(
    screen: UiScreen,
    look: Res<WindowLook>,
    mut windows: Query<(Ref<InReach>, &mut Node)>,
    mut last: Local<Option<Vec2>>,
) {
    let Some(size) = screen.size() else {
        return;
    };
    let resized = last.replace(size) != Some(size);
    for (window, mut node) in &mut windows {
        let placed = resized || window.is_added();
        if !placed && !node.is_changed() {
            continue;
        }
        let Some((corner, extent)) = rect_of(&node, size) else {
            continue;
        };
        let hold = if placed { pulled_in } else { in_reach };
        let by = hold(corner, extent, size, look.scale) - corner;
        // less is what the conversion between the sides rounds
        if by.abs().max_element() > 0.01 {
            move_by(&mut node, by);
        }
    }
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

/// Forget where the player left the windows, and put back those that are there, the hidden
/// ones too: most are spawned once and only shown and hidden.
fn reset_window_places(
    mut requests: MessageReader<ResetWindowPlaces>,
    mut options: ResMut<GameOptions>,
    mut windows: Query<(Entity, &Moved, &mut Node, Option<&mut Stand>)>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    options.windows = WindowPositions::default();
    for (root, moved, mut node, stand) in &mut windows {
        node.right = Val::Px(moved.from.0);
        node.top = Val::Px(moved.from.1);
        // `stand_windows` puts it on the screen there is now
        if let Some(mut stand) = stand {
            stand.set_changed();
        }
        commands.entity(root).remove::<Moved>();
    }
}

/// Put the windows nobody has dragged where they stand.
#[allow(clippy::type_complexity)]
fn stand_windows(
    screen: UiScreen,
    mut windows: Query<(Ref<Stand>, &mut Node), Without<Moved>>,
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
        if !resized && !minimap_moved && !stand.is_changed() {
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
    mut windows: Query<(Entity, &PersistedWindow, &mut Node), Added<PersistedWindow>>,
    mut commands: Commands,
) {
    for (root, persisted, mut node) in windows.iter_mut() {
        let Some((right, top)) = options.windows.get(persisted.0) else {
            continue;
        };
        if let Some(from) = anchor_of(&node) {
            commands.entity(root).insert(Moved { from });
        }
        node.right = Val::Px(right);
        node.top = Val::Px(top);
    }
}

/// How near an edge has to be to catch another one, in UI pixels.
const SNAP: f32 = 8.0;

/// The shortest way that brings an edge of `window` onto one of the screen or of a window
/// next to it; an axis on which nothing is within [`SNAP`] stays.
fn snap(window: Rect, screen: Vec2, others: &[Rect]) -> Vec2 {
    let near = window.inflate(SNAP);
    let beside: Vec<Rect> = others
        .iter()
        .copied()
        .filter(|other| near.min.cmple(other.max).all() && near.max.cmpge(other.min).all())
        .collect();
    let axis = |at: fn(Vec2) -> f32| {
        let (from, to) = (at(window.min), at(window.max));
        let mut ways = vec![-from, at(screen) - to];
        for other in &beside {
            for line in [at(other.min), at(other.max)] {
                ways.extend([line - from, line - to]);
            }
        }
        ways.into_iter()
            .filter(|way| way.abs() <= SNAP)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0)
    };
    Vec2::new(axis(|v| v.x), axis(|v| v.y))
}

/// Settle a window where the player let go of it, and record the place. An observer on its
/// title bar: the pages of the main window share a slot, so the ones that were not dragged
/// must not write it.
///
/// Its edges snap (`hud.window_snap`) unless Shift is held, so that windows are laid side by
/// side without a steady hand. The original's stay where they are let go
/// [F OpenVSRO, e404152d5].
#[allow(clippy::type_complexity)]
pub(super) fn drop_window(
    drag: On<PointerDragEnd>,
    targets: Query<&ChromeDragTarget>,
    config: Res<ClientConfig>,
    keys: FixedKeys,
    (screen, look): (UiScreen, Res<WindowLook>),
    mut windows: Query<
        (
            Entity,
            &mut Node,
            &Visibility,
            Has<WindowAnchor>,
            Option<&PersistedWindow>,
        ),
        (With<InReach>, Without<WindowClosing>),
    >,
    mut options: ResMut<GameOptions>,
) {
    let Ok(&ChromeDragTarget(root)) = targets.get(drag.entity) else {
        return;
    };
    if let Some(size) = screen.size() {
        let rect = |node: &Node| {
            let (corner, extent) = rect_of(node, size)?;
            // the last step of the drag has not been held yet
            Some(in_reach(corner, extent, size, look.scale)).map(|at| (corner, at, at + extent))
        };
        let others: Vec<Rect> = windows
            .iter()
            .filter(|(window, node, visibility, framed, _)| {
                *framed && *window != root && is_shown(node, visibility)
            })
            .filter_map(|(_, node, ..)| rect(node))
            .map(|(_, min, max)| Rect::from_corners(min, max))
            .collect();
        if let Ok((_, mut node, ..)) = windows.get_mut(root) {
            if let Some((corner, min, max)) = rect(&node) {
                let mut by = min - corner;
                if config.hud.window_snap && !keys.held(FixedKey::Shift) {
                    by += snap(Rect::from_corners(min, max), size, &others);
                }
                move_by(&mut node, by);
            }
        }
    }
    let Ok((_, node, _, _, Some(persisted))) = windows.get(root) else {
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

    /// The bag stands at the right, a shop (254 wide) and a stall (467) at the left, so what
    /// is bought or sold can be dragged from one to the other.
    #[test]
    fn a_shop_and_a_stall_leave_the_bag_free() {
        let screen = (1440.0, 900.0);
        for (s, width, gap) in [
            (1.0, 254.0, 80.0),
            (1.5, 254.0, 120.0),
            (1.0, 467.0, 80.0),
            (1.5, 467.0, 37.5),
        ] {
            let (bag, window) = ((388.0 * s, 408.0 * s), (width * s, 490.0 * s));
            let (bag_right, _) = Stand::Right.anchor(bag, screen, s, 0.0);
            let (right, _) = Stand::LeftMiddle.anchor(window, screen, s, 0.0);
            assert_eq!(bag_right, 80.0 * s);
            assert_eq!(screen.0 - right - window.0, gap, "{width} at {s}");
            assert!(bag_right + bag.0 <= right, "{width} at {s}");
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
        let moved = Moved {
            from: before.unwrap(),
        };
        app.world_mut().entity_mut(dragged).insert(moved);
        app.world_mut()
            .get_mut::<Window>(screen)
            .unwrap()
            .resolution
            .set(1024.0, 768.0);
        app.update();
        assert_eq!(anchor(&app, dragged), before);
        assert_ne!(anchor(&app, still), before);
    }

    /// The reset forgets the saved places and puts every window back: one with a place of
    /// its own there on the screen of now, another where it was built.
    #[test]
    fn the_reset_puts_the_windows_back() {
        let mut app = App::new();
        app.init_resource::<UiScale>()
            .init_resource::<WindowLook>()
            .init_resource::<GameOptions>()
            .add_plugins(WindowPositionsPlugin);
        let screen = Window {
            resolution: (1440, 900).into(),
            ..default()
        };
        app.world_mut().spawn((screen, PrimaryWindow));
        app.world_mut()
            .resource_mut::<GameOptions>()
            .windows
            .set(WndPosSlot::Store, (500.0, 20.0));
        app.world_mut()
            .resource_mut::<GameOptions>()
            .windows
            .set(WndPosSlot::WorldMap, (600.0, 30.0));
        let store = (
            shell(0.0, 0.0),
            PersistedWindow(WndPosSlot::Store),
            Stand::Middle,
        );
        let store = app.world_mut().spawn(store).id();
        let map = (shell(40.0, 50.0), PersistedWindow(WndPosSlot::WorldMap));
        let map = app.world_mut().spawn(map).id();
        let anchor = |app: &App, root| anchor_of(app.world().get::<Node>(root).unwrap());
        app.update();
        assert_eq!(anchor(&app, store), Some((500.0, 20.0)));
        assert_eq!(anchor(&app, map), Some((600.0, 30.0)));

        app.world_mut().write_message(ResetWindowPlaces);
        app.update();
        assert_eq!(anchor(&app, store), Some((520.0, 300.0)));
        assert_eq!(anchor(&app, map), Some((40.0, 50.0)));
        let options = app.world().resource::<GameOptions>();
        assert_eq!(options.windows, WindowPositions::default());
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

    const SCREEN: Vec2 = Vec2::new(800.0, 600.0);

    /// An app with [`keep_in_reach`] on a screen of 800 x 600, and `node` in it.
    fn held(node: Node) -> (App, Entity, Entity) {
        let mut app = App::new();
        app.init_resource::<UiScale>()
            .init_resource::<WindowLook>()
            .add_systems(Update, keep_in_reach);
        let window = Window {
            resolution: (800, 600).into(),
            ..default()
        };
        let screen = app.world_mut().spawn((window, PrimaryWindow)).id();
        let root = app.world_mut().spawn((node, InReach)).id();
        app.update();
        (app, screen, root)
    }

    fn shell(right: f32, top: f32) -> Node {
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(right),
            top: Val::Px(top),
            width: Val::Px(400.0),
            height: Val::Px(300.0),
            ..default()
        }
    }

    fn corner(app: &App, root: Entity) -> Vec2 {
        let node = app.world().get::<Node>(root).unwrap();
        rect_of(node, SCREEN).unwrap().0
    }

    /// Dragged past an edge, a window stops where its title bar can still be taken, and
    /// one that is only partly outside stays as it is.
    #[test]
    fn a_dragged_window_stays_in_reach() {
        let size = Vec2::new(400.0, 300.0);
        // the close button reserves 30 units at the right end of the title bar
        for (x, y, want) in [
            (1300.0, 100.0, Vec2::new(764.0, 100.0)),
            (-1200.0, 100.0, Vec2::new(81.0 - 400.0, 100.0)),
            (300.0, -50.0, Vec2::new(300.0, 0.0)),
            (300.0, 5000.0, Vec2::new(300.0, 564.0)),
            (500.0, 400.0, Vec2::new(500.0, 400.0)),
        ] {
            assert_eq!(in_reach(Vec2::new(x, y), size, SCREEN, 1.5), want);
        }
    }

    /// While it is dragged it is held, not brought back whole.
    #[test]
    fn a_drag_past_the_edge_leaves_the_window_there() {
        let (mut app, _, root) = held(shell(100.0, 100.0));
        *app.world_mut().get_mut::<Node>(root).unwrap() = shell(-900.0, 100.0);
        app.update();
        let at = corner(&app, root);
        assert!(at.x > 400.0 && at.x < 800.0 && at.y == 100.0, "{at}");
    }

    /// One that would open out of reach opens whole, whichever side it hangs from.
    #[test]
    fn a_window_opens_on_the_screen() {
        let (app, _, root) = held(shell(-500.0, 5000.0));
        assert_eq!(corner(&app, root), Vec2::new(400.0, 300.0));
        let by_the_left = Node {
            left: Val::Px(900.0),
            right: Val::Auto,
            ..shell(0.0, 50.0)
        };
        let (app, _, root) = held(by_the_left);
        assert_eq!(corner(&app, root), Vec2::new(400.0, 50.0));
    }

    /// A smaller screen brings back what it would cut off, a window that hangs at the left
    /// too; what is in reach on it stays.
    #[test]
    fn a_smaller_screen_brings_the_windows_back() {
        let at = |left, top| Node {
            left: Val::Px(left),
            right: Val::Auto,
            ..shell(0.0, top)
        };
        let (mut app, screen, far) = held(at(700.0, 100.0));
        let near = app.world_mut().spawn((at(100.0, 100.0), InReach)).id();
        app.update();
        let mut window = app.world_mut().get_mut::<Window>(screen).unwrap();
        window.resolution.set(600.0, 500.0);
        app.update();
        assert_eq!(corner(&app, far), Vec2::new(200.0, 100.0));
        assert_eq!(corner(&app, near), Vec2::new(100.0, 100.0));
    }

    /// Let go within 8 pixels of the edge of the screen or of a window next to it, an edge
    /// goes onto it, the nearest one first; a window further down catches nothing.
    #[test]
    fn an_edge_snaps_to_the_nearest_one() {
        let at = |x: f32, y: f32| Rect::new(x, y, x + 200.0, y + 100.0);
        let other = [at(400.0, 200.0)];
        let cases: [(Rect, &[Rect], Vec2); 5] = [
            // the corner of the screen
            (at(7.0, 5.0), &[], Vec2::new(-7.0, -5.0)),
            (at(592.0, 509.0), &[], Vec2::new(8.0, 0.0)),
            // side by side, and level with it
            (at(194.0, 203.0), &other, Vec2::new(6.0, -3.0)),
            // under it
            (at(397.0, 305.0), &other, Vec2::new(3.0, -5.0)),
            // the same column, but far from it
            (at(397.0, 420.0), &other, Vec2::ZERO),
        ];
        for (window, others, want) in cases {
            assert_eq!(snap(window, SCREEN, others), want, "{window:?}");
        }
    }

    /// The drop snaps as `hud.window_snap` says, holds the last step of the drag, and
    /// records where the window ends up. Shift leaves it where it is.
    #[test]
    fn a_dropped_window_snaps_and_is_recorded_there() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::pointer::{Location, PointerId};

        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../config.example");
        let dropped = |snaps: bool, shift: bool, from: (f32, f32)| {
            let mut config = ClientConfig::from_file(path).expect("the example loads");
            config.hud.window_snap = snaps;
            let (mut app, _, root) = held(shell(from.0, from.1));
            app.insert_resource(config)
                .init_resource::<GameOptions>()
                .init_resource::<ButtonInput<KeyCode>>();
            if shift {
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(KeyCode::ShiftLeft);
            }
            let world = app.world_mut();
            world.entity_mut(root).insert((
                shell(from.0, from.1),
                Visibility::Visible,
                PersistedWindow(WndPosSlot::Store),
            ));
            let bar = world
                .spawn(ChromeDragTarget(root))
                .observe(drop_window)
                .id();
            let somewhere = Location {
                target: NormalizedRenderTarget::None {
                    width: 1,
                    height: 1,
                },
                position: Vec2::ZERO,
            };
            world.trigger(PointerDragEnd {
                entity: bar,
                pointer: Pointer::new(PointerId::Mouse, somewhere),
                button: PointerButton::Primary,
                distance: Vec2::ZERO,
            });
            let options = app.world().resource::<GameOptions>();
            options.windows.get(WndPosSlot::Store).unwrap()
        };
        assert_eq!(dropped(true, false, (6.0, 100.0)), (0.0, 100.0));
        assert_eq!(dropped(true, true, (6.0, 100.0)), (6.0, 100.0));
        assert_eq!(dropped(false, false, (6.0, 100.0)), (6.0, 100.0));
        assert_eq!(dropped(false, false, (100.0, -40.0)), (100.0, 0.0));
    }

    /// A box counts from the middle of the screen.
    #[test]
    fn a_box_stays_in_reach() {
        let plate = Node {
            width: Val::Px(200.0),
            height: Val::Px(100.0),
            ..default()
        };
        let (mut app, _, root) = held(plate);
        assert_eq!(corner(&app, root), Vec2::new(300.0, 250.0));
        app.world_mut().get_mut::<Node>(root).unwrap().top = Val::Px(-400.0);
        app.update();
        assert_eq!(corner(&app, root), Vec2::new(300.0, 0.0));
    }

    /// A screen smaller than the window must not panic on an inverted range.
    #[test]
    fn a_tiny_screen_does_not_invert_the_clamp() {
        let at = pulled_in(
            Vec2::splat(10.0),
            Vec2::splat(400.0),
            Vec2::splat(20.0),
            1.5,
        );
        assert_eq!(at, Vec2::ZERO);
    }
}
