//! The window of the list. `ifapprenticeshiphonorranking.txt` says where its parts are, and
//! `ifapprenticeshiphonorslot.txt` what a row has. Both are read from the player's own files.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::academy::RankedAcademy;

use super::HonorRanking;
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset};
use crate::assets::FontAssets;
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::layout::{spawn_controls, HudLayouts};
use crate::plugins::hud::page_spin::PageSpin;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::scenes::SceneState;

const WINDOW_FILE: &str = "ifapprenticeshiphonorranking.txt";
const ROW_FILE: &str = "ifapprenticeshiphonorslot.txt";

/// `GDR_APPRENTICESHIP_HONOR_RANK` in `ginterface.txt`.
const SIZE: (f32, f32) = (512.0, 386.0);

/// The black plate below the rows, the button that closes the window, and the page.
const PLATE: i32 = 1;
const CONFIRM: i32 = 3;
const PAGE: i32 = 4;
/// The rows follow each other from this one on.
const FIRST_ROW: i32 = 30;
const ROWS: usize = 10;
/// A row is a strip of its own class.
const ROW_CLASS: &str = "CIFApprenticeShipHonorSlot";

/// The cells of a row.
const PLACE: i32 = 1;
const HONOR_MARK: i32 = 2;
const LEADER: i32 = 3;
const LEVEL: i32 = 4;
const GRADUATES: i32 = 5;
const GUILD: i32 = 6;

/// On the root of the window, with the scale it was built with.
#[derive(Component)]
pub struct RankingWindow {
    scale: f32,
}

#[derive(Component)]
pub struct RankingPage;

/// Around the cells of a row, by its number on the page.
#[derive(Component)]
pub struct Cells(usize);

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE] {
        layouts.request(&asset_server, file);
    }
}

fn press_close(_: On<Activate>, mut ranking: ResMut<HonorRanking>) {
    ranking.0 = None;
}

/// Opens the window with each list, on its first page, and closes it without one.
pub fn show_window(
    ranking: Res<HonorRanking>,
    windows: Query<Entity, With<RankingWindow>>,
    cameras: Query<Entity, With<Camera2d>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    if !windows.is_empty() && !ranking.is_changed() {
        return;
    }
    for window in &windows {
        commands.entity(window).despawn();
    }
    let (Some(list), Ok(camera)) = (&ranking.0, cameras.single()) else {
        return;
    };
    let trees = [WINDOW_FILE, ROW_FILE].map(|file| layouts.get(file, &files));
    let [Some(tree), Some(_)] = trees else {
        return;
    };

    let s = hud_scale();
    let title = tables
        .ui_strings
        .get_or("UIIT_STT_TC_HONOR_RANKING", "Honor Rank");
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        title,
        WindowGeometry {
            outer: SIZE,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        s,
        GameWindowStyle::default(),
    );
    commands.entity(window.root).insert((
        RankingWindow { scale: s },
        DespawnOnExit(SceneState::GameWorld),
        Stand::Middle,
    ));
    commands
        .entity(window.expect_close_button())
        .observe(press_close);

    let sections = tree.0.iter().rev();
    let controls = sections.flat_map(|section| &section.structs).map(as_strip);
    let controls: Vec<Element> = controls.collect();
    let parts = spawn_controls(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &TextFont::from(fonts.two.clone()),
        controls.iter(),
        window.content,
        s,
    );
    if let Some(plate) = parts.by_id.get(&PLATE) {
        commands
            .entity(*plate)
            .insert(BackgroundColor(Color::BLACK));
    }
    if let Some(confirm) = parts.by_id.get(&CONFIRM) {
        commands.entity(*confirm).observe(press_close);
    }
    if let Some(page) = parts.by_id.get(&PAGE) {
        let pages = list.len().div_ceil(ROWS).max(1) as u8;
        let first = PageSpin { pages, page: 0 };
        commands.entity(*page).insert((RankingPage, first));
    }
    for (row, id) in (0..ROWS).zip(FIRST_ROW..) {
        if let Some(strip) = parts.by_id.get(&id) {
            let whole = Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            };
            commands.spawn((Cells(row), whole, Pickable::IGNORE, ChildOf(*strip)));
        }
    }
}

/// `control`, of a class that the layouts know, if it is a row.
fn as_strip(control: &Element) -> Element {
    let mut control = control.clone();
    if control.typ == ROW_CLASS {
        control.typ = "CIFBarWnd".to_owned();
    }
    control
}

/// Fills the rows when the window has opened, and when its page is turned.
pub fn show_rows(
    ranking: Res<HonorRanking>,
    windows: Query<&RankingWindow>,
    pages: Query<&PageSpin, (With<RankingPage>, Changed<PageSpin>)>,
    rows: Query<(Entity, &Cells)>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let Some(list) = &ranking.0 else {
        return;
    };
    let (Ok(window), Ok(spin)) = (windows.single(), pages.single()) else {
        return;
    };
    let Some(tree) = layouts.get(ROW_FILE, &files) else {
        return;
    };
    let font = TextFont::from(fonts.two.clone());
    let first = usize::from(spin.page) * ROWS;
    for (row, Cells(number)) in &rows {
        commands.entity(row).despawn_related::<Children>();
        let Some(academy) = list.get(first + number) else {
            continue;
        };
        let cells = spawn_controls(
            &mut commands,
            &asset_server,
            &tables.ui_strings,
            &font,
            tree.0.iter().flat_map(|section| &section.structs),
            row,
            window.scale,
        );
        for (id, value) in values(academy, &tables.ui_strings) {
            if let Some(cell) = cells.text_by_id.get(&id) {
                commands.entity(*cell).insert(Text::new(value));
            }
        }
        if let Some(mark) = cells.by_id.get(&HONOR_MARK) {
            let rank = academy.honor_rank;
            let art = format!("media://interface/ifcommon/com_honor_level_{rank}.ddj");
            let art = ImageNode::new(asset_server.load(art));
            commands.entity(*mark).insert(art);
        }
    }
}

