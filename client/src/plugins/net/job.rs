//! The job of the player: what it wants of the master of a job guild, and what the
//! server's answers make of it. The boxes that ask are in `hud::npc_dialog`.
//!
//! As the original client does it [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use packets::agent::character_data::JobInfo;
use packets::agent::job::{
    Job, JobAliasRequest, JobAliasResponse, JobHistoryRequest, JobHistoryResponse, JobJoinRequest,
    JobJoinResponse, JobLeaveRequest, JobLeaveResponse, JobRankingRequest, JobRankingResponse,
    JOB_ALIAS_CHECK, JOB_ALIAS_TAKE, JOB_RANKING_LEVEL,
};

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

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
    /// 0x70E4.
    AskRanking { npc: u32, job: Job },
    /// 0x70E6.
    AskFormerJobs { npc: u32 },
}

const JOINED: (&str, &str) = ("UIIT_MSG_JOBGUILD_JOIN_COMPELET", "Joined the job league.");
const LEFT: (&str, &str) = ("UIIT_MSG_JOBGUILD_WITHD_COMPELET", "Left the job league.");
const FIRST_ALIAS: (&str, &str) = ("UIIT_MSG_ALIAS_CREATE_COMPLETE", "Alias has been created.");
const NEW_ALIAS: (&str, &str) = ("UIIT_MSG_ALIAS_MODIFY_COMPLETE", "Alias has been changed.");

pub struct JobPlugin;

impl Plugin for JobPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<JobAction>()
            .add_message::<Refusal>()
            .add_systems(Update, (send_actions, on_answers));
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
            JobAction::AskRanking { npc, job } => out.send(JobRankingRequest {
                npc_unique_id: npc,
                job: job as u8,
                kind: JOB_RANKING_LEVEL,
            }),
            JobAction::AskFormerJobs { npc } => out.send(JobHistoryRequest { npc_unique_id: npc }),
        };
    }
}

/// The answers change what the client knows of the player's job, and the player reads
/// what became of it. That an alias is free, who the best of a job are, and what the
/// player was before, the boxes read themselves.
///
/// The message log and the texts are the HUD's, without which this plugin runs too.
#[allow(clippy::too_many_arguments)]
fn on_answers(
    mut joins: MessageReader<JobJoinResponse>,
    mut leaves: MessageReader<JobLeaveResponse>,
    mut aliases: MessageReader<JobAliasResponse>,
    mut histories: MessageReader<JobHistoryResponse>,
    mut rankings: MessageReader<JobRankingResponse>,
    mut player: Query<&mut CharacterInfo, With<Player>>,
    tables: Option<Res<Tables>>,
    mut log: Option<ResMut<SystemMessageLog>>,
    mut refusals: MessageWriter<Refusal>,
) {
    let mut say = |(key, english): (&'static str, &'static str)| {
        let strings = tables.as_ref().map(|tables| &tables.ui_strings);
        let text = strings.map_or(english, |strings| strings.get_or(key, english));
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
                say(JOINED);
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
                }
                say(LEFT);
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
                say(done);
            }
            JobAliasResponse::Granted { .. } => {}
            JobAliasResponse::Refused { code, .. } => {
                refusals.write(Refusal::Job(*code));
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

fn own_job<'a>(player: &'a mut Query<&mut CharacterInfo, With<Player>>) -> Option<&'a mut JobInfo> {
    player.single_mut().ok()?.into_inner().job.as_mut()
}

#[cfg(test)]
mod tests {
    use packets::agent::job::job_error;

    use super::*;
    use crate::plugins::error_text::refusals_told;

    #[test]
    fn the_answers_change_the_job_and_the_player_reads_so() {
        let mut app = App::new();
        app.add_plugins(JobPlugin)
            .init_resource::<Tables>()
            .init_resource::<SystemMessageLog>()
            .add_message::<JobJoinResponse>()
            .add_message::<JobLeaveResponse>()
            .add_message::<JobAliasResponse>()
            .add_message::<JobRankingResponse>()
            .add_message::<JobHistoryResponse>();
        let job = JobInfo {
            job_name: String::new(),
            job_type: 0,
            job_level: 0,
            job_exp: 0,
            job_contribution: 0,
            job_reward: 0,
        };
        let info = CharacterInfo {
            job: Some(job),
            ..default()
        };
        let player = app.world_mut().spawn((Player, info)).id();
        let after = |app: &mut App| {
            app.update();
            let info = app.world().get::<CharacterInfo>(player).unwrap();
            let job = info.job.clone().unwrap();
            let log = app.world().resource::<SystemMessageLog>();
            let told = log.iter().last().unwrap().text.clone();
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
        let code = job_error::IN_SUIT;
        app.world_mut()
            .write_message(JobLeaveResponse::Refused { code });
        assert_eq!(after(&mut app), expected(2, 3, 7, "Wolf", NEW_ALIAS.1));
        assert_eq!(refusals_told(&mut app), [Refusal::Job(code)]);
        app.world_mut().write_message(JobLeaveResponse::Left);
        assert_eq!(after(&mut app), expected(0, 0, 0, "", LEFT.1));
    }
}
