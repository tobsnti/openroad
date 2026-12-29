//! 0x34F2: the missions that all players of a server work on together, as in the winter event.
//!
//! Each counts something, and when it has its goal all get its reward. The original client has a
//! window for one of them, with a gauge. The layout is that of its handler and of what the game
//! server sends `[F OpenVSRO, e404152d5: CNetProcessThird::OnServerEventMission,
//! CServerEvent_Middleman]`. No capture has it.

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// `SN_SERVER_EVENT_MISSION_<mission>` is the name of a mission.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ServerMission {
    #[sro_packet(value = 1)]
    Done {
        mission: u32,
        whom: MissionWhom,
        stand: MissionStand,
        /// The number of the reward, by which [`ServerMission::RewardEnds`] names it.
        reward: u32,
        what: MissionReward,
    },
    #[sro_packet(value = 2)]
    Stands { stands: MissionStands },
    /// It begins anew.
    #[sro_packet(value = 3)]
    Anew { mission: u32, goal: MissionGoal },
    #[sro_packet(value = 5)]
    Begins {
        mission: u32,
        /// 1 for the window, 0 for the line in the chat alone.
        shown: u8,
        #[sro_packet(when = "shown != 0")]
        goal: Option<u32>,
    },
    #[sro_packet(value = 6)]
    Ends { mission: u32 },
    /// What still runs, for who comes into the game.
    #[sro_packet(value = 7)]
    Rewards {
        #[sro_packet(size = 4, max = none, reason = "s2c: only the server builds it")]
        rewards: Vec<RunningReward>,
    },
    #[sro_packet(value = 8)]
    RewardEnds { mission: u32, reward: u32 },
}

/// Who has the reward.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum MissionWhom {
    #[sro_packet(value = 1)]
    All,
    #[sro_packet(value = 2)]
    One { name: String },
}

/// What the window has to show.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub enum MissionStand {
    /// What it shows already.
    #[sro_packet(value = 0)]
    Same,
    #[sro_packet(value = 1)]
    Count { count: u32 },
    #[sro_packet(value = 3)]
    Goal { count: u32, goal: u32 },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub enum MissionReward {
    /// So much more EXP and SP-EXP, 1.0 for twice as much.
    #[sro_packet(value = 1)]
    Exp {
        seconds: u32,
        exp: f32,
        skill_exp: f32,
    },
    #[sro_packet(value = 2)]
    Skill { ref_id: u32 },
    #[sro_packet(value = 3)]
    Monster { ref_id: u32 },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum MissionStands {
    #[sro_packet(value = 1)]
    Counts {
        #[sro_packet(size = 4, max = none, reason = "s2c: only the server builds it")]
        missions: Vec<MissionCount>,
    },
    #[sro_packet(value = 3)]
    Goals {
        #[sro_packet(size = 4, max = none, reason = "s2c: only the server builds it")]
        missions: Vec<MissionOfGoal>,
    },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct MissionCount {
    pub mission: u32,
    pub count: u32,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct MissionOfGoal {
    pub mission: u32,
    pub count: u32,
    pub goal: u32,
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub enum MissionGoal {
    #[sro_packet(value = 0)]
    Same,
    #[sro_packet(value = 2)]
    Goal { goal: u32 },
}

#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct RunningReward {
    pub mission: u32,
    pub reward: u32,
    pub what: Running,
}

/// Of the other rewards the original tells nothing here.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub enum Running {
    #[sro_packet(value = 1)]
    Exp {
        seconds: u32,
        exp: f32,
        skill_exp: f32,
        /// How many of the `seconds` are left.
        left: u32,
    },
    #[sro_packet(value = 2)]
    Skill,
    #[sro_packet(value = 3)]
    Monster,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::both_ways;

    /// Witness: [F OpenVSRO, e404152d5] alone.
    #[test]
    fn a_mission_is_done_and_how_far_it_is() {
        let done = ServerMission::Done {
            mission: 30002,
            whom: MissionWhom::All,
            stand: MissionStand::Goal { count: 0, goal: 20 },
            reward: 7,
            what: MissionReward::Exp {
                seconds: 1800,
                exp: 0.5,
                skill_exp: 1.0,
            },
        };
        both_ways(
            done,
            &[
                1, 0x32, 0x75, 0, 0, 1, 3, 0, 0, 0, 0, 20, 0, 0, 0, 7, 0, 0, 0, 1, 0x08, 0x07, 0,
                0, 0, 0, 0, 0x3F, 0, 0, 0x80, 0x3F,
            ],
        );
        let missions = vec![MissionOfGoal {
            mission: 30002,
            count: 4,
            goal: 20,
        }];
        both_ways(
            ServerMission::Stands {
                stands: MissionStands::Goals { missions },
            },
            &[2, 3, 1, 0, 0, 0, 0x32, 0x75, 0, 0, 4, 0, 0, 0, 20, 0, 0, 0],
        );
    }

    /// Witness: [F OpenVSRO, e404152d5] alone.
    #[test]
    fn a_mission_begins_with_and_without_the_window() {
        let begins = |shown, goal| ServerMission::Begins {
            mission: 30001,
            shown,
            goal,
        };
        both_ways(begins(1, Some(10)), &[5, 0x31, 0x75, 0, 0, 1, 10, 0, 0, 0]);
        both_ways(begins(0, None), &[5, 0x31, 0x75, 0, 0, 0]);
    }
}
