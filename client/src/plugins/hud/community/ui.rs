//! Community window shell (`GDR_COMMUNITY`, id 23) + its six-page host.
//!
//! Idea: the vanilla shell is `ginterface.txt:541` `GDR_COMMUNITY:CIFCommunity`
//! — `Rect="0,0,477,393"`, `DDJ="interface\frame\mframe_wnd_"`,
//! `Text="UIIT_STT_COMMUNITY"` — so it rides on the shared `game_window`
//! chrome, and its content box is derived by subtracting that chrome's margins
//! from 477x393 rather than chosen. The six page controls of
//! `resinfo/ifcommunity.txt` all share the rect `13,61,451,320`, rebased here
//! into the shell's content space by subtracting the chrome's content origin
//! `(FRAME_VIS_SIDE + CHROME_PAD, CONTENT_TOP)` = `(12, 36)`, as
//! `character_info` does (#310: subtract the shell's own constants, never
//! re-derive the origin from vanilla's interior art).
//!
//! This is the owning shell mail needs (`docs/re/ui/mail-letter-window.md` §8
//! step 1) and the one `docs/re/ui/hud-guild-window.md:382` prescribes; it
//! replaces the underbar's "community window not implemented yet" stub.
//!
//! `ifcommunity.txt` declares **no tab strip** for the pages. The trees the
//! original goes by do, in `res_ui`: one for the guild and one for the community
//! page, two windows there. Ours is one window, so it gets one strip.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::assets::FontAssets;
use crate::plugins::hud::community::friend::spawn_friend_page;
use crate::plugins::hud::community::guild::spawn_guild_page;
use crate::plugins::hud::community::letter::spawn_letter_page;
use crate::plugins::hud::community::letter_guild;
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::page::tip;
use crate::plugins::hud::community::{
    blocking, combat, hostile, members, relations, rights, union,
};
use crate::plugins::hud::game_window::{self, abs_node};
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;

// --- Layout constants (resinfo, window units) -------------------------------

/// Vanilla shell rect (`ginterface.txt:541` `Rect="0,0,477,393"`).
const WINDOW_SIZE: (f32, f32) = (477.0, 393.0);
const CONTENT_W: f32 =
    WINDOW_SIZE.0 - 2.0 * (game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD);
const CONTENT_H: f32 = WINDOW_SIZE.1
    - game_window::CONTENT_TOP
    - game_window::CHROME_PAD
    - game_window::FRAME_VIS_BOTTOM;

/// The rect all six page controls share (`ifcommunity.txt`), window space.
const PAGE_RECT_WINDOW: (f32, f32, f32, f32) = (13.0, 61.0, 451.0, 320.0);

/// The tabs: page, art and tooltip. Three are those of `guild.2dt` (72 to 74), and
/// three those of `cumunity_friend.2dt`.
const TABS: [(CommunityPage, &str, (&str, &str)); 6] = [
    (
        CommunityPage::Guild,
        "gil_info_tab",
        ("UIIT_STT_GUILD_INFO", "Guild info"),
    ),
    (
        CommunityPage::GuildRelations,
        "gil_relationship_tab",
        ("UIIT_CTL_GUILD_RESPECT", "Guild rel."),
    ),
    (
        CommunityPage::WarState,
        "gil_war_tab",
        ("UIIT_CTL_WARSIT_WARSITUATION", "Combat"),
    ),
    (
        CommunityPage::Friend,
        "gil_friend_tab",
        ("UIIT_CTL_FRIEND", "Friend"),
    ),
    (
        CommunityPage::Blocking,
        "gil_cut_tab",
        ("UIIT_STT_BLOCKMAN_BLOCK", "Block"),
    ),
    (
        CommunityPage::Letter,
        "gil_note_tab",
        ("UIIT_CTL_LETTER", "Msg box"),
    ),
];

