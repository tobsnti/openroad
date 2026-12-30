//! The job of the player: what it wants of the master of a job guild, and what the
//! server's answers make of it. The boxes that ask are in `hud::npc_dialog`.
//!
//! As the original client does it [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::character_data::JobInfo;
use packets::agent::job::{
    safe_trade, Job, JobAliasRequest, JobAliasResponse, JobHistoryRequest, JobHistoryResponse,
    JobJoinRequest, JobJoinResponse, JobLeaveRequest, JobLeaveResponse, JobProgress,
    JobProgressUpdate, JobRankingRequest, JobRankingResponse, JobRewardRequest, JobRewardResponse,
    SafeTradeUpdate, TradeStageUpdate, JOB_ALIAS_CHECK, JOB_ALIAS_TAKE, JOB_REWARD_TAKE,
};
use packets::agent::wait::WaitUpdate;

use crate::assets::textdata::job::{rank_name_key, JobType, RankNameSet};
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::system_message::model::{
    format_template, SystemMessageClass, SystemMessageLine, SystemMessageLog,
};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientLevelData, Tables};
use crate::scenes::SceneState;

/// What the player wants of the master of a job guild, whose unique id is `npc`.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum JobAction {
    /// 0x70E1.
    Join { npc: u32, job: Job },
    /// 0x70E2.
    Leave { npc: u32 },
    /// 0x70E3: whether the player could have this alias.
    CheckAlias { npc: u32, alias: String },
    /// 0x70E3.
    TakeAlias { npc: u32, alias: String },
    /// 0x70E4, with the `kind` of list.
    AskRanking { npc: u32, job: Job, kind: u8 },
    /// 0x70E5, with the `kind` of request.
    AskReward { npc: u32, kind: u8 },
    /// 0x70E6.
    AskFormerJobs { npc: u32 },
}

/// What the server says of the trade of the player.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnTrade {
    /// How much the goods on its transport count: 0 without any, and up to 5 stars.
    pub stars: u8,
    /// Whether no thief may attack it.
    pub is_safe: bool,
    /// How many safe trades the player began today and how many a day has. `None` as long as
    /// the NPC it talks to says nothing of them.
    pub safe_trades: Option<(u8, u8)>,
    /// Until when it buys no bargain goods, by the time the app runs.
    pub barred_until: Duration,
}

/// For how long the player buys no more bargain goods once the talk in which it bought some is
/// over [F OpenVSRO, e404152d5].
pub const BARGAIN_WAIT: Duration = Duration::from_secs(10 * 60);

impl OwnTrade {
    /// How long it is from `now` until the player buys bargain goods again.
    pub fn bargain_wait(&self, now: Duration) -> Option<Duration> {
        let left = self.barred_until.saturating_sub(now);
        (!left.is_zero()).then_some(left)
    }
}

const JOINED: (&str, &str) = ("UIIT_MSG_JOBGUILD_JOIN_COMPELET", "Joined the job league.");
const LEFT: (&str, &str) = ("UIIT_MSG_JOBGUILD_WITHD_COMPELET", "Left the job league.");
const FIRST_ALIAS: (&str, &str) = ("UIIT_MSG_ALIAS_CREATE_COMPLETE", "Alias has been created.");
const NEW_ALIAS: (&str, &str) = ("UIIT_MSG_ALIAS_MODIFY_COMPLETE", "Alias has been changed.");
const REWARDED: (&str, &str) = (
    "UIIT_MSG_OUTCOM_COMPLETE",
    "A reward of [%s]gold has been received.",
);
const SAFE_TRADE: (&str, &str) = (
    "UIIT_MSG_SAFETRADE_PROGRESS",
    "Safe trade will begin.[%d]/[%d]",
);
const NO_MORE_SAFE_TRADES: (&str, &str) = (
    "UIIT_MSG_SAFETRADE_NUMBER_ERR_LIMIT",
    "You have no safe trades left today.",
);

pub struct JobPlugin;

