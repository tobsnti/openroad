//! Who the best of a job are, as the master of its guild tells it: the window "Ranking -
//! Merchant activity" by their level, and "Ranking - Weekly donation" by what they earned in the
//! last week. Over the second list stands what the player earned in this week so far.
//!
//! Their sizes are from `resinfo/ginterface.txt`, and their controls and rows from the files in
//! [`Look`] [F OpenVSRO, e404152d5: `CIFJobRank`, `CIFJobContributionRank`]. The answer of the
//! master (0xB0E4) opens them.
//!
//! **Two stated deviations (ADR 0009).** Each pick of the line asks the master again; the original
//! asks once and keeps the list. And the line "Last week's job activity ranking" is not drawn, for
//! our server lists who the best are now.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::character_data::JobInfo;
use packets::agent::job::{JobEarningsRow, JobLevelRow, JobRanking, JobRankingResponse};

use super::former_jobs::share;
use super::guild::AtNpc;
use super::model::NpcDialogState;
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::textdata::job::{rank_name_key, JobType, RankNameSet};
use crate::assets::FontAssets;
use crate::plugins::hud::community::page::{spawn_row, spawn_tree};
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::{HudLayouts, LayoutEntities};
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::page_spin::PageSpin;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::player::Player;
use crate::plugins::textdata::{plain_text, Tables};
use crate::scenes::SceneState;

/// What the two windows differ in.
struct Look {
    window_file: &'static str,
    row_file: &'static str,
    size: (f32, f32),
    /// The tree has the list as its ten rows.
    list: Area,
    /// The `ID`s of those rows, and of the page.
    rows: RangeInclusive<i32>,
    page: i32,
}

static BY_LEVEL: Look = Look {
    window_file: "ifjobrank.txt",
    row_file: "ifjobrankslot.txt",
    size: (388.0, 369.0),
    list: (20.0, 91.0, 346.0, 231.0),
    rows: 20..=29,
    page: 40,
};
static BY_EARNINGS: Look = Look {
    window_file: "ifjobcontributionrank.txt",
    row_file: "ifjobcontributionrankslot.txt",
    size: (388.0, 500.0),
    list: (20.0, 220.0, 346.0, 231.0),
    rows: 30..=39,
    page: 50,
};
const ROWS: usize = 10;

/// The `ID`s of the cells of a row. The last is there by level alone.
const RANK: i32 = 10;
const ALIAS: i32 = 11;
const LEVEL: i32 = 12;
const AMOUNT: i32 = 13;
const TITLE: i32 = 14;

/// The `ID` of the line of the window by level that is not drawn.
const LAST_WEEK: i32 = 8;
/// The `ID`s of the window by earnings: what is about the player, what it reads without that, and
/// the line and the head over the list.
const OWN: RangeInclusive<i32> = 10..=16;
const OWN_LINE: i32 = 10;
const OWN_AMOUNT_HEAD: i32 = 13;
const OWN_ALIAS: i32 = 14;
const OWN_LEVEL: i32 = 15;
const OWN_AMOUNT: i32 = 16;
const NO_OWN: i32 = 60;
const LIST_LINE: i32 = 20;
const AMOUNT_HEAD: i32 = 28;

/// What traders earn, and what the others do: the title, the line over the list, the name of it,
/// and the line over what the player earned.
const DONATION: [(&str, &str); 4] = [
    (
        "UIIT_STT_JOBGUILD_TRADER_MENU_DONATIONRANK",
        "Ranking - Weekly donation",
    ),
    (
        "UIIT_STT_JOBGUILD_CONTRIBUTERANK",
        "Last week's donation ranking",
    ),
    ("UIIT_STT_DONATION", "Donation amount"),
    (
        "UIIT_STT_JOBGUILD_MYCONTRIBUTE",
        "[%s]'s donation details this week till now.",
    ),
];
const CONTRIBUTION: [(&str, &str); 4] = [
    (
        "UIIT_STT_JOBGUILD_HUNTER_MENU_CONTRIBUTERANK",
        "Ranking - Weekly contribution",
    ),
    (
        "UIIT_STT_JOBGUILD_CONTRIBUTERANK2",
        "Last week's contribution ranking",
    ),
    ("UIIT_STT_CONTRIBUTE", "Contribution"),
    (
        "UIIT_STT_JOBGUILD_MYCONTRIBUTE2",
        "[%s]'s contribution details this week till now.",
    ),
];

/// Texts by the `ID`s of the controls they stand in.
type Texts = Vec<(i32, String)>;

/// What a window shows of an answer.
struct Shown {
    look: &'static Look,
    title: (&'static str, &'static str),
    /// The `ID`s that are not drawn.
    left_out: RangeInclusive<i32>,
    texts: Texts,
    rows: Vec<Texts>,
}

