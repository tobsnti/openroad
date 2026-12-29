//! The missions that all players of the server work on together (0x34F2), such as to hunt snowmen
//! while it is winter.
//!
//! A line says when one begins, what is given for it when it is done, and when it ends. The one
//! that the server names for it has a window, which counts along. More experience for a time has
//! a sign on the board of the magic states [F OpenVSRO, e404152d5:
//! CNetProcessThird::OnServerEventMission].

mod window;

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;

use packets::agent::prelude::{
    MissionGoal, MissionReward, MissionStand, MissionStands, MissionWhom, Running, ServerMission,
};

use crate::plugins::audio_events::{spawn_sound, Channel, Sound};
use crate::plugins::error_text::Shown;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

const BEGINS: Row = Row(Shown::Both, "UIIT_MSG_SERVER_EVENT_START", "%s begins.");
const ENDS: Row = Row(Shown::Both, "UIIT_MSG_SERVER_EVENT_END", "%s ends.");
/// The mission, minutes, and what there is more of.
const DONE: Row = Row(
    Shown::Both,
    "UIIT_MSG_SERVER_EVENT_CLEAR",
    "%s is done. For %d minutes there is more: %s%%.",
);
/// The same, for one player alone, whose name comes first.
const DONE_BY: Row = Row(
    Shown::Both,
    "UIIT_MSG_SERVER_EVENT_WINER",
    "%s has done %s. For %d minutes there is more: %s%%.",
);
/// The mission, and the monster that comes for it.
const BROUGHT: Row = Row(
    Shown::Both,
    "UIIT_MSG_SERVER_EVENT_CLEAR_RECALL",
    "%s is done. %s comes.",
);

const DONE_SOUND: &str = "data://prim/snd/eu_mob/event_completion.wav";
const BROUGHT_SOUND: &str = "data://prim/snd/eu_mob/event_becoming.wav";

#[derive(Default)]
pub struct MissionsPlugin;

impl Plugin for MissionsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Missions>()
            .add_systems(OnEnter(SceneState::GameWorld), window::load)
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(Missions::default());
            })
            .add_systems(
                Update,
                (hear, window::open, window::count_along, window::set_mark)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

/// What the server says of its missions.
#[derive(Resource, Default)]
pub struct Missions {
    /// The one of the window.
    counted: Option<Counted>,
    /// The player has closed the window.
    closed: bool,
    /// By the numbers that the server gives them.
    rewards: BTreeMap<u32, MoreExp>,
}

struct Counted {
    mission: u32,
    count: u32,
    goal: u32,
}

/// More experience for a time.
#[derive(Debug, PartialEq)]
pub struct MoreExp {
    pub mission: u32,
    /// 0.5 for half as much again.
    exp: f32,
    skill_exp: f32,
    lasts: Duration,
    /// By the time of the app.
    ends: Duration,
}

impl Missions {
    fn show(&mut self, mission: u32, count: u32, goal: u32) {
        if self.counted.is_none() {
            self.closed = false;
        }
        self.counted = Some(Counted {
            mission,
            count,
            goal,
        });
    }

    fn count(&mut self, mission: u32, count: u32) {
        if let Some(counted) = self.counted.as_mut().filter(|it| it.mission == mission) {
            counted.count = count;
        }
    }

    pub fn reward(&self, number: u32) -> Option<&MoreExp> {
        self.rewards.get(&number)
    }

    /// The numbers of the rewards that run at `now`.
    pub fn running(&self, now: Duration) -> impl Iterator<Item = u32> + '_ {
        let rewards = self.rewards.iter();
        let running = rewards.filter(move |(_, reward)| !reward.left(now).is_zero());
        running.map(|(number, _)| *number)
    }
}

impl MoreExp {
    pub fn left(&self, now: Duration) -> Duration {
        self.ends.saturating_sub(now)
    }

    /// What part of its time is left: 1 when it begins, 0 at its end.
    pub fn part_left(&self, now: Duration) -> f32 {
        let whole = self.lasts.max(Duration::from_millis(1));
        self.left(now).div_duration_f32(whole).min(1.0)
    }

    /// What there is more of, and how many percent, in the words that `text` has for a key.
    pub fn words<'a>(&self, text: impl Fn(&'static str, &'static str) -> &'a str) -> Vec<String> {
        let more = [
            ("UIIT_STT_JOBEXP", "Experience", self.exp),
            ("PARAM_SEXP", "Skill Experience Point", self.skill_exp),
        ];
        let more = more.into_iter().filter(|(.., part)| *part > 0.0);
        let words = more.map(|(key, english, part)| {
            let percent = 100.0 * part;
            format!("{} {percent:.0}", text(key, english))
        });
        words.collect()
    }
}

/// The key of the name of `mission`.
pub fn name_key(mission: u32) -> String {
    format!("SN_SERVER_EVENT_MISSION_{mission}")
}