/// Where tab number `index` stands. In both files the tabs are 77 apart and stand 22 above the
/// corner of the page frame, and the first 12 right of it. Of six, all have room only from the
/// left edge of the page on (**ours**).
fn tab_rect(index: usize) -> (f32, f32, f32, f32) {
    let left = PAGE_RECT_WINDOW.0 + 1.0 + 75.0 * index as f32;
    (left, 45.0, 72.0, 24.0)
}

/// Spawn anchor (right/top, physical px). **Ours**: `GDR_COMMUNITY` is one of
/// the framed windows `wndpos.dat` does not persist
/// (`docs/re/ui/wndpos-persistence.md:79`), so vanilla's own default position
/// is not in the data.
const WINDOW_RIGHT: f32 = 320.0;
const WINDOW_TOP: f32 = 70.0;

/// A window rect rebased into the shell's content space.
fn in_content((x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (
        x - (game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD),
        y - game_window::CONTENT_TOP,
        w,
        h,
    )
}

pub(super) fn tab_art(asset_server: &AssetServer, art: &str, lit: bool) -> Handle<Image> {
    let state = if lit { "on" } else { "off" };
    asset_server.load(format!("media://interface/guild/{art}_{state}.ddj"))
}

fn page_display(selected: CommunityPage, page: CommunityPage) -> Display {
    if selected == page {
        Display::Flex
    } else {
        Display::None
    }
}

// --- Markers ----------------------------------------------------------------

#[derive(Component)]
pub struct CommunityWindowRoot;

#[derive(Component)]
pub struct CommunityPageRoot(pub CommunityPage);

#[derive(Component)]
pub struct CommunityTab {
    page: CommunityPage,
    art: &'static str,
}

// --- Spawning ---------------------------------------------------------------

/// Spawn the (initially hidden) community window.
pub fn spawn_community_window(
    mut commands: Commands,
    (asset_server, mut layouts): (Res<AssetServer>, ResMut<HudLayouts>),
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    state: Res<CommunityState>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let Ok(camera) = cam_query.single() else {
        warn!("community window: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();
    for file in [
        blocking::PAGE_FILE,
        blocking::LIST_FILE,
        blocking::ROW_FILE,
        combat::PAGE_FILE,
        combat::WAR_FILE,
        hostile::HOSTILE_FILE,
        hostile::ROW_FILE,
        letter_guild::LIST_FILE,
        letter_guild::ROW_FILE,
        members::PAGE_FILE,
        members::ROW_FILE,
        relations::PAGE_FILE,
        rights::TABLE_FILE,
        rights::ROW_FILE,
        union::UNION_FILE,
        union::ROW_FILE,
    ] {
        layouts.request(&asset_server, file);
    }

    let window = game_window::spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_STT_COMMUNITY", "Community"),
        (CONTENT_W, CONTENT_H),
        (WINDOW_RIGHT, WINDOW_TOP),
        s,
    );
    commands
        .entity(window.root)
        .insert(CommunityWindowRoot)
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    commands.entity(window.content).with_children(|content| {
        // Before the pages, whose frame covers the foot of the strip.
        for (index, (page, art, about)) in TABS.into_iter().enumerate() {
            content
                .spawn((
                    CommunityTab { page, art },
                    Button,
                    tip(ui_strings, about),
                    abs_node(in_content(tab_rect(index)), s),
                    ImageNode {
                        image: tab_art(&asset_server, art, state.page == page),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                ))
                .observe(move |_: On<Activate>, mut state: ResMut<CommunityState>| {
                    state.page = page;
                });
        }
        for page in CommunityPage::ALL {
            let mut node = abs_node(in_content(PAGE_RECT_WINDOW), s);
            node.display = page_display(state.page, page);
            let mut entity = content.spawn((CommunityPageRoot(page), node, Pickable::IGNORE));
            if page == CommunityPage::Letter {
                entity.with_children(|letter| {
                    spawn_letter_page(letter, &asset_server, &fonts, &ui_strings, s);
                });
            }
            if page == CommunityPage::Friend {
                entity.with_children(|friend| {
                    spawn_friend_page(friend, &asset_server, &fonts, &ui_strings, s);
                });
            }
            if page == CommunityPage::Guild {
                entity.with_children(|guild| {
                    spawn_guild_page(guild, &asset_server, &fonts, &ui_strings, s);
                });
            }
            if page == CommunityPage::Blocking {
                entity.insert(blocking::BlockingHost);
            }
        }
    });
}

pub fn cleanup_community_window(
    mut commands: Commands,
    windows: Query<Entity, With<CommunityWindowRoot>>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
}

// --- Behavior ---------------------------------------------------------------

fn on_close_button(_: On<Activate>, mut state: ResMut<CommunityState>) {
    state.open = false;
}

/// Mirror `CommunityState` onto the shell, its tabs and its pages.
pub fn apply_community_visibility(
    state: Res<CommunityState>,
    asset_server: Res<AssetServer>,
    mut tabs: Query<(&CommunityTab, &mut ImageNode)>,
    mut roots: Query<&mut Node, (With<CommunityWindowRoot>, Without<CommunityPageRoot>)>,
    mut pages: Query<(&CommunityPageRoot, &mut Node), Without<CommunityWindowRoot>>,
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
        image.image = tab_art(&asset_server, tab.art, state.page == tab.page);
    }
    for (page, mut node) in pages.iter_mut() {
        node.display = page_display(state.page, page.0);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;

    /// The chrome's outer box must come out as vanilla's shell rect
    /// (`ginterface.txt:541` `0,0,477,393`).
    #[test]
    fn shell_outer_box_is_the_vanilla_community_rect() {
        assert_eq!(game_window::outer_size((CONTENT_W, CONTENT_H)), WINDOW_SIZE);
    }

    /// Rebasing the shared page rect is a pure translation by the chrome's
    /// content origin (12, 36), and the page still fits the content width.
    #[test]
    fn page_rect_rebases_onto_the_shared_vanilla_rect() {
        let (x, y, w, h) = in_content(PAGE_RECT_WINDOW);
        assert_eq!((x, y, w, h), (1.0, 25.0, 451.0, 320.0));
        assert_eq!(
            (
                x + game_window::FRAME_VIS_SIDE + game_window::CHROME_PAD,
                y + game_window::CONTENT_TOP,
                w,
                h
            ),
            PAGE_RECT_WINDOW
        );
        assert!(x + w <= CONTENT_W);
    }

    /// Six pages share one rect and the grammar has no `Visible` key, so
    /// exactly one may be displayed at a time.
    #[test]
    fn exactly_one_community_page_is_displayed() {
        for selected in CommunityPage::ALL {
            let shown = CommunityPage::ALL
                .into_iter()
                .filter(|p| page_display(selected, *p) == Display::Flex)
                .count();
            assert_eq!(shown, 1, "page {selected:?}");
        }
    }

    /// A press on a tab turns to its page, and of the tabs only that one is lit.
    #[test]
    fn a_tab_turns_to_its_page() {
        let mut app = hud_app();
        app.world_mut().resource_mut::<CommunityState>().open = true;
        let mut query = app
            .world_mut()
            .query::<(Entity, &CommunityTab, &ImageNode)>();
        let tabs: Vec<_> = query.iter(app.world()).map(|(tab, ..)| tab).collect();
        assert_eq!(tabs.len(), TABS.len());
        for entity in tabs {
            app.world_mut().trigger(Activate { entity });
            app.update();
            let asset_server = app.world().resource::<AssetServer>();
            let lit: Vec<_> = query
                .iter(app.world())
                .filter(|(_, tab, image)| image.image == tab_art(asset_server, tab.art, true))
                .map(|(lit, tab, _)| (lit, tab.page))
                .collect();
            let page = app.world().resource::<CommunityState>().page;
            assert_eq!(lit, [(entity, page)]);
        }
    }
}