impl Shown {
    fn by_level(job: JobType, ranked: &[JobLevelRow], tables: &Tables) -> Self {
        let row = |row: &JobLevelRow| {
            let level = row.progress.level;
            let (share, _) = share(&row.progress, tables.level_data.job_exp(level));
            let names = match row.origin {
                0 => RankNameSet::Chinese,
                _ => RankNameSet::European,
            };
            let title = rank_name_key(job, level, names);
            let title = title.map_or("", |key| tables.ui_strings.get_or(&key, ""));
            vec![
                (RANK, row.rank.to_string()),
                (ALIAS, row.alias.clone()),
                (LEVEL, level.to_string()),
                (AMOUNT, format!("{}%", (share * 100.0) as u32)),
                (TITLE, title.to_string()),
            ]
        };
        let title = match job {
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
        };
        Self {
            look: &BY_LEVEL,
            title,
            left_out: LAST_WEEK..=LAST_WEEK,
            texts: Vec::new(),
            rows: ranked.iter().map(row).collect(),
        }
    }

    /// Who is not in the guild, or has no alias or no experience yet, reads nothing of its own.
    fn by_earnings(
        job: JobType,
        ranked: &[JobEarningsRow],
        own: Option<&JobInfo>,
        tables: &Tables,
    ) -> Self {
        let words = match job {
            JobType::Trader => DONATION,
            JobType::Thief | JobType::Hunter => CONTRIBUTION,
        };
        let [title, ..] = words;
        let [_, line, amount, own_line] =
            words.map(|(key, english)| plain_text(tables.ui_strings.get_or(key, english)));
        let mut texts = vec![
            (LIST_LINE, line),
            (AMOUNT_HEAD, amount.clone()),
            (OWN_AMOUNT_HEAD, amount),
        ];
        let own = own
            .filter(|own| own.job_type == job as u8 && !own.job_name.is_empty() && own.job_exp > 0);
        if let Some(own) = own {
            texts.extend([
                (OWN_LINE, format_template(&own_line, &[&own.job_name])),
                (OWN_ALIAS, own.job_name.clone()),
                (OWN_LEVEL, own.job_level.to_string()),
                (OWN_AMOUNT, own.job_contribution.to_string()),
            ]);
        }
        let row = |row: &JobEarningsRow| {
            vec![
                (RANK, row.rank.to_string()),
                (ALIAS, row.alias.clone()),
                (LEVEL, row.level.to_string()),
                (AMOUNT, format_thousands(row.earnings.into())),
            ]
        };
        Self {
            look: &BY_EARNINGS,
            title,
            left_out: own.map_or(OWN, |_| NO_OWN..=NO_OWN),
            texts,
            rows: ranked.iter().map(row).collect(),
        }
    }
}

