//! COS (companion) window shell + its three-page host.
//!
//! Idea: this is step 1 of `docs/re/ui/cos-pet-window.md` §8 — the vanilla
//! shell and the frame that hosts its pages, with the pages themselves left as
//! empty containers for the follow-up work. Geometry is transcribed from the
//! user's own resinfo: the shell is `GDR_COS_WND:CIFCOS`
//! (`resinfo/ginterface.txt:1330`, id 120, `Rect="0,0,355,390"`,
//! `DDJ="interface\frame\mframe_wnd_"`, `Text=""`: its caption is the name of
//! the summon, see [`sync_title`]), so it rides on the shared `game_window`
//! chrome. Inside it,
//! `GDR_COS_IFRAME:CIFFrame` (`resinfo/ifcos.txt`, `int_window_` art) and all
//! three page controls share the single rect `12,66,331,314`; those window
//! rects are rebased into the shell's content space by subtracting its content
//! origin `(FRAME_VIS_SIDE + CHROME_PAD, CONTENT_TOP)` = `(12, 36)`, the same
//! way `character_info` does (never re-derive that origin from vanilla's
//! interior art, see #310).
//!
//! No layout has the tabs over the pages; the original builds them in code, and
//! so do we ([`TABS`]).
//!
//! The window's default position is `[U]` — `wndpos.dat` window[5] persists it
//! per user (`docs/formats/wndpos.md:21,44`) and openroad has no wndpos parser
//! yet, so the spawn anchor below is ours, not vanilla's.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::cos::spawn::pet_display_name;
use crate::plugins::hud::cos::info;
use crate::plugins::hud::cos::model::{CosPage, CosWindowState};
use crate::plugins::hud::cos::setup;
use crate::plugins::hud::cos::state::ShownCos;
use crate::plugins::hud::game_window::{self, abs_node};
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::textdata::Tables;

// --- Layout constants (resinfo, window units) -------------------------------

/// Vanilla shell rect (`ginterface.txt:1330` `Rect="0,0,355,390"`).
const WINDOW_SIZE: (f32, f32) = (355.0, 390.0);
/// Content box derived from that rect, so the chrome's outer box *is* the
/// vanilla shell: the frame's visible margins and pad are subtracted rather
/// than a content size being picked (331x338 today).
const CONTENT_W: f32 =
    WINDOW_SIZE.0 - 2.0 * (game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD);
const CONTENT_H: f32 = WINDOW_SIZE.1
    - game_window::CONTENT_TOP
    - game_window::CHROME_PAD
    - game_window::FRAME_VIS_BOTTOM;

/// The rect shared by `GDR_COS_IFRAME` and all three page controls, in vanilla
/// window space (`ifcos.txt`).
const PAGE_RECT_WINDOW: (f32, f32, f32, f32) = (12.0, 66.0, 331.0, 314.0);
/// `int_window_*` frame pieces are 16px (as in inventory/skill window).
const FRAME_PIECE: f32 = 16.0;
const FRAME_DIR: &str = "media://interface/inventory/int_window_";

/// The tabs, from the left, with their captions [F OpenVSRO, e404152d5:
/// CIFCOS::OnCreate].
const TABS: [(CosPage, &str, &str); 3] = [
    (
        CosPage::Info,
        "UIIT_STT_COSNEWUI_TABMENU_BASICINFO",
        "Basic Info",
    ),
    (CosPage::Inventory, "UIIT_STT_COS_INVENTORY", "Inventory"),
    (
        CosPage::Setup,
        "UIIT_STT_COSNEWUI_TABMENU_TECHNOLOGY",
        "Setting",
    ),
];
/// The first tab in the content (18, 44 in the window), and how far it is to the next.
const TABS_AT: (f32, f32) = (6.0, 8.0);
const TAB_STEP: f32 = 78.0;

/// Spawn anchor (right/top, physical px). **Ours**, not vanilla's — see the
/// module note on `wndpos.dat`.
const WINDOW_RIGHT: f32 = 360.0;
const WINDOW_TOP: f32 = 80.0;

/// `PAGE_RECT_WINDOW` rebased into the shell's content space.
fn page_rect() -> (f32, f32, f32, f32) {
    let (x, y, w, h) = PAGE_RECT_WINDOW;
    (
        x - (game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD),
        y - game_window::CONTENT_TOP,
        w,
        h,
    )
}