impl Plugin for JobPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OwnTrade>()
            .add_message::<JobAction>()
            .add_message::<Refusal>()
            .add_message::<ShowToast>()
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(OwnTrade::default());
            })
            .add_systems(
                Update,
                (
                    send_actions,
                    on_answers,
                    on_progress,
                    on_trade_news,
                    on_wait,
                ),
            );
    }
}

fn send_actions(mut actions: MessageReader<JobAction>, out: NetOut) {
    for action in actions.read() {
        match action.clone() {
            JobAction::Join { npc, job } => out.send(JobJoinRequest {
                npc_unique_id: npc,
                job: job as u8,
            }),
            JobAction::Leave { npc } => out.send(JobLeaveRequest { npc_unique_id: npc }),
            JobAction::CheckAlias { npc, alias } => out.send(JobAliasRequest {
                npc_unique_id: npc,
                kind: JOB_ALIAS_CHECK,
                alias,
            }),
            JobAction::TakeAlias { npc, alias } => out.send(JobAliasRequest {
                npc_unique_id: npc,
                kind: JOB_ALIAS_TAKE,
                alias,
            }),
            JobAction::AskRanking { npc, job, kind } => out.send(JobRankingRequest {
                npc_unique_id: npc,
                job: job as u8,
                kind,
            }),
            JobAction::AskReward { npc, kind } => out.send(JobRewardRequest {
                npc_unique_id: npc,
                kind,
            }),
            JobAction::AskFormerJobs { npc } => out.send(JobHistoryRequest { npc_unique_id: npc }),
        };
    }
}

/// The answers change what the client knows of the player's job, and the player reads
/// what became of it. That an alias is free, who the best of a job are, what a guild owes the
/// player, and what it was before, the boxes read themselves.
///
/// The message log and the texts are the HUD's, without which this plugin runs too.
#[allow(clippy::too_many_arguments)]
fn on_answers(
    mut joins: MessageReader<JobJoinResponse>,
    mut leaves: MessageReader<JobLeaveResponse>,
    mut aliases: MessageReader<JobAliasResponse>,
    mut histories: MessageReader<JobHistoryResponse>,
    mut rankings: MessageReader<JobRankingResponse>,
    mut rewards: MessageReader<JobRewardResponse>,
    mut player: Query<&mut CharacterInfo, With<Player>>,
    tables: Option<Res<Tables>>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut refusals: MessageWriter<Refusal>,
) {
    let mut say = |(key, english): (&'static str, &'static str), args: &[&str]| {
        let strings = tables.as_ref().map(|tables| &tables.ui_strings);
        let text = strings.map_or(english, |strings| strings.get_or(key, english));
        let text = format_template(text, args);
        match &mut log {
            Some(log) => log.tell(text),
            None => info!("job (headless): {text}"),
        }
    };
    for answer in joins.read() {
        match *answer {
            JobJoinResponse::Joined {
                job,
                level,
                experience,
            } => {
                if let Some(own) = own_job(&mut player) {
                    (own.job_type, own.job_level, own.job_exp) = (job, level, experience);
                }
                say(JOINED, &[]);
            }
            JobJoinResponse::Refused { code } => {
                refusals.write(Refusal::Job(code));
            }
        }
    }
    for answer in leaves.read() {
        match *answer {
            JobLeaveResponse::Left => {
                if let Some(own) = own_job(&mut player) {
                    own.job_name.clear();
                    (own.job_type, own.job_level, own.job_exp) = (0, 0, 0);
                    own.job_contribution = 0;
                }
                say(LEFT, &[]);
            }
            JobLeaveResponse::Refused { code } => {
                refusals.write(Refusal::Job(code));
            }
        }
    }
    for answer in aliases.read() {
        match answer {
            JobAliasResponse::Granted {
                kind: JOB_ALIAS_TAKE,
                alias,
            } => {
                let mut done = FIRST_ALIAS;
                if let Some(own) = own_job(&mut player) {
                    if !own.job_name.is_empty() {
                        done = NEW_ALIAS;
                    }
                    own.job_name.clone_from(alias);
                }
                say(done, &[]);
            }
            JobAliasResponse::Granted { .. } => {}
            JobAliasResponse::Refused { code, .. } => {
                refusals.write(Refusal::Job(*code));
            }
        }
    }
    for answer in rewards.read() {
        match *answer {
            JobRewardResponse::Known {
                kind: JOB_REWARD_TAKE,
                gold,
            } => say(REWARDED, &[&format_thousands(gold.into())]),
            JobRewardResponse::Known { .. } => {}
            JobRewardResponse::Refused { code, .. } => {
                refusals.write(Refusal::Job(code));
            }
        }
    }
    for answer in rankings.read() {
        if let JobRankingResponse::Refused { code, .. } = *answer {
            refusals.write(Refusal::Job(code));
        }
    }
    for answer in histories.read() {
        if let JobHistoryResponse::Refused { code } = *answer {
            refusals.write(Refusal::Job(code));
        }
    }
}

