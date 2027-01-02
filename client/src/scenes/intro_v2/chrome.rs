//! Intro chrome: the two full-width bars and the notice line that frame every
//! intro state.
//!
//! Idea: the bars are `GDR_STA_SCREENUP` / `GDR_STA_SCREENDOWN` (ids 1/2),
//! declared once per intro tree — and **each tree names its own art**, which is
//! why one handle cannot serve the whole scene:
//!
//! | state | tree | up / down art |
//! |---|---|---|
//! | title (splash, login, servers) | `pstitle_europe.txt:729/710` | `blackbar_up_18_europe` / `blackbar_down_copyright_europe` |
//! | character list + region select | `pscharacterselect_europe.txt:1010/991` | `blackbar_up_europe` / `blackbar_down_europe` |
//! | character create | `pscharactercreate_europe.txt:253/234` | `redbar_up_europe` / `redbar_down_europe` |
//!
//! A sweep for `blackbar` alone finds 13 references and none in the create
//! trees, which reads as "the create screen has no chrome". It has — in red.
//! The classified sweep over all 247 resinfo
//! files returns 16 `interface\outer\*bar*` references: 13 `blackbar` + 4
//! `redbar`. All six arts are 1600x172 ARGB1555 and md5-distinct.
//!
//! `#ifdef` resolution is unambiguous: `define.txt:7` defines `EUROPE_SYSTEM`
//! and `APPLY_GNGWC_SYSTEM_2007` is absent from its 22 symbols, so `pstitle.txt`
//! resolves to exactly the pre-resolved `pstitle_europe.txt` pair.
//!
//! Because the bars are spawned once for the whole scene, the art is swapped on
//! state change ([`update_chrome_art`]) rather than re-spawned. The notice line
//! moves with it.

use bevy::prelude::*;
use bevy::text::LineHeight;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::config::ClientConfig;
use crate::plugins::settings::options::GameOptions;

use super::assets::IntroV2Assets;
use super::IntroV2State;

/// Bar rects, verbatim: `Rect="0,0,1600,172"` and `Rect="0,1030,1600,172"` in
/// the trees' 1600x1200 design space, as shares of it, so the bars scale with the
/// window. The lower one overruns the canvas by 2px on purpose: the last two rows
/// of its art are transparent, and the world would show through them.
const DESIGN_H: f32 = 1200.0;
const BAR_H: f32 = 172.0;
const LOWER_BAR_TOP: f32 = 1030.0;
/// Where the upper bar ends and the lower one begins, and halfway between them, as
/// shares of the screen's height: what the lobby's windows are placed from
/// ([`WindowPlace::ScreenPoint`](sro_ui::bind::WindowPlace::ScreenPoint)).
pub const UPPER_BAR_END: f32 = BAR_H / DESIGN_H;
pub const LOWER_BAR: f32 = LOWER_BAR_TOP / DESIGN_H;
pub const BETWEEN_THE_BARS: f32 = (UPPER_BAR_END + LOWER_BAR) / 2.0;
const BAR_H_PCT: f32 = 100.0 * UPPER_BAR_END;
const LOWER_BAR_TOP_PCT: f32 = 100.0 * LOWER_BAR;

/// Notice-line colour: `GDR_TEXT_MESSAGE` (`CIFTextBox`, id 500)
/// `FontColor="255,255,103,29"` — resinfo COLOR is ARGB, so RGB(255,103,29).
/// Byte-exact; do not "fix" it against the editor-scratch `Color=` on the same
/// block (`255,23,9,242`). The create tree has it white.
const NOTICE_COLOR: Color = Color::srgb_u8(255, 103, 29);
/// How high a row of the notice is [F OpenVSRO, e404152d5].
const NOTICE_ROW: f32 = 15.0;