fn tab_art(asset_server: &AssetServer, lit: bool) -> Handle<Image> {
    let state = if lit { "on" } else { "off" };
    asset_server.load(format!(
        "media://interface/ifcommon/com_long_tab_{state}.ddj"
    ))
}

/// Whether `page` is the one the shell currently shows.
fn page_display(selected: CosPage, page: CosPage) -> Display {
    if selected == page {
        Display::Flex
    } else {
        Display::None
    }
}

// --- Markers ----------------------------------------------------------------

#[derive(Component)]
pub struct CosWindowRoot;

/// The caption of the window.
#[derive(Component)]
pub struct CosTitle;

#[derive(Component)]
pub struct CosTab(CosPage);

/// One of the three page containers; the follow-up pages fill these.
#[derive(Component)]
pub struct CosPageRoot(pub CosPage);

// --- Spawning ---------------------------------------------------------------

/// Spawn the (initially hidden) COS window.
pub fn spawn_cos_window(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    state: Res<CosWindowState>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(camera) = cam_query.single() else {
        warn!("cos window: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        &pet_display_name(None, ui_strings),
        (CONTENT_W, CONTENT_H),
        (WINDOW_RIGHT, WINDOW_TOP),
        s,
    );
    commands
        .entity(window.root)
        .insert((CosWindowRoot, Name::from("COS Window")))
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);
    if let Some(title) = window.title {
        commands.entity(title).insert(CosTitle);
    }

    let (px, py, pw, ph) = page_rect();
    commands.entity(window.content).with_children(|content| {
        for (index, (page, key, fallback)) in TABS.into_iter().enumerate() {
            let x = TABS_AT.0 + index as f32 * TAB_STEP;
            content
                .spawn((
                    CosTab(page),
                    Button,
                    plate_node((x, TABS_AT.1, 72.0, 24.0)),
                    ImageNode {
                        image: tab_art(&asset_server, state.page == page),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                ))
                .observe(on_tab)
                .with_children(|tab| {
                    tab.spawn((
                        Text::new(ui_strings.get_or(key, fallback)),
                        TextFont {
                            font: fonts.nine.clone().into(),
                            font_size: FontSize::Px(text_px(font_index_px(0), s)),
                            ..default()
                        },
                        TextColor(Color::WHITE),
                        TextLayout::justify(Justify::Center),
                        plate_node((3.0, 6.0, 63.0, 18.0)),
                        Pickable::IGNORE,
                    ));
                });
        }

        // GDR_COS_IFRAME: the int_window_ ring around the page area
        let pieces = [
            ((0.0, 0.0, FRAME_PIECE, FRAME_PIECE), "left_up"),
            (
                (
                    FRAME_PIECE - 1.0,
                    0.0,
                    pw - 2.0 * FRAME_PIECE + 2.0,
                    FRAME_PIECE,
                ),
                "mid_up",
            ),
            (
                (pw - FRAME_PIECE, 0.0, FRAME_PIECE, FRAME_PIECE),
                "right_up",
            ),
            (
                (
                    0.0,
                    FRAME_PIECE - 1.0,
                    FRAME_PIECE,
                    ph - 2.0 * FRAME_PIECE + 2.0,
                ),
                "left_side",
            ),
            (
                (
                    pw - FRAME_PIECE,
                    FRAME_PIECE - 1.0,
                    FRAME_PIECE,
                    ph - 2.0 * FRAME_PIECE + 2.0,
                ),
                "right_side",
            ),
            (
                (0.0, ph - FRAME_PIECE, FRAME_PIECE, FRAME_PIECE),
                "left_down",
            ),
            (
                (
                    FRAME_PIECE - 1.0,
                    ph - FRAME_PIECE,
                    pw - 2.0 * FRAME_PIECE + 2.0,
                    FRAME_PIECE,
                ),
                "mid_down",
            ),
            (
                (pw - FRAME_PIECE, ph - FRAME_PIECE, FRAME_PIECE, FRAME_PIECE),
                "right_down",
            ),
        ];
        for ((x, y, w, h), piece) in pieces {
            content.spawn((
                abs_node((px + x, py + y, w, h), s),
                ImageNode {
                    image: asset_server.load(format!("{FRAME_DIR}{piece}.ddj")),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Pickable::IGNORE,
            ));
        }

        // the three page containers, all on the one shared rect
        for page in [CosPage::Info, CosPage::Inventory, CosPage::Setup] {
            let mut node = abs_node((px, py, pw, ph), s);
            node.display = page_display(state.page, page);
            let mut container = content.spawn((CosPageRoot(page), node, Pickable::IGNORE));
            match page {
                CosPage::Info => {
                    container.with_children(|info_page| {
                        info::build_info_page(info_page, &asset_server, &fonts, &ui_strings, s);
                    });
                }
                // `inventory::draw_bag_page` draws it
                CosPage::Inventory => {}
                CosPage::Setup => {
                    container.with_children(|setup_page| {
                        setup::build_setup_page(setup_page, &asset_server, &fonts, &ui_strings, s);
                    });
                }
            }
        }
    });
}

pub fn cleanup_cos_window(mut commands: Commands, windows: Query<Entity, With<CosWindowRoot>>) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
}

// --- Behavior ---------------------------------------------------------------

fn on_close_button(_: On<Activate>, mut state: ResMut<CosWindowState>) {
    state.open = false;
}

fn on_tab(
    activate: On<Activate>,
    tabs: Query<&CosTab>,
    shown: ShownCos,
    mut state: ResMut<CosWindowState>,
) {
    let (Ok(tab), Some(cos)) = (tabs.get(activate.entity), shown.get()) else {
        return;
    };
    if tab.0.is_for(cos.kind) {
        state.page = tab.0;
    }
}

/// With another summon the window starts at the first page, and it goes with the one that
/// it was about [F OpenVSRO, e404152d5: CIFCOSManager::SetActiveCOS,
/// CNetProcessIn::OnCosUpdate].
pub fn follow_summon(
    shown: ShownCos,
    mut last: Local<Option<u32>>,
    mut state: ResMut<CosWindowState>,
) {
    let about = shown.id();
    if about == *last {
        return;
    }
    if last.is_some_and(|gone| !shown.is_out(gone)) {
        state.open = false;
    }
    state.page = CosPage::Info;
    *last = about;
}

/// The window bears the name of the summon that it is about
/// [F OpenVSRO, e404152d5: CIFCOS::SetCosId].
pub fn sync_title(
    shown: ShownCos,
    tables: Res<Tables>,
    mut titles: Query<&mut Text, With<CosTitle>>,
) {
    if !shown.is_changed() {
        return;
    }
    let Some(name) = shown.get().map(|cos| cos.shown_name(&tables)) else {
        return;
    };
    for mut title in &mut titles {
        title.0.clone_from(&name);
    }
}

/// Mirror `CosWindowState` onto the shell, its tabs and its pages.
pub fn apply_cos_visibility(
    state: Res<CosWindowState>,
    asset_server: Res<AssetServer>,
    mut tabs: Query<(&CosTab, &mut ImageNode)>,
    mut roots: Query<&mut Node, (With<CosWindowRoot>, Without<CosPageRoot>)>,
    mut pages: Query<(&CosPageRoot, &mut Node), Without<CosWindowRoot>>,
) {
    if !state.is_changed() {
        return;
    }
    for mut node in roots.iter_mut() {
        node.display = if state.open {
            Display::Flex
        } else {
            Display::None
        };
    }
    for (tab, mut image) in &mut tabs {
        image.image = tab_art(&asset_server, state.page == tab.0);
    }
    for (page, mut node) in pages.iter_mut() {
        node.display = page_display(state.page, page.0);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::names::TextdataNames;
    use crate::assets::textdata::test_row;
    use crate::plugins::cos::{ActiveCosList, CosStatus, RiderState};
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::cos::state::{Cos, CosState};
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::textdata::{ClientCharacterData, ClientTextNames};
    use packets::agent::pet::CosKind;

    /// The chrome's outer box must come out as vanilla's own shell rect
    /// (`ginterface.txt:1330` `Rect="0,0,355,390"`) — the content box is
    /// derived from it, not chosen.
    #[test]
    fn shell_outer_box_is_the_vanilla_cos_rect() {
        assert_eq!(game_window::outer_size((CONTENT_W, CONTENT_H)), WINDOW_SIZE);
    }

    /// The page host keeps vanilla's `12,66,331,314` after the rebase into the
    /// shell's content space, i.e. rebasing is a pure translation by the
    /// chrome's content origin (12, 36).
    #[test]
    fn page_rect_rebases_onto_the_shared_vanilla_rect() {
        assert_eq!(page_rect(), (0.0, 30.0, 331.0, 314.0));
        let (x, y, w, h) = page_rect();
        assert_eq!(
            (
                x + game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD,
                y + game_window::CONTENT_TOP,
                w,
                h
            ),
            PAGE_RECT_WINDOW
        );
    }

    /// A pet goes by the name it was given, a horse by its species.
    #[test]
    fn the_window_bears_the_name_of_its_summon() {
        let mut columns = vec![String::from("0"); 105];
        columns[5] = String::from("SN_COS");
        let rows = CharacterData([(1, test_row(columns))].into());
        let names = [(String::from("SN_COS"), String::from("Red Horse"))];
        let mut app = App::new();
        app.init_resource::<CosBarSubject>()
            .init_resource::<RiderState>()
            .init_resource::<CosState>()
            .init_resource::<ActiveCosList>()
            .insert_resource(Tables {
                character_data: ClientCharacterData::from_table(rows),
                text_names: ClientTextNames::from_table(TextdataNames(names.into())),
                ..default()
            })
            .add_systems(Update, sync_title);
        let title = app.world_mut().spawn((CosTitle, Text::default())).id();
        let mut titled = |kind: CosKind, name: &str| {
            let mut cos = wolf(0, None, None);
            cos.kind = kind;
            cos.ref_obj_id = 1;
            cos.body.name = Some(name.to_owned());
            let status = CosStatus {
                unique_id: cos.unique_id,
                ref_id: 1,
                kind,
                name: None,
                hp: 1,
                hp_max: 1,
                local_only: true,
            };
            let world = app.world_mut();
            world.resource_mut::<ActiveCosList>().0 = vec![status];
            world.resource_mut::<CosState>().cos = vec![cos];
            app.update();
            app.world().get::<Text>(title).unwrap().0.clone()
        };

        assert_eq!(titled(CosKind::GrowthPet, "Rex"), "Rex");
        assert_eq!(titled(CosKind::GrabPet, ""), "No name");
        assert_eq!(titled(CosKind::Vehicle, ""), "Red Horse");
    }

    /// A tab turns only to a page that the summon has. With another one the window
    /// starts at the first page, and it goes with the one it was about.
    #[test]
    fn the_window_is_about_the_summon_of_the_bar() {
        use CosPage::{Info, Inventory, Setup};

        let mut app = App::new();
        app.init_resource::<CosWindowState>()
            .init_resource::<CosBarSubject>()
            .init_resource::<RiderState>()
            .init_resource::<CosState>()
            .init_resource::<ActiveCosList>()
            .add_systems(Update, follow_summon);
        let tabs = TABS.map(|(page, ..)| {
            let mut tab = app.world_mut().spawn(CosTab(page));
            tab.observe(on_tab).id()
        });
        let summon = |app: &mut App, unique_id: u32, kind: CosKind| {
            let status = CosStatus {
                unique_id,
                ref_id: 0,
                kind,
                name: None,
                hp: 1,
                hp_max: 1,
                local_only: true,
            };
            let record = Cos {
                unique_id,
                kind,
                ..wolf(0, None, None)
            };
            let world = app.world_mut();
            world.resource_mut::<ActiveCosList>().0.push(status);
            world.resource_mut::<CosState>().cos.push(record);
            app.update();
        };
        let pages = |app: &mut App| {
            tabs.map(|entity| {
                app.world_mut().trigger(Activate { entity });
                app.world().resource::<CosWindowState>().page
            })
        };

        summon(&mut app, 7, CosKind::GrabPet);
        app.world_mut().resource_mut::<CosWindowState>().open = true;
        assert_eq!(pages(&mut app), [Info, Inventory, Setup]);
        summon(&mut app, 8, CosKind::Transport);
        assert_eq!(app.world().resource::<CosWindowState>().page, Info);
        assert_eq!(pages(&mut app), [Info, Inventory, Inventory]);
        summon(&mut app, 9, CosKind::Vehicle);
        assert_eq!(pages(&mut app), [Info; 3]);
        assert!(app.world().resource::<CosWindowState>().open);

        app.world_mut().resource_mut::<ActiveCosList>().0.pop();
        app.update();
        assert!(!app.world().resource::<CosWindowState>().open);
    }

    /// `ifcos.txt` gives the three pages one rect and the grammar has no
    /// `Visible` key, so exactly one page may be displayed at a time ([S]).
    #[test]
    fn exactly_one_page_is_displayed() {
        for selected in [CosPage::Info, CosPage::Inventory, CosPage::Setup] {
            let shown = [CosPage::Info, CosPage::Inventory, CosPage::Setup]
                .into_iter()
                .filter(|p| page_display(selected, *p) == Display::Flex)
                .count();
            assert_eq!(shown, 1, "page {selected:?}");
        }
    }
}