/// 0x34F2.
fn hear(
    mut reader: MessageReader<ServerMission>,
    (time, tables): (Res<Time>, Res<Tables>),
    (options, asset_server): (Res<GameOptions>, Res<AssetServer>),
    mut missions: ResMut<Missions>,
    mut teller: NewsTeller,
    mut commands: Commands,
) {
    let now = time.elapsed();
    let name = |mission: u32| {
        let name = tables.ui_strings.get_or(&name_key(mission), "Mission");
        name.to_string()
    };
    let mut play = |sound: &'static str| {
        let sound = Sound::new(asset_server.load(sound), Channel::Effect);
        spawn_sound(&mut commands, &options.audio, sound);
    };
    for news in reader.read() {
        match news {
            ServerMission::Begins { mission, goal, .. } => {
                if let Some(goal) = goal {
                    missions.show(*mission, 0, *goal);
                }
                teller.tell(News(BEGINS, vec![name(*mission)]));
            }
            ServerMission::Ends { mission } => {
                missions.counted.take_if(|it| it.mission == *mission);
                teller.tell(News(ENDS, vec![name(*mission)]));
            }
            ServerMission::Stands { stands } => match stands {
                MissionStands::Counts { missions: all } => {
                    for one in all {
                        missions.count(one.mission, one.count);
                    }
                }
                MissionStands::Goals { missions: all } => {
                    for one in all {
                        missions.show(one.mission, one.count, one.goal);
                    }
                }
            },
            ServerMission::Anew { mission, goal } => match goal {
                MissionGoal::Same => missions.count(*mission, 0),
                MissionGoal::Goal { goal } => missions.show(*mission, 0, *goal),
            },
            ServerMission::Done {
                mission,
                whom,
                stand,
                reward,
                what,
            } => {
                let mission = *mission;
                match *stand {
                    MissionStand::Same => {}
                    MissionStand::Count { count } => missions.count(mission, count),
                    MissionStand::Goal { count, goal } => missions.show(mission, count, goal),
                }
                match *what {
                    MissionReward::Exp {
                        seconds,
                        exp,
                        skill_exp,
                    } => {
                        let lasts = Duration::from_secs(seconds.into());
                        let more = MoreExp {
                            mission,
                            exp,
                            skill_exp,
                            lasts,
                            ends: now + lasts,
                        };
                        let of_what = more.words(|key, english| teller.text(key, english));
                        let minutes = (seconds / 60).to_string();
                        let mut values = vec![name(mission), minutes, of_what.join(" ")];
                        let row = match whom {
                            MissionWhom::All => DONE,
                            MissionWhom::One { name } => {
                                values.insert(0, name.clone());
                                DONE_BY
                            }
                        };
                        missions.rewards.insert(*reward, more);
                        teller.tell(News(row, values));
                        play(DONE_SOUND);
                    }
                    // our server gives none
                    MissionReward::Skill { .. } => {}
                    MissionReward::Monster { ref_id } => {
                        let row = tables.character_data.get(&(ref_id as i32));
                        let monster = row.and_then(|row| tables.text_names.name(row.name_key()?));
                        let monster = monster.unwrap_or("A monster").to_string();
                        teller.tell(News(BROUGHT, vec![name(mission), monster]));
                        play(BROUGHT_SOUND);
                    }
                }
            }
            ServerMission::Rewards { rewards } => {
                for running in rewards {
                    if let Running::Exp {
                        seconds,
                        exp,
                        skill_exp,
                        left,
                    } = running.what
                    {
                        let more = MoreExp {
                            mission: running.mission,
                            exp,
                            skill_exp,
                            lasts: Duration::from_secs(seconds.into()),
                            ends: now + Duration::from_secs(left.into()),
                        };
                        missions.rewards.insert(running.reward, more);
                    }
                }
            }
            ServerMission::RewardEnds { reward, .. } => {
                missions.rewards.remove(reward);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::window_smoke::hud_app;

    const HUNT: u32 = 30002;

    /// Through the whole HUD, without the texts of the player's own files.
    #[test]
    fn a_line_tells_how_a_mission_goes() {
        let mut app = hud_app();
        let done = |whom, what| ServerMission::Done {
            mission: HUNT,
            whom,
            stand: MissionStand::Same,
            reward: HUNT,
            what,
        };
        let more = MissionReward::Exp {
            seconds: 1800,
            exp: 0.5,
            skill_exp: 0.25,
        };
        let knight = MissionReward::Monster { ref_id: 28812 };
        let devi = MissionWhom::One {
            name: String::from("Devi"),
        };
        let begins = ServerMission::Begins {
            mission: HUNT,
            shown: 0,
            goal: None,
        };
        for (news, line) in [
            (begins, "Mission begins."),
            (
                done(MissionWhom::All, more),
                "Mission is done. For 30 minutes there is more: \
                 Experience 50 Skill Experience Point 25%.",
            ),
            (
                done(devi, more),
                "Devi has done Mission. For 30 minutes there is more: \
                 Experience 50 Skill Experience Point 25%.",
            ),
            (
                done(MissionWhom::All, knight),
                "Mission is done. A monster comes.",
            ),
            (ServerMission::Ends { mission: HUNT }, "Mission ends."),
        ] {
            let seen = app.world().resource::<SystemMessageLog>().pushed();
            app.world_mut().write_message(news);
            app.update();
            let log = app.world().resource::<SystemMessageLog>();
            let lines = log.after(seen).map(|line| line.text.as_str());
            assert_eq!(lines.collect::<Vec<_>>(), [line]);
        }
    }

    #[test]
    fn a_reward_runs_out() {
        let [now, left] = [100, 600].map(Duration::from_secs);
        let more = MoreExp {
            mission: HUNT,
            exp: 0.5,
            skill_exp: 0.0,
            lasts: 4 * left,
            ends: now + left,
        };
        assert_eq!(more.words(|_, english| english), ["Experience 50"]);
        assert_eq!(more.part_left(now), 0.25);
        let missions = Missions {
            rewards: [(7, more)].into(),
            ..default()
        };
        assert_eq!(missions.running(now).collect::<Vec<_>>(), [7]);
        assert_eq!(missions.running(now + left).count(), 0);
    }
}
