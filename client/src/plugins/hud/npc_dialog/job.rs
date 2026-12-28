//! What the player can do about its job at the master of a job guild.
//!
//! The master's menu has lines for it, by the job the player has. Whether to join or to leave is
//! asked in the box of `hud::petition` before the request goes out. An alias has a box of its own
//! ([`super::job_alias`]), and so have the former jobs ([`super::former_jobs`])
//! [F OpenVSRO, e404152d5].
//!
//! The best of the guild's members stand in two windows ([`super::ranking`]). What the guild owes
//! a thief or a hunter the master says in the window of the talk.

use bevy::prelude::*;
use packets::agent::character_data::JobInfo;
use packets::agent::job::{
    Job, JobRewardResponse, JOB_RANKING_EARNINGS, JOB_RANKING_LEVEL, JOB_REWARD_ASK,
    JOB_REWARD_TAKE,
};

use super::job_alias::open_alias_box;
use super::model::{end_talk, DialogPage, NpcDialogState};
use crate::net::out::NetOut;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::modal_dialog::BoxBuilder;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::job::JobAction;
use crate::plugins::player::Player;
use crate::plugins::textdata::{plain_text, ClientUiStrings};

/// What the masters of the traders offer. Those of the thieves and of the hunters have the next
/// two numbers.
const TRADERS: u8 = 0x14;

/// The job guild whose master makes these offers.
pub fn guild_of(offers: &[u8]) -> Option<Job> {
    let offered = |job: &Job| offers.contains(&(TRADERS + *job as u8 - Job::Trader as u8));
    Job::ALL.into_iter().find(offered)
}

/// A line of the menu for jobs, and the message that the player picked it.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobLine {
    Join(Job),
    Leave(Job),
    TakeAlias(Job),
    ChangeAlias(Job),
    /// What the guild owes the player, with the kind of request: [`JOB_REWARD_ASK`] or
    /// [`JOB_REWARD_TAKE`].
    Reward(u8),
    /// Who earned the most in the last week.
    Earnings(Job),
    Ranking(Job),
    FormerJobs,
}

impl JobLine {
    /// The lines of the master of `guild` for a player with the job `own`, from the top.
    pub fn of(guild: Job, own: Option<&JobInfo>) -> Vec<Self> {
        let Some(own) = own else {
            return Vec::new();
        };
        let mut lines = match own.job_type {
            0 => vec![JobLine::Join(guild)],
            job if job != guild as u8 => Vec::new(),
            _ if own.job_name.is_empty() => vec![JobLine::Leave(guild), JobLine::TakeAlias(guild)],
            _ => vec![JobLine::Leave(guild), JobLine::ChangeAlias(guild)],
        };
        if own.job_type == guild as u8 && guild != Job::Trader {
            lines.push(JobLine::Reward(JOB_REWARD_ASK));
        }
        lines.extend([
            JobLine::Earnings(guild),
            JobLine::Ranking(guild),
            JobLine::FormerJobs,
        ]);
        lines
    }

    /// The key of its text, and what to show without one.
    pub fn label(self) -> (String, String) {
        let line = |key: &str, english: &str| {
            let key = format!("UIIT_STT_NPC_CHATTING_{key}");
            (key, english.to_string())
        };
        let (guild, end, does, what) = match self {
            JobLine::Join(guild) => (guild, "JOIN", "Join", "guild"),
            JobLine::Leave(guild) => (guild, "WITHD", "Leave", "guild"),
            JobLine::TakeAlias(guild) => (guild, "ALIASCREATE", "Make", "alias"),
            JobLine::ChangeAlias(guild) => (guild, "ALIASMODIFY", "Modify", "alias"),
            JobLine::Ranking(guild) => (guild, "JOBRANK", "Ranking -", "activity"),
            JobLine::Earnings(Job::Trader) => {
                return line("TRADERMENU_DONATIONRANK", "Ranking - weekly donation")
            }
            // the thieves have the lines of the hunters
            JobLine::Earnings(_) => {
                return line("HUNTERMENU_CONTRIBUTERANK", "Ranking - weekly contribution")
            }
            JobLine::Reward(_) => return line("HUNTERMENU_OUTCOME", "Collect this week's outcome"),
            JobLine::FormerJobs => return line("JOBINFO_OLD", "Check previous job information"),
        };
        let (key, name) = match guild {
            Job::Trader => ("TRADER", "merchant"),
            Job::Thief => ("THIEF", "thief"),
            Job::Hunter => ("HUNTER", "hunter"),
        };
        line(
            &format!("{key}MENU_{end}"),
            &format!("{does} {name} {what}"),
        )
    }
}

const JOIN: (&str, &str) = (
    "UIIT_STT_JOBGUILD_JOIN_WINDOW",
    "Join job league?<br>Other previous job information will reset when you join a league.<br>\
     You need certain gold depending on your level to join a league.",
);
const LEAVE: (&str, &str) = (
    "UIIT_STT_JOBGUILD_WITHD_WINDOW",
    "Leave job league?<br>The corresponding job information will reset when you leave the \
     league.<br>Job league you have left cannot be rejoined for 7 days.",
);

const REWARD: (&str, &str) = (
    "UIIT_STT_OUTCOME_WINDOW",
    "You have worked hard for a week.\n[%s]will receive following reward.\nReward : [%s]gold",
);