/// What the player learnt in its job (0x30E6), or lost. A new rank is told on its own.
fn on_progress(
    mut news: MessageReader<JobProgressUpdate>,
    mut player: Query<&mut CharacterInfo, With<Player>>,
    tables: Option<Res<Tables>>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for &JobProgressUpdate { job, progress } in news.read() {
        let Some(own) = own_job(&mut player) else {
            continue;
        };
        let before = JobProgress {
            level: own.job_level,
            experience: own.job_exp,
        };
        (own.job_type, own.job_level, own.job_exp) = (job, progress.level, progress.experience);
        let (Some(tables), Some(log), Some(job)) = (&tables, &mut log, JobType::from_wire(job))
        else {
            continue;
        };
        let (strings, name) = (&tables.ui_strings, job.ui_token());
        if progress.level > before.level {
            let rank = rank_name_key(job, progress.level, RankNameSet::Chinese);
            let rank = rank.map_or("", |key| strings.get_or(&key, "a higher rank"));
            let key = format!("UIIT_STT_JOB_LVUP_{name}_CLASS");
            let text = strings.get_or(&key, "Job level increased to [%s]");
            let text = format_template(text, &[rank]);
            toasts.write(ShowToast::new(ToastKind::Warning, text));
        }
        let learnt = learnt(before, progress, &tables.level_data);
        let (ending, english) = match learnt {
            0 => continue,
            1.. => ("GET", "Job Experience Point [%d] gained."),
            _ => ("LOST", "Job Experience Point [%d] lost."),
        };
        let key = format!("UIIT_STT_JOB_EXP_{name}_{ending}");
        let text = strings.get_or(&key, english);
        log.push(SystemMessageLine {
            class: Some(SystemMessageClass::Acquisition),
            text: format_template(text, &[&learnt.abs().to_string()]),
        });
    }
}

/// How much experience lies between `before` and `now`, which is one level away at most.
fn learnt(before: JobProgress, now: JobProgress, levels: &ClientLevelData) -> i64 {
    let level = |level| i64::from(levels.job_exp(level).unwrap_or(0));
    let more = i64::from(now.experience) - i64::from(before.experience);
    if now.level > before.level {
        more + level(before.level)
    } else if now.level < before.level {
        more - level(now.level)
    } else {
        more
    }
}

