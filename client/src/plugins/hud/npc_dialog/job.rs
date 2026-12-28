//! What the player can do about its job at the master of a job guild.
//!
//! The master's menu has lines for it, by the job the player has. Whether to join or to leave is
//! asked in the box of `hud::petition` before the request goes out. An alias has a box of its own
//! ([`super::job_alias`]), and so have the former jobs ([`super::former_jobs`])
//! [F OpenVSRO, e404152d5].
//!
//! The best of the guild's members stand in two windows ([`super::ranking`]). The original's menu
//! has the rewards of thieves and hunters, too. They are not here yet.

use bevy::prelude::*;
use packets::agent::character_data::JobInfo;
use packets::agent::job::{Job, JOB_RANKING_EARNINGS, JOB_RANKING_LEVEL};

use super::job_alias::open_alias_box;
use super::model::NpcDialogState;
use crate::plugins::hud::modal_dialog::BoxBuilder;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::job::JobAction;
use crate::plugins::player::Player;
use crate::plugins::textdata::plain_text;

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
            // the thieves have the line of the hunters
            JobLine::Earnings(_) => {
                return line("HUNTERMENU_CONTRIBUTERANK", "Ranking - weekly contribution")
            }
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

/// The question whether to do `action`, with a line for each of the `text`.
pub fn ask(action: JobAction, text: &str) -> Question {
    let lines = plain_text(text).lines().map(str::to_string).collect();
    Question::Job { action, lines }
}

/// A picked line asks whether to do it, for the alias, or the master about the best of the guild
/// or the former jobs.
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
        for (job, alias, first) in [
            (0, "", vec![JobLine::Join(guild)]),
            (2, "", vec![leave, JobLine::TakeAlias(guild)]),
            (2, "Fox", vec![leave, JobLine::ChangeAlias(guild)]),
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
    fn a_question_has_a_line_for_each_of_its_text() {
        let Question::Job { lines, .. } = ask(JobAction::Leave { npc: 7 }, LEAVE.1) else {
            panic!("no question about a job");
        };
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "Leave job league?");
    }
}