/// How the master tells the player called `name` how much `gold` the guild owes it.
pub fn reward_text(gold: u32, name: &str, strings: &ClientUiStrings) -> String {
    let template = strings.get_or(REWARD.0, REWARD.1);
    format_template(template, &[name, &format_thousands(gold.into())])
}

/// The question whether to do `action`, with a line for each of the `text`.
pub fn ask(action: JobAction, text: &str) -> Question {
    let lines = plain_text(text).lines().map(str::to_string).collect();
    Question::Job { action, lines }
}

/// A picked line asks whether to do it, for the alias, or the master about the best of the guild,
/// the reward or the former jobs.
#[allow(clippy::too_many_arguments)]
pub fn on_job_line(
    mut lines: MessageReader<JobLine>,
    dialog: Res<NpcDialogState>,
    ids: Query<&NetworkId>,
    player: Query<&CharacterInfo, With<Player>>,
    vitals: Res<PlayerVitals>,
    boxes: BoxBuilder,
    mut pending: ResMut<PendingPetition>,
    mut actions: MessageWriter<JobAction>,
    mut commands: Commands,
) {
    for line in lines.read() {
        let Some(id) = dialog.npc().and_then(|npc| ids.get(npc).ok()) else {
            continue;
        };
        let npc = id.0;
        match *line {
            JobLine::Join(job) => {
                let action = JobAction::Join { npc, job };
                pending.0 = Some(ask(action, &boxes.text(JOIN.0, JOIN.1)));
            }
            JobLine::Leave(_) => {
                let action = JobAction::Leave { npc };
                pending.0 = Some(ask(action, &boxes.text(LEAVE.0, LEAVE.1)));
            }
            JobLine::TakeAlias(_) | JobLine::ChangeAlias(_) => {
                let own = player.single().ok().and_then(|info| info.job.as_ref());
                let alias = own.map_or("", |job| job.job_name.as_str());
                open_alias_box(npc, alias, vitals.level, &boxes, &mut commands);
            }
            JobLine::Reward(kind) => {
                actions.write(JobAction::AskReward { npc, kind });
            }
            JobLine::Earnings(job) => {
                let kind = JOB_RANKING_EARNINGS;
                actions.write(JobAction::AskRanking { npc, job, kind });
            }
            JobLine::Ranking(job) => {
                let kind = JOB_RANKING_LEVEL;
                actions.write(JobAction::AskRanking { npc, job, kind });
            }
            JobLine::FormerJobs => {
                actions.write(JobAction::AskFormerJobs { npc });
            }
        }
    }
}

/// 0xB0E5: the master says how much the guild owes the player. Once it has paid, the talk is over.
pub fn on_reward(
    mut answers: MessageReader<JobRewardResponse>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut state: ResMut<NpcDialogState>,
) {
    for answer in answers.read() {
        match *answer {
            JobRewardResponse::Known {
                kind: JOB_REWARD_TAKE,
                ..
            } => end_talk(&out, &ids, &mut state),
            JobRewardResponse::Known { gold, .. } => {
                if let NpcDialogState::Open { page, .. } = &mut *state {
                    *page = DialogPage::Reward(gold);
                }
            }
            JobRewardResponse::Refused { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_go_by_the_job_and_its_alias() {
        assert_eq!(guild_of(&[1, 2, 0x0F]), None);
        let guild = guild_of(&[1, 0x15]).unwrap();
        assert_eq!(guild, Job::Thief);
        assert_eq!(JobLine::of(guild, None), []);

        let always = vec![
            JobLine::Earnings(guild),
            JobLine::Ranking(guild),
            JobLine::FormerJobs,
        ];
        let leave = JobLine::Leave(guild);
        let reward = JobLine::Reward(JOB_REWARD_ASK);
        for (job, alias, first) in [
            (0, "", vec![JobLine::Join(guild)]),
            (2, "", vec![leave, JobLine::TakeAlias(guild), reward]),
            (2, "Fox", vec![leave, JobLine::ChangeAlias(guild), reward]),
            (3, "Fox", vec![]),
        ] {
            let own = JobInfo {
                job_name: alias.to_string(),
                job_type: job,
                job_level: 1,
                job_exp: 0,
                job_contribution: 0,
                job_reward: 0,
            };
            let lines = [first, always.clone()].concat();
            assert_eq!(JobLine::of(guild, Some(&own)), lines, "{job} {alias}");
        }
    }

    #[test]
    fn the_talk_is_over_once_the_guild_has_paid() {
        let mut app = App::new();
        app.add_message::<JobRewardResponse>()
            .add_systems(Update, on_reward);
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        let talk = |page| NpcDialogState::Open {
            npc,
            page,
            offers: Vec::new(),
        };
        app.insert_resource(talk(DialogPage::Options));
        for (kind, after) in [
            (JOB_REWARD_ASK, talk(DialogPage::Reward(9))),
            (JOB_REWARD_TAKE, NpcDialogState::Closed),
        ] {
            let paid = JobRewardResponse::Known { kind, gold: 9 };
            app.world_mut().write_message(paid);
            app.update();
            assert_eq!(*app.world().resource::<NpcDialogState>(), after);
        }
    }

    #[test]
    fn a_question_has_a_line_for_each_of_its_text() {
        let Question::Job { lines, .. } = ask(JobAction::Leave { npc: 7 }, LEAVE.1) else {
            panic!("no question about a job");
        };
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "Leave job league?");
    }
}