/// How much the goods of the player count (0x30E8), and whether its trade is a safe one
/// (0x34D5).
fn on_trade_news(
    mut stages: MessageReader<TradeStageUpdate>,
    mut safety: MessageReader<SafeTradeUpdate>,
    mut trade: ResMut<OwnTrade>,
    tables: Option<Res<Tables>>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for news in stages.read() {
        trade.stars = news.stage;
    }
    let text = |(key, english): (&'static str, &'static str)| {
        let strings = tables.as_ref().map(|tables| &tables.ui_strings);
        strings.map_or(english, |strings| strings.get_or(key, english))
    };
    for news in safety.read() {
        trade.is_safe = matches!(news, SafeTradeUpdate::On { .. });
        match *news {
            SafeTradeUpdate::On { why, count, most } if why == safe_trade::BEGINS => {
                let numbers = [count, most].map(|number| number.to_string());
                let text = format_template(text(SAFE_TRADE), &numbers.each_ref().map(|n| &n[..]));
                toasts.write(ShowToast::new(ToastKind::Warning, text));
            }
            SafeTradeUpdate::Off { why } if why == safe_trade::NO_MORE_TODAY => {
                if let Some(log) = &mut log {
                    log.tell(text(NO_MORE_SAFE_TRADES));
                }
            }
            _ => {}
        }
    }
}

/// 0x320C: how long the player buys no bargain goods.
fn on_wait(mut waits: MessageReader<WaitUpdate>, time: Res<Time>, mut trade: ResMut<OwnTrade>) {
    for wait in waits.read() {
        if let WaitUpdate::SpecialTrade { seconds } = *wait {
            let seconds = u64::try_from(seconds).unwrap_or_default();
            trade.barred_until = time.elapsed() + Duration::from_secs(seconds);
        }
    }
}

fn own_job<'a>(player: &'a mut Query<&mut CharacterInfo, With<Player>>) -> Option<&'a mut JobInfo> {
    player.single_mut().ok()?.into_inner().job.as_mut()
}

#[cfg(test)]
mod tests {
    use packets::agent::job::{job_error, JOB_REWARD_ASK};
    use sro_textdata::leveldata::LevelData;

    use super::*;
    use crate::plugins::error_text::refusals_told;

