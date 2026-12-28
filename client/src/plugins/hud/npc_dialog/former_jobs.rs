//! The box that shows how far the player came in each job, as the master of a job guild tells it.
//!
//! Its size and its title are from `resinfo/ginterface.txt`, its controls from
//! `resinfo/ifprevjobinfo.txt` [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use packets::agent::job::{JobHistoryResponse, JobProgress};

use super::guild::AtNpc;
use super::model::NpcDialogState;
use crate::assets::textdata::job::{rank_name_key, JobType, RankNameSet, MAX_JOB_RANK};
use crate::plugins::hud::game_window::text_line;
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::modal_dialog::{plate_node, Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::textdata::Tables;

/// **Ours**: the box is 44 wider than the original's, and its columns with it, for the English words.
const PLAN: BoxPlan = BoxPlan {
    size: (408.0, 164.0),
    title: (10.0, 11.0, 387.0, 12.0),
    title_text: (
        "UIIT_STT_NPC_CHATTING_JOBINFO_OLD",
        "Check previous job information",
    ),
    confirm: (166.0, 124.0, 76.0, 24.0),
    cancel: None,
};

/// The places of the first row, and how far down the next one is.
const ICON: Area = (14.0, 47.0, 16.0, 16.0);
const JOB: Area = (35.0, 49.0, 73.0, 14.0);
const LEVEL: Area = (112.0, 49.0, 40.0, 14.0);
const RANK: Area = (157.0, 49.0, 108.0, 14.0);
const STEP: f32 = 22.0;
/// The same of what is on the right of a row.
const BOARD: Area = (270.0, 47.0, 125.0, 12.0);
const GAUGE: Area = (273.0, 49.0, 120.0, 8.0);
const SHARE: Area = (273.0, 46.0, 120.0, 14.0);
const GAUGE_STEP: f32 = 23.0;

const BOARD_DDJ: &str = "media://interface/character/chr_stat_window02.ddj";

struct Row {
    job: JobType,
    label: (&'static str, &'static str),
    icon: &'static str,
    gauge: &'static str,
}

const ROWS: [Row; 3] = [
    Row {
        job: JobType::Trader,
        label: ("UIIT_STT_MERCHANT_LEVEL", "Trader Grade"),
        icon: "media://interface/ifcommon/com_job_merchant.ddj",
        gauge: "media://interface/character/chr_merchant_bar.ddj",
    },
    Row {
        job: JobType::Hunter,
        label: ("UIIT_STT_HUNTER_LEVEL", "Hunter Grade"),
        icon: "media://interface/ifcommon/com_job_hunter.ddj",
        gauge: "media://interface/character/chr_hunter_bar.ddj",
    },
    Row {
        job: JobType::Thief,
        label: ("UIIT_STT_THIEF_LEVEL", "Thief Grade"),
        icon: "media://interface/ifcommon/com_job_thief.ddj",
        gauge: "media://interface/character/chr_thief_bar.ddj",
    },
];

/// 0xB0E6 opens the box, if its master is still the one the player talks to.
pub fn show_former_jobs(
    mut answers: MessageReader<JobHistoryResponse>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    tables: Res<Tables>,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    for answer in answers.read() {
        let JobHistoryResponse::Known {
            trader,
            thief,
            hunter,
        } = answer
        else {
            continue;
        };
        let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) else {
            continue;
        };
        let root = (AtNpc(id.0), Name::from("Former Jobs"));
        boxes.open(&mut commands, root, &PLAN, on_close, |plate| {
            for (index, row) in ROWS.iter().enumerate() {
                let progress = match row.job {
                    JobType::Trader => trader,
                    JobType::Thief => thief,
                    JobType::Hunter => hunter,
                };
                let to_next = tables.level_data.job_exp(progress.level);
                spawn_row(plate, index as f32, row, progress, to_next, &boxes);
            }
        });
    }
}