/// What the cells of `academy` say.
fn values(academy: &RankedAcademy, strings: &ClientUiStrings) -> [(i32, String); 5] {
    let levels = format!("{}({})", academy.level, academy.highest_level);
    let guild = match academy.guild.as_str() {
        "" => strings.get_or("UIIT_STT_NO_GUILD", "<No guild>"),
        guild => guild,
    };
    [
        (PLACE, academy.place.to_string()),
        (LEADER, academy.leader.clone()),
        (LEVEL, levels + strings.get_or("UIIT_STT_LEVEL_LV", "Lv")),
        (GRADUATES, academy.graduates.to_string()),
        (GUILD, guild.to_owned()),
    ]
}

#[cfg(test)]
mod tests {
    use packets::agent::academy::{AcademyRanking, AcademyRankingResponse};

    use super::*;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};

    /// A list of `count` academies, the first of which has a guild.
    fn list(count: u32) -> AcademyRankingResponse {
        let academy = |place| RankedAcademy {
            place,
            honor_rank: 1,
            leader: format!("Leader{place}"),
            level: 60,
            highest_level: 62,
            graduates: 100 + place,
            guild: if place == 1 { "Guild" } else { "" }.to_owned(),
        };
        AcademyRankingResponse {
            result: 1,
            ranking: Some(AcademyRanking {
                academies: (1..=count).map(academy).collect(),
            }),
            error_code: None,
        }
    }

    fn hud() -> App {
        let mut app = hud_app();
        let rows = FIRST_ROW..FIRST_ROW + ROWS as i32;
        let parts = [PLATE, CONFIRM, PAGE].into_iter().chain(rows);
        let parts: Vec<_> = parts.map(|id| ("PART", id)).collect();
        plant_tree(&mut app, WINDOW_FILE, &parts);
        let cells = (PLACE..=GUILD).map(|id| ("CELL", id));
        plant_tree(&mut app, ROW_FILE, &cells.collect::<Vec<_>>());
        app
    }

    fn hear(app: &mut App, answer: AcademyRankingResponse) {
        app.world_mut().write_message(answer);
        app.update();
    }

    /// The texts of the cells.
    fn told(app: &mut App) -> Vec<String> {
        let mut texts = app.world_mut().query::<(&Text, &ChildOf)>();
        let world = app.world();
        let is_in_a_row = |of: &ChildOf| {
            let row = world.get::<ChildOf>(of.parent());
            row.is_some_and(|row| world.get::<Cells>(row.parent()).is_some())
        };
        let texts = texts.iter(world).filter(|(_, of)| is_in_a_row(of));
        texts.map(|(text, _)| text.0.clone()).collect()
    }

    #[test]
    fn a_page_has_ten_academies() {
        let mut app = hud();
        hear(&mut app, list(11));
        let first = told(&mut app);
        for shown in [
            "1",
            "10",
            "Leader1",
            "60(62)Lv",
            "101",
            "Guild",
            "<No guild>",
        ] {
            assert!(first.iter().any(|text| text == shown), "{shown}");
        }
        assert!(!first.iter().any(|text| text == "Leader11"));

        let world = app.world_mut();
        let mut pages = world.query_filtered::<&mut PageSpin, With<RankingPage>>();
        let mut spin = pages.single_mut(world).unwrap();
        assert_eq!(*spin, PageSpin { pages: 2, page: 0 });
        spin.page = 1;
        app.update();
        let second = told(&mut app);
        assert!(second.iter().any(|text| text == "Leader11"));
        assert!(!second.iter().any(|text| text == "Leader1"));
    }

    /// Without any academy too.
    #[test]
    fn the_list_opens_the_window_and_a_press_closes_it() {
        let mut app = hud();
        let windows = |app: &mut App| {
            let world = app.world_mut();
            let mut windows = world.query::<&RankingWindow>();
            windows.iter(world).count()
        };
        assert_eq!(windows(&mut app), 0);
        for _ in 0..2 {
            hear(&mut app, list(0));
            assert_eq!(windows(&mut app), 1);
        }
        let world = app.world_mut();
        let mut parts = world.query::<(Entity, &Name)>();
        let parts = parts
            .iter(world)
            .filter(|(_, name)| name.as_str() == "PART");
        let parts: Vec<Entity> = parts.map(|(part, _)| part).collect();
        for entity in parts {
            world.trigger(Activate { entity });
        }
        app.update();
        assert_eq!(windows(&mut app), 0);
    }
}