    #[test]
    fn bargain_goods_stay_barred_for_as_long_as_the_server_says() {
        let mut app = app(1, 1, 0);
        app.world_mut()
            .write_message(WaitUpdate::SpecialTrade { seconds: 90 });
        app.update();
        let mut left_after = |seconds| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(seconds));
            let now = time.elapsed();
            app.world().resource::<OwnTrade>().bargain_wait(now)
        };
        assert_eq!(left_after(30), Some(Duration::from_secs(60)));
        assert_eq!(left_after(60), None);
    }

    /// A client whose player has this job.
    fn app(job_type: u8, job_level: u8, job_exp: u32) -> App {
        let mut app = App::new();
        app.add_plugins(JobPlugin)
            .init_resource::<Tables>()
            .init_resource::<SystemMessageLog>()
            .add_message::<JobJoinResponse>()
            .add_message::<JobLeaveResponse>()
            .add_message::<JobAliasResponse>()
            .add_message::<JobRankingResponse>()
            .add_message::<JobRewardResponse>()
            .add_message::<JobHistoryResponse>()
            .add_message::<JobProgressUpdate>()
            .add_message::<TradeStageUpdate>()
            .add_message::<SafeTradeUpdate>()
            .add_message::<WaitUpdate>()
            .init_resource::<Time>();
        let job = JobInfo {
            job_name: String::new(),
            job_type,
            job_level,
            job_exp,
            job_contribution: 0,
            job_reward: 0,
        };
        let info = CharacterInfo {
            job: Some(job),
            ..default()
        };
        app.world_mut().spawn((Player, info));
        app
    }

    fn job(app: &mut App) -> JobInfo {
        let mut players = app.world_mut().query::<&CharacterInfo>();
        let info = players.single(app.world()).unwrap();
        info.job.clone().unwrap()
    }

    /// The last line the player read.
    fn told(app: &App) -> String {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().last().unwrap().text.clone()
    }

    fn toasts(app: &mut App) -> Vec<String> {
        let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
        toasts.drain().map(|toast| toast.text).collect()
    }

    #[test]
    fn the_answers_change_the_job_and_the_player_reads_so() {
        let mut app = app(0, 0, 0);
        let after = |app: &mut App| {
            app.update();
            let job = job(app);
            let told = told(app);
            (job.job_type, job.job_level, job.job_exp, job.job_name, told)
        };
        let expected = |job, level, experience, alias: &str, told: &str| {
            (job, level, experience, alias.to_string(), told.to_string())
        };

        let joined = JobJoinResponse::Joined {
            job: Job::Thief as u8,
            level: 3,
            experience: 7,
        };
        app.world_mut().write_message(joined);
        assert_eq!(after(&mut app), expected(2, 3, 7, "", JOINED.1));
        for (alias, told) in [("Fox", FIRST_ALIAS.1), ("Wolf", NEW_ALIAS.1)] {
            for kind in [JOB_ALIAS_CHECK, JOB_ALIAS_TAKE] {
                let alias = alias.to_string();
                let granted = JobAliasResponse::Granted { kind, alias };
                app.world_mut().write_message(granted);
            }
            assert_eq!(after(&mut app), expected(2, 3, 7, alias, told));
        }
        for code in [job_error::IN_SUIT, job_error::ON_QUEST] {
            app.world_mut()
                .write_message(JobLeaveResponse::Refused { code });
            assert_eq!(after(&mut app), expected(2, 3, 7, "Wolf", NEW_ALIAS.1));
            assert_eq!(refusals_told(&mut app), [Refusal::Job(code)]);
            assert!(Refusal::Job(code).row().is_some());
        }
        app.world_mut().write_message(JobLeaveResponse::Left);
        assert_eq!(after(&mut app), expected(0, 0, 0, "", LEFT.1));
    }

    /// The experience starts anew with every rank.
    #[test]
    fn the_player_reads_what_it_learnt_and_its_new_rank() {
        let mut app = app(1, 1, 70_000);
        let job_exp = [(1, 70_875)].into();
        let levels = LevelData {
            job_exp,
            ..default()
        };
        app.insert_resource(Tables {
            level_data: ClientLevelData::from_data(levels),
            ..default()
        });
        let rank = "Job level increased to [a higher rank]";
        for (level, experience, line, toast) in [
            (1, 70_100, "Job Experience Point [100] gained.", None),
            (2, 25, "Job Experience Point [800] gained.", Some(rank)),
            (2, 5, "Job Experience Point [20] lost.", None),
        ] {
            let progress = JobProgress { level, experience };
            let news = JobProgressUpdate { job: 1, progress };
            app.world_mut().write_message(news);
            app.update();
            let own = job(&mut app);
            assert_eq!((own.job_level, own.job_exp), (level, experience));
            assert_eq!(told(&app), line);
            assert_eq!(toasts(&mut app), Vec::from_iter(toast));
        }
    }

    #[test]
    fn the_player_reads_what_its_guild_paid_and_not_what_it_owes() {
        let mut app = app(3, 1, 0);
        for (kind, gold) in [(JOB_REWARD_TAKE, 1_234), (JOB_REWARD_ASK, 5_678)] {
            app.world_mut()
                .write_message(JobRewardResponse::Known { kind, gold });
            app.update();
            assert_eq!(told(&app), "A reward of [1,234]gold has been received.");
        }
    }

    #[test]
    fn a_safe_trade_is_announced_until_there_are_no_more_of_them() {
        let mut app = app(1, 1, 0);
        let mut hear = |news: SafeTradeUpdate| {
            app.world_mut().write_message(news);
            app.update();
            let is_safe = app.world().resource::<OwnTrade>().is_safe;
            (is_safe, toasts(&mut app).len())
        };
        let on = |why| SafeTradeUpdate::On {
            why,
            count: 3,
            most: 8,
        };
        assert_eq!(hear(on(safe_trade::BEGINS)), (true, 1));
        assert_eq!(hear(on(safe_trade::GOES_ON)), (true, 0));
        let why = safe_trade::NO_MORE_TODAY;
        assert_eq!(hear(SafeTradeUpdate::Off { why }), (false, 0));
        assert_eq!(told(&app), NO_MORE_SAFE_TRADES.1);
    }
}
