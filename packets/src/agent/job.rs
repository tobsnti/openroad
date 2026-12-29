//! The guilds of the traders, the thieves and the hunters. A character joins one
//! at its master and leaves it there, and takes an alias, the name others read
//! while it wears the suit of its job.
//!
//! The requests are as the original client builds them and the original server
//! reads them, and the answers as that server writes them and the client reads
//! them `[F OpenVSRO, e404152d5]`. Captured are three refusals alone, each within
//! 51 ms of its request (`packet_dump/admin6`): 0x70E6 `00000000` and `57010000`
//! and 0x70E2 `00000000`, all answered with `020300`. 343 (`57010000`) was the
//! unique id of a soldier, who is no master.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// The job of a character, by its byte on the wire. There, 0 is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Trader = 1,
    Thief = 2,
    Hunter = 3,
}

impl Job {
    /// In the order of their bytes.
    pub const ALL: [Self; 3] = [Self::Trader, Self::Thief, Self::Hunter];

    pub fn from_wire(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|job| *job as u8 == byte)
    }
}

/// Why a request to a master is refused, named after the text the original client
/// shows. For [`OTHER_GUILD`](job_error::OTHER_GUILD) and
/// [`NO_JOB`](job_error::NO_JOB) it has none.
pub mod job_error {
    /// The NPC is not near.
    pub const NOT_NEAR: u16 = 3;
    pub const NOT_ENOUGH_GOLD: u16 = 0x4807;
    /// The NPC is no master of the guild.
    pub const OTHER_GUILD: u16 = 0x480F;
    pub const LEVEL_TOO_LOW: u16 = 0x4819;
    /// The character is in a guild already.
    pub const HAS_JOB: u16 = 0x4820;
    /// The character wears the suit of its job.
    pub const IN_SUIT: u16 = 0x4822;
    /// The alias breaks the rules for a name.
    pub const NO_ALIAS: u16 = 0x4823;
    /// The character left a guild less than a week ago.
    pub const LEFT_LATELY: u16 = 0x4824;
    /// Another character has this alias.
    pub const ALIAS_TAKEN: u16 = 0x4825;
    /// A character has the alias as its name `[I]`: the client shows the text of
    /// [`ALIAS_TAKEN`] for it.
    pub const NAME_TAKEN: u16 = 0x4826;
    /// The character has no job, or there is no such job.
    pub const NO_JOB: u16 = 0x4828;
    /// The character has left no guild yet.
    pub const NO_FORMER_JOB: u16 = 0x4829;
    /// The guild owes the character nothing.
    pub const NO_REWARD: u16 = 0x482A;
}

/// 0x70E1 — client → server: the player joins the guild of `job`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobJoinRequest {
    pub npc_unique_id: u32,
    pub job: u8,
}

/// 0xB0E1 — server → client.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobJoinResponse {
    /// The player has `job` now, with the level and the experience it had when it
    /// left this job the last time.
    #[sro_packet(value = 1)]
    Joined { job: u8, level: u8, experience: u32 },
    /// The request is refused ([`job_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// 0x70E2 — client → server: the player leaves its guild.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobLeaveRequest {
    pub npc_unique_id: u32,
}

/// 0xB0E2 — server → client.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobLeaveResponse {
    /// The player has neither a job nor an alias now.
    #[sro_packet(value = 1)]
    Left,
    /// The request is refused ([`job_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// The `kind` of a [`JobAliasRequest`] that asks whether the player may have the
/// alias.
pub const JOB_ALIAS_CHECK: u8 = 0;
/// The `kind` of a [`JobAliasRequest`] that takes it.
pub const JOB_ALIAS_TAKE: u8 = 1;

/// 0x70E3 — client → server: the player asks for an alias, or takes it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobAliasRequest {
    pub npc_unique_id: u32,
    pub kind: u8,
    pub alias: String,
}

/// 0xB0E3 — server → client. Both answers repeat the request.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobAliasResponse {
    /// The player may have the alias, or has it now.
    #[sro_packet(value = 1)]
    Granted { kind: u8, alias: String },
    /// The request is refused ([`job_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16, kind: u8, alias: String },
}

/// 0x70E6 — client → server: the player asks how far it came in the jobs it had.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobHistoryRequest {
    pub npc_unique_id: u32,
}

/// 0xB0E6 — server → client.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobHistoryResponse {
    /// The order of the three follows from that of the window the original client
    /// shows them in `[I]`.
    #[sro_packet(value = 1)]
    Known {
        trader: JobProgress,
        thief: JobProgress,
        hunter: JobProgress,
    },
    /// The request is refused ([`job_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16 },
}

/// How far a character came in one job; 0 and 0 in one it never had.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, Default, PartialEq)]
pub struct JobProgress {
    pub level: u8,
    pub experience: u32,
}

/// 0x30E6 — server → client: how far the player came in its job, each time that changed.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobProgressUpdate {
    pub job: u8,
    pub progress: JobProgress,
}

/// 0x30E8 — server → client: how much the goods on the player's transport count, each time
/// that changed: 0 without any, and up to 5, the stars the original client shows for them.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct TradeStageUpdate {
    pub stage: u8,
}