/// On the root of a window, with the file of its controls.
#[derive(Component)]
pub struct RankingWindow(&'static str);

/// The list; its children are the rows of the page that `spin` stands at.
#[derive(Component)]
pub struct RankList {
    look: &'static Look,
    ranked: Vec<Texts>,
    spin: Entity,
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for look in [&BY_LEVEL, &BY_EARNINGS] {
        layouts.request(&asset_server, look.window_file);
        layouts.request(&asset_server, look.row_file);
    }
}

fn write(texts: &[(i32, String)], parts: &LayoutEntities, commands: &mut Commands) {
    for (id, text) in texts {
        if let Some(control) = parts.text_by_id.get(id) {
            commands.entity(*control).insert(Text::new(text));
        }
    }
}

/// A list of the same kind that is open already makes room for the new one.
pub fn open_ranking(
    mut answers: MessageReader<JobRankingResponse>,
    (dialog, ids, player): (
        Res<NpcDialogState>,
        Query<&NetworkId>,
        Query<&CharacterInfo, With<Player>>,
    ),
    open: Query<(Entity, &RankingWindow)>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let known = answers.read().filter_map(|answer| match answer {
        JobRankingResponse::Known { job, ranking } => Some((JobType::from_wire(*job)?, ranking)),
        JobRankingResponse::Refused { .. } => None,
    });
    let Some((job, ranking)) = known.last() else {
        return;
    };
    let shown = match ranking {
        JobRanking::Level { rows } => Shown::by_level(job, rows, &tables),
        JobRanking::Earnings { rows } => {
            let own = player.single().ok().and_then(|info| info.job.as_ref());
            Shown::by_earnings(job, rows, own, &tables)
        }
    };
    let look = shown.look;
    let npc = dialog.npc().and_then(|npc| ids.get(npc).ok());
    let trees = [look.window_file, look.row_file].map(|file| layouts.get(file, &files));
    let (Some(npc), [Some(tree), Some(_)], Ok(camera)) = (npc, trees, cameras.single()) else {
        return;
    };
    for (window, RankingWindow(file)) in &open {
        if *file == look.window_file {
            commands.entity(window).despawn();
        }
    }
    let s = hud_scale();
    let (key, english) = shown.title;
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        tables.ui_strings.get_or(key, english),
        WindowGeometry {
            outer: look.size,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        s,
        GameWindowStyle::default(),
    );
    let root = window.root;
    commands.entity(root).insert((
        RankingWindow(look.window_file),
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
    let is_drawn = |control: &&Element| match control.entries.get("ID") {
        Some(Value::Integer(id)) => !look.rows.contains(id) && !shown.left_out.contains(id),
        _ => true,
    };
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &TextFont::from(fonts.two.clone()),
        controls.filter(is_drawn),
        window.content,
        s,
    );
    write(&shown.texts, &parts, &mut commands);
    let Some(&spin) = parts.by_id.get(&look.page) else {
        return;
    };
    let pages = shown.rows.len().div_ceil(ROWS).max(1) as u8;
    commands.entity(spin).insert(PageSpin { pages, page: 0 });
    let ranked = shown.rows;
    let list = RankList { look, ranked, spin };
    commands.spawn((list, plate_node(look.list), ChildOf(window.content)));
}

/// Makes the rows of a list anew when its window opens and when the player turns the page.
pub fn fill_ranking(
    turned: Query<&PageSpin, Changed<PageSpin>>,
    lists: Query<(Entity, &RankList)>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let s = hud_scale();
    let font = TextFont::from(fonts.two.clone());
    for (list, RankList { look, ranked, spin }) in &lists {
        let tree = layouts.get(look.row_file, &files);
        let (Ok(spin), Some(tree)) = (turned.get(*spin), tree) else {
            continue;
        };
        let cells = tree.0.iter().flat_map(|section| &section.structs);
        let mut page = ranked.iter().skip(usize::from(spin.page) * ROWS);
        commands.entity(list).despawn_related::<Children>();
        for place in 0..ROWS {
            let list = (list, look.list.2);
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
            write(row, &cells, &mut commands);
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

    /// The player has `own` job and talks to the master of the traders, who answers with the list.
    fn answered(look: &Look, controls: &[(&str, i32)], own: JobInfo, ranking: JobRanking) -> App {
        let mut app = hud_app();
        plant_tree(&mut app, look.window_file, controls);
        let cells = [
            ("AMOUNT", AMOUNT),
            ("LEVEL", LEVEL),
            ("ALIAS", ALIAS),
            ("RANK", RANK),
        ];
        plant_tree(&mut app, look.row_file, &cells);
        let world = app.world_mut();
        let job = Some(own);
        world.spawn((Player, CharacterInfo { job, ..default() }));
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![0x14],
        });
        world.write_message(JobRankingResponse::Known { job: 1, ranking });
        app.update();
        app
    }

    fn trader(alias: &str) -> JobInfo {
        JobInfo {
            job_name: alias.into(),
            job_type: 1,
            job_level: 3,
            job_exp: 9,
            job_contribution: 1234,
            job_reward: 0,
        }
    }

    /// What is written in the one with `Top`, from the top.
    fn texts<Top: Component>(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut tops = world.query_filtered::<Entity, With<Top>>();
        let top = tops.single(world).expect("the list is open");
        let mut children = world.query::<&Children>();
        let children = children.query(world);
        let all = children.iter_descendants_depth_first(top);
        let texts = all.filter_map(|entity| world.get::<Text>(entity));
        let texts = texts.map(|text| text.0.clone());
        texts.filter(|text| !text.is_empty()).collect()
    }

    #[test]
    fn the_answer_of_the_master_opens_the_list_at_its_first_page() {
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
        let page = [("PAGE", BY_LEVEL.page)];
        let mut app = answered(&BY_LEVEL, &page, trader("Fox"), ranking);
        let shown = texts::<RankList>(&mut app);
        assert_eq!(shown[..5], ["1", "Fox1", "7", "100%", "2"]);
        assert_eq!(shown.len(), 40);

        let world = app.world_mut();
        let mut spins = world.query::<&mut PageSpin>();
        let mut spin = spins.single_mut(world).expect("the window has one");
        assert_eq!(*spin, PageSpin { pages: 2, page: 0 });
        spin.page = 1;
        app.update();
        assert_eq!(texts::<RankList>(&mut app), ["11", "Fox11", "7", "100%"]);
    }

    /// Who has no alias reads what stands there without one.
    #[test]
    fn a_member_reads_what_it_earned_itself() {
        let controls = [
            ("PAGE", BY_EARNINGS.page),
            ("NO_OWN", NO_OWN),
            ("OWN_AMOUNT", OWN_AMOUNT),
            ("OWN_LINE", OWN_LINE),
        ];
        let line = "[Fox]'s donation details this week till now.";
        for (alias, own) in [("Fox", Some(line)), ("", None)] {
            let rows = vec![JobEarningsRow {
                rank: 1,
                alias: "Owl".into(),
                level: 2,
                earnings: 56_789,
            }];
            let ranking = JobRanking::Earnings { rows };
            let mut app = answered(&BY_EARNINGS, &controls, trader(alias), ranking);
            assert_eq!(texts::<RankList>(&mut app), ["1", "Owl", "2", "56,789"]);
            let window = texts::<RankingWindow>(&mut app);
            let shown = window.iter().find(|text| text.contains("this week"));
            assert_eq!(shown.map(String::as_str), own);
            assert_eq!(window.contains(&"1234".into()), own.is_some());
            let mut names = app.world_mut().query::<&Name>();
            let mut names = names.iter(app.world()).map(Name::as_str);
            assert_eq!(names.any(|name| name == "NO_OWN"), own.is_none());
        }
    }
}