/// Where the notice begins, right of and below the upper left corner of the
/// lower bar, in pixels of the screen, and its colour. The `Rect` of id 500 is
/// empty: the original places it in code [F OpenVSRO, e404152d5].
fn notice_look(tree: BarTree) -> (Vec2, Color) {
    match tree {
        BarTree::Title => (Vec2::new(9.0, 24.0), NOTICE_COLOR),
        BarTree::Select => (Vec2::new(26.0, 29.0), NOTICE_COLOR),
        BarTree::Create => (Vec2::new(26.0, 29.0), Color::WHITE),
    }
}

/// Ours (`scenes.notice_at_login`): how far below the middle of the screen the notice stands on the
/// title. The login (`or_login.txt`) ends 198 pixels below it, and the list of the servers, which is
/// higher, 215.
const BELOW_LOGIN: f32 = 222.0;

/// How long a notice stands [F OpenVSRO, e404152d5].
const NOTICE_SECONDS: f32 = 15.0;

/// Marker for the top bar.
#[derive(Component, Default, Clone)]
pub struct HeaderV2;

/// Marker for the bottom bar.
#[derive(Component, Default, Clone)]
pub struct FooterV2;

/// Marker for the notice line at the bottom of the screen.
#[derive(Component, Default, Clone)]
pub struct InfoTextV2;

/// Replaces the notice line's content.
#[derive(Message)]
pub struct InfoTextV2Update(pub String);

/// Which intro tree frames a given state (see the table in the module doc).
/// Split out of the asset lookup so the mapping itself is testable.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum BarTree {
    /// `pstitle_europe.txt:729/710`
    Title,
    /// `pscharacterselect_europe.txt:1010/991` — the list and the region board
    /// are both sections of that one tree
    Select,
    /// `pscharactercreate_europe.txt:253/234` — red, not black
    Create,
}

pub fn bar_tree(state: IntroV2State) -> BarTree {
    match state {
        IntroV2State::CharacterCreate => BarTree::Create,
        IntroV2State::CharacterList | IntroV2State::RegionSelect => BarTree::Select,
        IntroV2State::Loading
        | IntroV2State::Splash
        | IntroV2State::LoginForm
        | IntroV2State::ServerSelection => BarTree::Title,
    }
}

fn bar_art(state: IntroV2State, assets: &IntroV2Assets) -> (Handle<Image>, Handle<Image>) {
    match bar_tree(state) {
        BarTree::Create => (assets.redbar_up.clone(), assets.redbar_down.clone()),
        BarTree::Select => (assets.blackbar_up.clone(), assets.blackbar_down.clone()),
        BarTree::Title => (assets.title_bar_up.clone(), assets.title_bar_down.clone()),
    }
}

pub fn header(assets: &IntroV2Assets) -> impl Scene {
    // spawned in Loading; the title art is what the first visible state
    // (Splash) declares, and update_chrome_art swaps it from there on
    let image = assets.title_bar_up.clone();
    bsn! {
        HeaderV2
        Name("Header V2")
        ImageNode { image: {image}, image_mode: NodeImageMode::Stretch }
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            height: percent(BAR_H_PCT),
            top: px(0),
        }
        Pickable::IGNORE
    }
}

pub fn footer(assets: &IntroV2Assets) -> impl Scene {
    let image = assets.title_bar_down.clone();
    bsn! {
        FooterV2
        Name("Footer V2")
        ImageNode { image: {image}, image_mode: NodeImageMode::Stretch }
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            height: percent(BAR_H_PCT),
            top: percent(LOWER_BAR_TOP_PCT),
        }
        Pickable::IGNORE
    }
}

/// Its place and its colour come with the state, see [`update_chrome_art`].
pub fn info_text(fonts: &FontAssets) -> impl Bundle {
    (
        InfoTextV2,
        Name::new("Info Text V2"),
        Text::default(),
        TextFont {
            font: fonts.nine.clone().into(),
            font_size: FontSize::Px(font_index_px(0)),
            ..default()
        },
        LineHeight::Px(NOTICE_ROW),
        TextColor(NOTICE_COLOR),
        // only under the login, where no bar is behind it
        TextShadow {
            offset: Vec2::splat(1.0),
            color: Color::NONE,
        },
        Node {
            position_type: PositionType::Absolute,
            top: percent(LOWER_BAR_TOP_PCT),
            left: px(0),
            right: px(0),
            ..default()
        },
        Pickable::IGNORE,
    )
}