/// 0x34D5 — server → client, to a trader alone: whether its trade is a safe one, in which no
/// thief may attack it. It comes too as the player enters the game: to a trader 92 times of
/// 93, and none of 88 times to who has no job [V capture, peer vSRO].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum SafeTradeUpdate {
    /// [`safe_trade::NONE`] or [`safe_trade::NO_MORE_TODAY`].
    #[sro_packet(value = 0)]
    Off { why: u8 },
    /// [`safe_trade::BEGINS`] or [`safe_trade::GOES_ON`]: the player's `count`th safe trade
    /// of the `most` it may have on a day.
    #[sro_packet(value = 1)]
    On { why: u8, count: u8, most: u8 },
}

/// Why a [`SafeTradeUpdate`] comes.
pub mod safe_trade {
    /// There is none, or it is over.
    pub const NONE: u8 = 0x40;
    /// The player had as many today as it may have.
    pub const NO_MORE_TODAY: u8 = 0x41;
    pub const BEGINS: u8 = 0x50;
    /// The player enters the game in it.
    pub const GOES_ON: u8 = 0x51;
}

/// 0x320C — server → client: for how many seconds something stays barred to the player. It
/// comes as that begins, and again as the player enters the game in it [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum WaitUpdate {
    /// What a penalty keeps it from, by the kind of penalty.
    #[sro_packet(value = 2)]
    Penalty { kind: u8, seconds: u32 },
    /// It buys no more bargain goods, for the talk in which it bought some is over.
    #[sro_packet(value = 7)]
    BargainGoods { seconds: u32 },
    /// It enters none of the worlds of a group, by the group.
    #[sro_packet(value = 12)]
    WorldGroup { group: u32, seconds: u32 },
}

/// Lists the best of a job by how far they came in it…
pub const JOB_RANKING_LEVEL: u8 = 0;
/// … or by what they earned in the last week [V PK2, `UIIT_STT_JOBGUILD_CONTRIBUTERANK`].
pub const JOB_RANKING_EARNINGS: u8 = 1;

/// 0x70E4 — client → server: the player asks at a master who the best of a job are.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobRankingRequest {
    pub npc_unique_id: u32,
    pub job: u8,
    /// [`JOB_RANKING_LEVEL`] or [`JOB_RANKING_EARNINGS`].
    pub kind: u8,
}

/// 0xB0E4 — server → client. The original client opens the window of the list on it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobRankingResponse {
    #[sro_packet(value = 1)]
    Known { job: u8, ranking: JobRanking },
    /// The request is refused ([`job_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16, job: u8, kind: u8 },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobRanking {
    #[sro_packet(value = 0)]
    Level {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        rows: Vec<JobLevelRow>,
    },
    #[sro_packet(value = 1)]
    Earnings {
        #[sro_packet(max = none, reason = "s2c: only the server builds it")]
        rows: Vec<JobEarningsRow>,
    },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobLevelRow {
    pub rank: u8,
    pub alias: String,
    pub progress: JobProgress,
    /// 0 Chinese, 1 European: the title of a level is another one there.
    pub origin: u8,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobEarningsRow {
    pub rank: u8,
    pub alias: String,
    pub level: u8,
    pub earnings: u32,
}

/// Asks for the reward of a thief or a hunter…
pub const JOB_REWARD_ASK: u8 = 0;
/// … and takes it.
pub const JOB_REWARD_TAKE: u8 = 1;

/// 0x70E5 — client → server.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct JobRewardRequest {
    pub npc_unique_id: u32,
    /// [`JOB_REWARD_ASK`] or [`JOB_REWARD_TAKE`].
    pub kind: u8,
}

