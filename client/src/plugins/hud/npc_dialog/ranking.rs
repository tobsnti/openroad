//! Who the best of a job are, as the master of its guild tells it: the window "Ranking -
//! Merchant activity".
//!
//! Its size is from `resinfo/ginterface.txt`, its controls from `resinfo/ifjobrank.txt`, and its
//! rows from `resinfo/ifjobrankslot.txt` [F OpenVSRO, e404152d5: `CIFJobRank`]. The answer of the
//! master (0xB0E4) opens it.
//!
//! **Two stated deviations (ADR 0009).** Each pick of the line asks the master again; the original
//! asks once and keeps the list. And the line "Last week's job activity ranking" is not drawn, for
//! our server lists who the best are now.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::job::{JobLevelRow, JobRanking, JobRankingResponse};

use super::former_jobs::share;
use super::guild::AtNpc;
use super::model::NpcDialogState;
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::textdata::job::{rank_name_key, JobType, RankNameSet};
use crate::assets::FontAssets;
use crate::plugins::hud::community::page::{small_font, spawn_row, spawn_tree};
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::page_spin::PageSpin;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const WINDOW_FILE: &str = "ifjobrank.txt";
const ROW_FILE: &str = "ifjobrankslot.txt";

const SIZE: (f32, f32) = (388.0, 369.0);
/// The tree has the list as its ten rows.
const LIST: Area = (20.0, 91.0, 346.0, 231.0);
const ROWS: usize = 10;

/// The `ID`s of the line that is not drawn, of the page, and of the cells of a row.
const LAST_WEEK: i32 = 8;
const PAGE: i32 = 40;
const RANK: i32 = 10;
const ALIAS: i32 = 11;
const LEVEL: i32 = 12;
const SHARE: i32 = 13;
const TITLE: i32 = 14;

/// On the root of the window.
#[derive(Component)]
pub struct RankingWindow;

/// The list; its children are the rows of the page that `spin` stands at.
#[derive(Component)]
pub struct RankList {
    job: JobType,
    ranked: Vec<JobLevelRow>,
    spin: Entity,
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE] {
        layouts.request(&asset_server, file);
    }
}

fn title(job: JobType) -> (&'static str, &'static str) {
    match job {
        JobType::Trader => (
            "UIIT_STT_JOBGUILD_TRADER_MENU_JOBRANK",
            "Ranking - Merchant activity",
        ),
        JobType::Thief => (
            "UIIT_STT_JOBGUILD_THIEF_MENU_JOBRANK",
            "Ranking - Thief activity",
        ),
        JobType::Hunter => (
            "UIIT_STT_JOBGUILD_HUNTER_MENU_JOBRANK",
            "Ranking - Hunter activity",
        ),
    }
}

/// Whether the control is the line that is not drawn, or one of the rows, which the list makes.
fn is_left_out(control: &Element) -> bool {
    let id = control.entries.get("ID");
    matches!(id, Some(Value::Integer(LAST_WEEK | 20..=29)))
}

/// A list that is open already makes room for the new one.
pub fn open_ranking(
    mut answers: MessageReader<JobRankingResponse>,
    (dialog, ids): (Res<NpcDialogState>, Query<&NetworkId>),
    open: Query<Entity, With<RankingWindow>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let known = answers.read().filter_map(|answer| match answer {
        JobRankingResponse::Known {
            job,
            ranking: JobRanking::Level { rows },
        } => Some((JobType::from_wire(*job)?, rows)),
        _ => None,
    });
    let Some((job, ranked)) = known.last() else {
        return;
    };
    let npc = dialog.npc().and_then(|npc| ids.get(npc).ok());
    let trees = [WINDOW_FILE, ROW_FILE].map(|file| layouts.get(file, &files));
    let (Some(npc), [Some(tree), Some(_)], Ok(camera)) = (npc, trees, cameras.single()) else {
        return;
    };
    for window in &open {
        commands.entity(window).despawn();
    }
    let s = hud_scale();
    let (key, english) = title(job);
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        tables.ui_strings.get_or(key, english),
        WindowGeometry {
            outer: SIZE,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        s,
        GameWindowStyle::default(),
    );
    let root = window.root;
    commands.entity(root).insert((
        RankingWindow,
        AtNpc(npc.0),
        DespawnOnExit(SceneState::GameWorld),
        Stand::Middle,
    ));
    commands.entity(window.expect_close_button()).observe(
        move |_: On<Activate>, mut commands: Commands| {
            commands.entity(root).despawn();
        },
    );

    let controls = tree.0.iter().flat_map(|section| &section.structs);
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &small_font(&fonts),
        controls.filter(|control| !is_left_out(control)),
        window.content,
        s,
    );
    let Some(&spin) = parts.by_id.get(&PAGE) else {
        return;
    };
    let pages = ranked.len().div_ceil(ROWS).max(1) as u8;
    commands.entity(spin).insert(PageSpin { pages, page: 0 });
    let ranked = ranked.clone();
    let list = RankList { job, ranked, spin };
    commands.spawn((list, plate_node(LIST), ChildOf(window.content)));
}