/// Swap the bars to the art the current intro state's tree declares. The bars
/// are spawned once for the whole scene, so without this the create screen
/// keeps the select screen's black bars where the data says red. The notice line
/// goes to where that tree has it.
pub fn update_chrome_art(
    // Option: the sub-state resource only exists while the intro scene runs
    state: Option<Res<State<IntroV2State>>>,
    assets: Option<Res<IntroV2Assets>>,
    mut headers: Query<&mut ImageNode, (With<HeaderV2>, Without<FooterV2>)>,
    mut footers: Query<&mut ImageNode, (With<FooterV2>, Without<HeaderV2>)>,
    mut notices: Query<
        (&mut Node, &mut TextColor, &mut TextLayout, &mut TextShadow),
        With<InfoTextV2>,
    >,
    config: Option<Res<ClientConfig>>,
) {
    let (Some(state), Some(assets)) = (state, assets) else {
        return;
    };
    let (up, down) = bar_art(**state, &assets);
    for mut image in headers.iter_mut() {
        if image.image != up {
            image.image = up.clone();
        }
    }
    for mut image in footers.iter_mut() {
        if image.image != down {
            image.image = down.clone();
        }
    }
    let tree = bar_tree(**state);
    let (corner, color) = notice_look(tree);
    let at_login =
        tree == BarTree::Title && config.is_some_and(|config| config.scenes.notice_at_login);
    let (top, margin, justify, shade) = if at_login {
        let margin = UiRect::top(px(BELOW_LOGIN));
        (percent(50), margin, Justify::Center, Color::BLACK)
    } else {
        let margin = UiRect::px(corner.x, 0.0, corner.y, 0.0);
        (
            percent(LOWER_BAR_TOP_PCT),
            margin,
            Justify::Left,
            Color::NONE,
        )
    };
    for (mut node, mut text_color, mut layout, mut shadow) in &mut notices {
        if (node.top, node.margin) != (top, margin) {
            (node.top, node.margin) = (top, margin);
        }
        text_color.set_if_neq(TextColor(color));
        if layout.justify != justify {
            layout.justify = justify;
        }
        if shadow.color != shade {
            shadow.color = shade;
        }
    }
}

/// A notice of the creation is about the name that was typed there, so it goes with it.
pub fn clear_notice(mut notices: Query<&mut Text, With<InfoTextV2>>) {
    for mut text in &mut notices {
        text.0.clear();
    }
}