/// 0xB0E5 — server → client.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum JobRewardResponse {
    #[sro_packet(value = 1)]
    Known { kind: u8, gold: u32 },
    /// The request is refused ([`job_error`]).
    #[sro_packet(value = 2)]
    Refused { code: u16, kind: u8 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    const NPC: u32 = 343;

    /// The two requests of 0x70E6 and that of 0x70E2, and their answers, as they
    /// were captured (`packet_dump/admin6`).
    #[test]
    fn the_captured_refusals_are_read_and_written() {
        let code = job_error::NOT_NEAR;
        both_ways(JobHistoryRequest { npc_unique_id: 0 }, &[0; 4]);
        both_ways(JobHistoryRequest { npc_unique_id: NPC }, &[0x57, 1, 0, 0]);
        both_ways(JobHistoryResponse::Refused { code }, &[2, 3, 0]);
        both_ways(JobLeaveRequest { npc_unique_id: 0 }, &[0; 4]);
        both_ways(JobLeaveResponse::Refused { code }, &[2, 3, 0]);
    }

    /// Witness: all 92 captured frames for the first `[V capture, peer vSRO]`, OpenVSRO alone
    /// for the second `[F OpenVSRO, e404152d5]`.
    #[test]
    fn a_safe_trade_says_how_many_there_were() {
        let why = safe_trade::NONE;
        both_ways(SafeTradeUpdate::Off { why }, &[0, 0x40]);
        let begins = SafeTradeUpdate::On {
            why: safe_trade::BEGINS,
            count: 2,
            most: 8,
        };
        both_ways(begins, &[1, 0x50, 2, 8]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn what_stays_barred_says_for_how_long() {
        let seconds = 600;
        both_ways(WaitUpdate::BargainGoods { seconds }, &[7, 0x58, 2, 0, 0]);
        let penalty = WaitUpdate::Penalty { kind: 3, seconds };
        both_ways(penalty, &[2, 3, 0x58, 2, 0, 0]);
        let world = WaitUpdate::WorldGroup { group: 5, seconds };
        both_ways(world, &[12, 5, 0, 0, 0, 0x58, 2, 0, 0]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_job_is_joined_and_left() {
        let (job, code) = (Job::Thief as u8, job_error::HAS_JOB);
        let join = JobJoinRequest {
            npc_unique_id: NPC,
            job,
        };
        both_ways(join, &[0x57, 1, 0, 0, 2]);
        let joined = JobJoinResponse::Joined {
            job,
            level: 3,
            experience: 258,
        };
        both_ways(joined, &[1, 2, 3, 2, 1, 0, 0]);
        both_ways(JobJoinResponse::Refused { code }, &[2, 0x20, 0x48]);
        both_ways(JobLeaveResponse::Left, &[1]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn an_alias_is_asked_for_and_granted() {
        let (kind, alias) = (JOB_ALIAS_TAKE, String::from("Fox"));
        let request = JobAliasRequest {
            npc_unique_id: NPC,
            kind,
            alias: alias.clone(),
        };
        both_ways(request, b"\x57\x01\0\0\x01\x03\0Fox");
        let granted = JobAliasResponse::Granted {
            kind,
            alias: alias.clone(),
        };
        both_ways(granted, b"\x01\x01\x03\0Fox");
        let refused = JobAliasResponse::Refused {
            code: job_error::ALIAS_TAKEN,
            kind,
            alias,
        };
        both_ways(refused, b"\x02\x25\x48\x01\x03\0Fox");
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_ranking_has_a_row_for_each_of_the_best() {
        let (npc_unique_id, job) = (NPC, Job::Thief as u8);
        let kind = JOB_RANKING_EARNINGS;
        let asked = JobRankingRequest {
            npc_unique_id,
            job,
            kind,
        };
        both_ways(asked, &[0x57, 1, 0, 0, 2, 1]);
        let alias = || String::from("Fox");
        let (rank, level) = (1, 3);
        let progress = JobProgress {
            level,
            experience: 48,
        };
        let row = JobLevelRow {
            rank,
            alias: alias(),
            progress,
            origin: 1,
        };
        let ranking = JobRanking::Level { rows: vec![row] };
        let known = JobRankingResponse::Known { job, ranking };
        both_ways(known, b"\x01\x02\0\x01\x01\x03\0Fox\x03\x30\0\0\0\x01");
        let row = JobEarningsRow {
            rank,
            alias: alias(),
            level,
            earnings: 0x0102,
        };
        let ranking = JobRanking::Earnings { rows: vec![row] };
        let known = JobRankingResponse::Known { job, ranking };
        both_ways(known, b"\x01\x02\x01\x01\x01\x03\0Fox\x03\x02\x01\0\0");
        let code = job_error::NOT_NEAR;
        both_ways(
            JobRankingResponse::Refused { code, job, kind },
            &[2, 3, 0, 2, 1],
        );
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_reward_is_asked_for_and_taken() {
        let (npc_unique_id, kind) = (NPC, JOB_REWARD_TAKE);
        let asked = JobRewardRequest {
            npc_unique_id,
            kind,
        };
        both_ways(asked, &[0x57, 1, 0, 0, 1]);
        both_ways(
            JobRewardResponse::Known { kind, gold: 0x0102 },
            &[1, 1, 2, 1, 0, 0],
        );
        let code = job_error::NOT_NEAR;
        both_ways(JobRewardResponse::Refused { code, kind }, &[2, 3, 0, 1]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_history_has_a_level_and_the_experience_of_each_job() {
        let [trader, thief, hunter] = [1, 2, 3].map(|level| JobProgress {
            level,
            experience: 16 * u32::from(level),
        });
        let known = JobHistoryResponse::Known {
            trader,
            thief,
            hunter,
        };
        both_ways(known, &[1, 1, 16, 0, 0, 0, 2, 32, 0, 0, 0, 3, 48, 0, 0, 0]);
        let (job, progress) = (Job::Thief as u8, thief);
        both_ways(JobProgressUpdate { job, progress }, &[2, 2, 32, 0, 0, 0]);
        both_ways(TradeStageUpdate { stage: 3 }, &[3]);
        let byte = |byte| Job::from_wire(byte).map(|job| job as u8);
        assert_eq!(
            [0, 1, 2, 3, 4].map(byte),
            [None, Some(1), Some(2), Some(3), None]
        );
    }
}