/// Makes the rows anew when the window opens and when the player turns the page.
pub fn fill_ranking(
    turned: Query<&PageSpin, Changed<PageSpin>>,
    lists: Query<(Entity, &RankList)>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let Ok((list, RankList { job, ranked, spin })) = lists.single() else {
        return;
    };
    let (Ok(spin), Some(tree)) = (turned.get(*spin), layouts.get(ROW_FILE, &files)) else {
        return;
    };
    let s = hud_scale();
    let font = small_font(&fonts);
    let cells = tree.0.iter().flat_map(|section| &section.structs);
    let mut page = ranked.iter().skip(usize::from(spin.page) * ROWS);
    commands.entity(list).despawn_related::<Children>();
    for place in 0..ROWS {
        let list = (list, LIST.2);
        let plate = spawn_row(&mut commands, &asset_server, list, place, false, s).id();
        let Some(row) = page.next() else {
            continue;
        };
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            &tables.ui_strings,
            &font,
            cells.clone(),
            plate,
            s,
        );
        let level = row.progress.level;
        let (share, _) = share(&row.progress, tables.level_data.job_exp(level));
        let names = match row.origin {
            0 => RankNameSet::Chinese,
            _ => RankNameSet::European,
        };
        let title = rank_name_key(*job, level, names);
        let title = title.map_or("", |key| tables.ui_strings.get_or(&key, ""));
        for (id, text) in [
            (RANK, row.rank.to_string()),
            (ALIAS, row.alias.clone()),
            (LEVEL, level.to_string()),
            (SHARE, format!("{}%", (share * 100.0) as u32)),
            (TITLE, title.to_string()),
        ] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                let text = (Text::new(text), TextLayout::no_wrap());
                commands.entity(*cell).insert(text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::job::JobProgress;

    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};

    /// What the rows say, from the top.
    fn texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut lists = world.query_filtered::<Entity, With<RankList>>();
        let list = lists.single(world).expect("the list is open");
        let mut children = world.query::<&Children>();
        let children = children.query(world);
        let all = children.iter_descendants_depth_first(list);
        let texts = all.filter_map(|entity| world.get::<Text>(entity));
        let texts = texts.map(|text| text.0.clone());
        texts.filter(|text| !text.is_empty()).collect()
    }

    #[test]
    fn the_answer_of_the_master_opens_the_list_at_its_first_page() {
        let mut app = hud_app();
        plant_tree(&mut app, WINDOW_FILE, &[("PAGE", PAGE)]);
        let cells = [
            ("SHARE", SHARE),
            ("LEVEL", LEVEL),
            ("ALIAS", ALIAS),
            ("RANK", RANK),
        ];
        plant_tree(&mut app, ROW_FILE, &cells);
        let world = app.world_mut();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![0x14],
        });
        let row = |rank| JobLevelRow {
            rank,
            alias: format!("Fox{rank}"),
            progress: JobProgress {
                level: 7,
                experience: 5,
            },
            origin: 0,
        };
        let rows = (1..=11).map(row).collect();
        let ranking = JobRanking::Level { rows };
        world.write_message(JobRankingResponse::Known { job: 1, ranking });
        app.update();
        let shown = texts(&mut app);
        assert_eq!(shown[..5], ["1", "Fox1", "7", "100%", "2"]);
        assert_eq!(shown.len(), 40);

        let world = app.world_mut();
        let mut spins = world.query::<&mut PageSpin>();
        let mut spin = spins.single_mut(world).expect("the window has one");
        assert_eq!(*spin, PageSpin { pages: 2, page: 0 });
        spin.page = 1;
        app.update();
        assert_eq!(texts(&mut app), ["11", "Fox11", "7", "100%"]);
    }
}