/// Shows the newest notice for [`NOTICE_SECONDS`]. The original sounds with each
/// one, whether it is good news or bad [F OpenVSRO, e404152d5].
pub fn update_info_text(
    time: Res<Time>,
    mut reader: MessageReader<InfoTextV2Update>,
    mut query: Query<&mut Text, With<InfoTextV2>>,
    assets: Option<Res<IntroV2Assets>>,
    options: Res<GameOptions>,
    mut seconds_left: Local<f32>,
    mut commands: Commands,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };
    if let Some(InfoTextV2Update(notice)) = reader.read().last() {
        text.0.clone_from(notice);
        *seconds_left = NOTICE_SECONDS;
        let sound = assets.zip(options.audio.fx_playback());
        if let (Some((assets, playback)), false) = (sound, notice.is_empty()) {
            commands.spawn((AudioPlayer::new(assets.sound_error.clone()), playback));
        }
    } else if *seconds_left > 0.0 {
        *seconds_left -= time.delta_secs();
        if *seconds_left <= 0.0 {
            text.0.clear();
        }
    }
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::ui::UiGlobalTransform;
    use sro_ui::bind::{LayoutRef, WindowSpec};

    use super::super::char_buttons_window::CharButtonsWindow;
    use super::super::char_create_screen_window::CharCreateButtonsWindow;
    use super::super::char_custom_window::CharCustomWindow;
    use super::super::char_delete_window::{CharDeleteWindow, CharRemainWindow};
    use super::super::char_explain_window::CharExplainWindow;
    use super::super::char_info_window::tests::our_section_in;
    use super::super::char_info_window::CharInfoWindow;
    use super::super::char_rotate_window::CharRotateWindow;
    use super::super::people::{China, Europe};
    use super::*;
    use crate::plugins::hud::window_smoke::layout_app;

    /// Where the upper left corner of window `W` is on a screen of `size`.
    fn corner_of<W: WindowSpec>(size: UVec2) -> (i32, i32) {
        let LayoutRef::ClassSection { section, .. } = W::LAYOUT else {
            panic!("{:?} has no section", W::ID);
        };
        let place = our_section_in(W::PLACES.unwrap(), section).rect;
        let [left, top, width, height] = place.map(|side| px(side as f32));
        let mut node = Node {
            position_type: PositionType::Absolute,
            left,
            top,
            width,
            height,
            ..default()
        };
        W::PLACE.stand(&mut node);
        let (mut app, _) = layout_app(size);
        let root = app.world_mut().spawn(node).id();
        app.update();
        let world = app.world();
        let middle = world.get::<UiGlobalTransform>(root).unwrap().translation;
        let half = world.get::<ComputedNode>(root).unwrap().size() / 2.0;
        let corner = (middle - half).round().as_ivec2();
        (corner.x, corner.y)
    }

    /// Every window of the lobby stands where the original has it, on a screen
    /// of any size [F OpenVSRO, e404152d5].
    #[test]
    fn the_windows_stand_at_the_edges_of_the_screen() {
        for (w, h) in [(800, 600), (1440, 900), (1920, 1080)] {
            let size = UVec2::new(w as u32, h as u32);
            let on_screen = |y: i32| (y * h + 600) / 1200;
            let (upper, lower) = (on_screen(172), on_screen(1030));
            let info = corner_of::<CharInfoWindow>(size);
            assert_eq!(info, (w - 271, upper + 41));
            let start = corner_of::<CharButtonsWindow>(size);
            assert_eq!(start, (w - 313, lower + 27));
            let remain = corner_of::<CharRemainWindow>(size);
            assert_eq!(remain, ((w - 328) / 2, lower - 102));
            let warning = corner_of::<CharDeleteWindow>(size);
            assert_eq!(warning, ((w - 344) / 2, (h - 192) / 2));

            let confirm = corner_of::<CharCreateButtonsWindow<Europe>>(size);
            assert_eq!(confirm, (w - 209, lower + 27));
            let turn = corner_of::<CharRotateWindow>(size);
            assert_eq!(turn, (w - 165, lower - 69));
            let china = corner_of::<CharExplainWindow<China>>(size);
            assert_eq!(china, (w - 224, lower - 288));
            let europe = corner_of::<CharExplainWindow<Europe>>(size);
            assert_eq!(europe, (w - 234, lower - 339));
            // the original rounds the middle down, so ours may be one lower
            let (left, top) = corner_of::<CharCustomWindow<China>>(size);
            let middle = (upper + lower) / 2;
            assert_eq!(left, 75);
            assert!((0..=1).contains(&(top - (middle - 155))), "{w}x{h}: {top}");
        }
    }

    /// Measured on the original at 800x600 (capture-orig 28-12-selected.jpg).
    #[test]
    fn the_selection_stands_as_on_the_picture_of_the_original() {
        let size = UVec2::new(800, 600);
        assert_eq!(corner_of::<CharInfoWindow>(size), (529, 127));
        assert_eq!(corner_of::<CharButtonsWindow>(size), (487, 542));
    }

    /// The bar height is the authored one, not a round percentage: 172 of the
    /// 1600x1200 design space. The old 15% was unsourced and 8px too tall.
    #[test]
    fn the_bar_height_is_the_authored_rect() {
        assert_eq!(BAR_H, 172.0);
        assert!((BAR_H_PCT - 14.3333).abs() < 0.001);
        assert_ne!(BAR_H_PCT, 15.0);
    }

    /// The middle of the first and of the last row of the screen lie in the drawn
    /// rows of the art: all but the last two of its 172.
    #[test]
    fn the_bars_reach_the_edges_of_the_screen() {
        for (width, height) in [(1600, 1200), (1920, 1080), (1440, 900), (800, 600)] {
            let (mut app, _) = layout_app(UVec2::new(width, height));
            app.add_plugins(bevy::scene::ScenePlugin);
            let assets = IntroV2Assets::default();
            let world = app.world_mut();
            let upper = world.spawn_scene(header(&assets)).unwrap().id();
            let lower = world.spawn_scene(footer(&assets)).unwrap().id();
            app.update();
            let row_at = |bar: Entity, y: f32| {
                let world = app.world();
                let middle = world.get::<UiGlobalTransform>(bar).unwrap().translation;
                let size = world.get::<ComputedNode>(bar).unwrap().size();
                (y - (middle.y - size.y / 2.0)) / size.y * BAR_H
            };
            let drawn = 0.0..BAR_H - 2.0;
            let last = height as f32 - 0.5;
            assert!(drawn.contains(&row_at(upper, 0.5)), "{width}x{height}");
            assert!(drawn.contains(&row_at(lower, last)), "{width}x{height}");
        }
    }

    /// The line begins in the lower bar, where the original has it on each
    /// screen, and is written in the font of the game.
    #[test]
    fn the_notice_begins_where_the_original_has_it() {
        let (mut app, _) = layout_app(UVec2::new(1024, 768));
        app.init_resource::<IntroV2Assets>()
            .add_systems(Update, update_chrome_art);
        let font = app.world().resource::<Assets<Font>>().reserve_handle();
        let fonts = FontAssets {
            one: default(),
            two: default(),
            three: default(),
            nine: font.clone(),
        };
        let line = app.world_mut().spawn(info_text(&fonts)).id();
        let written_in = &app.world().get::<TextFont>(line).unwrap().font;
        assert_eq!(*written_in, font.into());

        let bar = (768.0 * LOWER_BAR_TOP / DESIGN_H).round();
        for (state, corner, color) in [
            (IntroV2State::LoginForm, (9.0, bar + 24.0), NOTICE_COLOR),
            (
                IntroV2State::CharacterList,
                (26.0, bar + 29.0),
                NOTICE_COLOR,
            ),
            (
                IntroV2State::CharacterCreate,
                (26.0, bar + 29.0),
                Color::WHITE,
            ),
        ] {
            app.insert_resource(State::new(state));
            app.update();
            let world = app.world();
            let middle = world.get::<UiGlobalTransform>(line).unwrap().translation;
            let half = world.get::<ComputedNode>(line).unwrap().size() / 2.0;
            let begins = (middle - half).round();
            assert_eq!(begins, Vec2::from(corner), "{state:?}");
            let shown_in = world.get::<TextColor>(line).unwrap().0;
            assert_eq!(shown_in, color, "{state:?}");
        }
    }

    /// Ours: under the login, in its middle, and elsewhere where it always is.
    #[test]
    fn the_notice_can_stand_under_the_login() {
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../config.example");
        let mut config = ClientConfig::from_file(example).unwrap();
        config.scenes.notice_at_login = true;
        let (mut app, _) = layout_app(UVec2::new(1440, 900));
        app.init_resource::<IntroV2Assets>()
            .insert_resource(config)
            .add_systems(Update, update_chrome_art);
        let fonts = FontAssets {
            one: default(),
            two: default(),
            three: default(),
            nine: default(),
        };
        let line = app.world_mut().spawn(info_text(&fonts)).id();
        let list_top = (900.0 * LOWER_BAR_TOP / DESIGN_H).round() + 29.0;
        for (state, top, justify) in [
            (IntroV2State::LoginForm, 672.0, Justify::Center),
            (IntroV2State::CharacterList, list_top, Justify::Left),
        ] {
            app.insert_resource(State::new(state));
            app.update();
            let world = app.world();
            let middle = world.get::<UiGlobalTransform>(line).unwrap().translation;
            let half = world.get::<ComputedNode>(line).unwrap().size() / 2.0;
            assert_eq!((middle - half).y.round(), top, "{state:?}");
            let layout = world.get::<TextLayout>(line).unwrap();
            assert_eq!(layout.justify, justify, "{state:?}");
        }
    }

    #[test]
    fn a_notice_of_the_creation_goes_with_it() {
        let mut world = World::new();
        let line = world.spawn((InfoTextV2, Text::new("Valid ID"))).id();
        world.run_system_once(clear_notice).unwrap();
        assert!(world.get::<Text>(line).unwrap().0.is_empty());
    }

    /// Three trees, three bar pairs — and the create screen's are RED. A
    /// `blackbar` sweep alone misses that entirely, and the two black pairs
    /// are different arts, so "black for everything but create" is also wrong.
    #[test]
    fn each_intro_state_gets_its_own_trees_art() {
        assert_eq!(bar_tree(IntroV2State::CharacterCreate), BarTree::Create);
        assert_eq!(bar_tree(IntroV2State::CharacterList), BarTree::Select);
        assert_eq!(bar_tree(IntroV2State::RegionSelect), BarTree::Select);
        for state in [
            IntroV2State::Loading,
            IntroV2State::Splash,
            IntroV2State::LoginForm,
            IntroV2State::ServerSelection,
        ] {
            assert_eq!(bar_tree(state), BarTree::Title, "{state:?}");
        }
        // the title and select trees name DIFFERENT blackbar variants
        // (blackbar_up_18_europe vs blackbar_up_europe), so they are two
        // trees, not one shared pair
        assert_ne!(
            bar_tree(IntroV2State::Splash),
            bar_tree(IntroV2State::CharacterList)
        );
    }

    /// The notice colour is the block's `FontColor` (ARGB), not its `Color=`.
    #[test]
    fn the_notice_colour_is_the_fontcolor_not_the_scratch_color() {
        assert_eq!(NOTICE_COLOR, Color::srgb_u8(255, 103, 29));
        // Color="255,23,9,242" on the same block is editor scratch
        assert_ne!(NOTICE_COLOR, Color::srgb_u8(23, 9, 242));
    }

    #[test]
    fn a_notice_sounds_and_goes_after_fifteen_seconds() {
        let mut app = App::new();
        app.add_message::<InfoTextV2Update>()
            .init_resource::<Time>()
            .init_resource::<GameOptions>()
            .init_resource::<IntroV2Assets>()
            .add_systems(Update, update_info_text);
        let line = app.world_mut().spawn((InfoTextV2, Text::default())).id();
        let mut after = |seconds: u64, said: Option<&str>| {
            if let Some(said) = said {
                app.world_mut()
                    .write_message(InfoTextV2Update(said.to_string()));
            }
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_secs(seconds));
            app.update();
            let mut sounds = app.world_mut().query::<&AudioPlayer>();
            let sounds = sounds.iter(app.world()).count();
            (app.world().get::<Text>(line).unwrap().0.clone(), sounds)
        };
        let shows = |line: &str, sounds: usize| (line.to_string(), sounds);

        assert_eq!(after(0, Some("Taken")), shows("Taken", 1));
        assert_eq!(after(14, None), shows("Taken", 1));
        assert_eq!(after(0, Some("Valid ID")), shows("Valid ID", 2));
        assert_eq!(after(14, None), shows("Valid ID", 2));
        assert_eq!(after(1, None), shows("", 2));
        assert_eq!(after(0, Some("")), shows("", 2));
    }
}