fn spawn_row(
    plate: &mut ChildSpawnerCommands,
    index: f32,
    row: &Row,
    progress: &JobProgress,
    to_next: Option<u32>,
    boxes: &BoxBuilder,
) {
    let left = |(x, y, w, h): Area| (x, y + index * STEP, w, h);
    let right = |(x, y, w, h): Area| (x, y + index * GAUGE_STEP, w, h);
    let level = boxes.text("UIIT_STT_GRADE", "Level");
    let level = format!("{} {level}", progress.level);
    let rank = rank_name_key(row.job, progress.level, RankNameSet::Chinese);
    let rank = rank.map_or(String::new(), |key| boxes.text(&key, ""));
    let (share, share_text) = share(progress, to_next);

    plate.spawn(boxes.art(left(ICON), row.icon));
    plate.spawn(boxes.art(right(BOARD), BOARD_DDJ));
    let s = hud_scale();
    let (width, height) = (GAUGE.2 * s, GAUGE.3 * s);
    let track = Node {
        overflow: Overflow::clip(),
        ..plate_node(right(GAUGE))
    };
    plate
        .spawn((track, Pickable::IGNORE))
        .with_children(|track| {
            let fill = gauge_crop_node(gauge_fill_width(share, width), height);
            track.spawn((fill, Pickable::IGNORE)).with_children(|crop| {
                crop.spawn((
                    ImageNode {
                        image: boxes.asset_server.load(row.gauge),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    gauge_art_node(width, height),
                    Pickable::IGNORE,
                ));
            });
        });
    for (area, text, justify) in [
        (
            left(JOB),
            boxes.text(row.label.0, row.label.1),
            Justify::Left,
        ),
        (left(LEVEL), level, Justify::Right),
        (left(RANK), rank, Justify::Center),
    ] {
        plate.spawn(boxes.label(area, text, Color::WHITE, justify));
    }
    plate.spawn((
        Text::new(share_text),
        TextColor(Color::WHITE),
        text_line(&boxes.fonts, 1, Justify::Center, right(SHARE)),
    ));
}

/// How much of the experience `to_next` rank the player has, for the gauge and in words.
pub(super) fn share(progress: &JobProgress, to_next: Option<u32>) -> (f32, String) {
    if progress.level >= MAX_JOB_RANK {
        return (1.0, "100%".into());
    }
    let share = to_next.map_or(0.0, |whole| progress.experience as f32 / whole as f32);
    let percent = (share * 100.0) as u32;
    (share, format!("{percent}% ({})", progress.experience))
}

fn on_close(activate: On<Activate>, buttons: Query<&BoxButton>, mut commands: Commands) {
    if let Ok(button) = buttons.get(activate.entity) {
        commands.entity(button.root).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::modal_dialog::{box_app, press};
    use crate::plugins::hud::npc_dialog::model::DialogPage;

    #[test]
    fn the_gauge_fills_up_to_the_next_rank() {
        let of = |level, experience, to_next| share(&JobProgress { level, experience }, to_next);
        assert_eq!(of(0, 0, None), (0.0, "0% (0)".to_string()));
        assert_eq!(of(1, 500, Some(1000)), (0.5, "50% (500)".to_string()));
        assert_eq!(of(7, 500, Some(1000)), (1.0, "100%".to_string()));
    }

    #[test]
    fn the_box_opens_at_the_master_and_its_button_closes_it() {
        let mut app = box_app();
        app.init_resource::<NpcDialogState>()
            .add_message::<JobHistoryResponse>()
            .add_systems(Update, show_former_jobs);
        let known = JobHistoryResponse::Known {
            trader: JobProgress::default(),
            thief: JobProgress::default(),
            hunter: JobProgress::default(),
        };
        let open = |app: &mut App| {
            app.world_mut().write_message(known.clone());
            app.update();
            let world = app.world_mut();
            world.query::<&AtNpc>().iter(world).count()
        };
        assert_eq!(open(&mut app), 0, "nobody is talked to");
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        assert_eq!(open(&mut app), 1);
        press(app.world_mut(), true);
        let world = app.world_mut();
        assert_eq!(world.query::<&AtNpc>().iter(world).count(), 0);
    }
}
