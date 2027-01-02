//! The clock of a quest with a time limit.
//!
//! Idea: the server names the time left once, and again only when it changes. So the client notes
//! when the time is up and counts down by itself. A second that passes is no change of the
//! [`QuestJournal`], from which the window and the strip are built: it only writes the text of the
//! clock anew.

use std::collections::HashMap;
use std::time::Duration;

use bevy::prelude::*;

use packets::agent::character_data::{ActiveQuest, OBJECTIVE_OPEN, QUEST_NO_TIME_LIMIT};
use packets::agent::quest::{QuestJournalUpdate, QUEST_UPDATE_CHANGE};

use crate::plugins::hud::quest::model::QuestJournal;
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::intro_v2::fill_placeholders;

/// When the time of each quest with a limit is up, by the clock of this computer.
#[derive(Resource, Default, Debug)]
pub struct QuestClocks(HashMap<u32, Duration>);

impl QuestClocks {
    /// What the server said at `now` of the time of `quest`.
    fn set(&mut self, quest: &ActiveQuest, now: Duration) {
        let limit = quest
            .time_remain
            .filter(|left| *left != QUEST_NO_TIME_LIMIT);
        let Some(left) = limit else {
            self.0.remove(&quest.ref_id);
            return;
        };
        let hours = u64::from(left.day()) * 24 + u64::from(left.hour());
        let seconds = (hours * 60 + u64::from(left.minute())) * 60 + u64::from(left.second());
        self.0
            .insert(quest.ref_id, now + Duration::from_secs(seconds));
    }

    /// The seconds left for the quest `id`, the one that runs included, or `None` without a limit.
    fn left(&self, id: u32, now: Duration) -> Option<u64> {
        let left = self.0.get(&id)?.saturating_sub(now);
        Some(left.as_millis().div_ceil(1000) as u64)
    }
}

/// The clock in the row of a quest in the window.
#[derive(Component)]
pub struct TimeLeft(pub u32);

/// Hours, minutes and seconds [F OpenVSRO, 4999d7a2b]. Ours: the last two have two digits each, as
/// on every clock. The original writes five minutes and three seconds as 0:5:3.
fn written(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours}:{minutes:02}:{:02}", seconds % 60)
}

/// Whether the player is told that so many seconds are left: in the last minute every ten of them,
/// and at the end every one [F OpenVSRO, 4999d7a2b].
fn is_told(left: u64) -> bool {
    matches!(left, 1..=10 | 20 | 30 | 40 | 50)
}

/// Sets the clocks, when the character comes into a world and when the server names a time.
pub fn set_clocks(
    entered: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut updates: MessageReader<QuestJournalUpdate>,
    time: Res<Time<Real>>,
    mut clocks: ResMut<QuestClocks>,
) {
    let now = time.elapsed();
    for info in &entered {
        clocks.0.clear();
        for quest in info.active_quests.iter().flatten() {
            clocks.set(quest, now);
        }
    }
    for update in updates.read() {
        if update.removes_quest() {
            clocks.0.remove(&update.quest_id);
        } else if let Some(quest) = &update.quest {
            // a change that names no time leaves the clock as it runs
            if update.kind != QUEST_UPDATE_CHANGE || quest.time_remain.is_some() {
                clocks.set(quest, now);
            }
        }
    }
}

/// Writes the time left into the rows of the window. In a world of its own the clock is gone once a
/// goal is reached, as in the original: what the time was for is done [F OpenVSRO, 4999d7a2b].
pub fn write_time_left(
    mut rows: Query<(&TimeLeft, &mut Text)>,
    journal: Res<QuestJournal>,
    clocks: Res<QuestClocks>,
    time: Res<Time<Real>>,
    player: Query<&CharacterInfo, With<Player>>,
) {
    let own_world = player.single().is_ok_and(CharacterInfo::in_own_world);
    for (TimeLeft(id), mut text) in &mut rows {
        let goals = journal.active_quest(*id).map(|quest| &quest.objectives);
        let mut goals = goals.into_iter().flatten();
        let reached = goals.any(|goal| goal.state != OBJECTIVE_OPEN);
        let left = clocks.left(*id, time.elapsed());
        let left = left.filter(|_| !(own_world && reached));
        text.set_if_neq(Text(left.map_or_else(String::new, written)));
    }
}

/// Tells the last minute, and only in a world of its own: the sentence says that the player is
/// taken away from there [F OpenVSRO, 4999d7a2b].
pub fn tell_last_minute(
    clocks: Res<QuestClocks>,
    time: Res<Time<Real>>,
    player: Query<&CharacterInfo, With<Player>>,
    tables: Res<Tables>,
    mut toasts: MessageWriter<ShowToast>,
) {
    if !player.single().is_ok_and(CharacterInfo::in_own_world) {
        return;
    }
    let Some(sentence) = tables.ui_strings.get("UIIT_MSG_QUEST_INS_TIMEOUT") else {
        return;
    };
    let now = time.elapsed();
    let before = now.saturating_sub(time.delta());
    for id in clocks.0.keys() {
        let left = clocks.left(*id, now);
        if left == clocks.left(*id, before) {
            continue;
        }
        if let Some(left) = left.filter(|left| is_told(*left)) {
            let text = fill_placeholders(sentence, &[left as u32]);
            toasts.write(ShowToast::new(ToastKind::QuestUpdate, text));
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientUiStrings;
    use bevy::time::TimeUpdateStrategy;
    use packets::agent::character_data::{
        PlayerExtras, QuestObjective, OBJECTIVE_DONE, QUEST_HAS_TIME,
    };
    use packets::agent::ingame::ServerTime;
    use packets::agent::quest::QUEST_UPDATE_END;

    const SHARED: u32 = 0x0001_0001;
    const OF_A_TRIAL: u32 = 0x0001_0010;

    /// The quest 57 with so many days, hours, minutes and seconds left.
    fn limited([days, hours, minutes, seconds]: [u32; 4]) -> ActiveQuest {
        ActiveQuest {
            ref_id: 57,
            quest_type: QUEST_HAS_TIME,
            time_remain: Some(ServerTime {
                packed: days << 10 | hours << 15 | minutes << 20 | seconds << 26,
            }),
            ..default()
        }
    }

    /// The HUD of a character that comes into the `world` with the `quest`. A frame takes no time.
    fn comes_in(world: u32, quest: ActiveQuest) -> App {
        let mut app = hud_app();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        let character = CharacterInfo {
            active_quests: Some(vec![quest]),
            extras: Some(PlayerExtras { world, ..default() }),
            ..default()
        };
        app.world_mut().spawn((Player, character));
        app.update();
        app
    }

    /// One frame that takes so many `seconds`.
    fn wait(app: &mut App, seconds: u64) {
        let passes = TimeUpdateStrategy::ManualDuration(Duration::from_secs(seconds));
        app.insert_resource(passes);
        app.update();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    }

    fn says(app: &mut App, kind: u8, quest: ActiveQuest) {
        app.world_mut().write_message(QuestJournalUpdate {
            kind,
            quest_id: quest.ref_id,
            quest: Some(quest),
        });
        app.update();
    }

    /// The clock in the window and what it shows.
    fn clock(app: &mut App) -> (Entity, String) {
        let world = app.world_mut();
        let mut clocks = world.query_filtered::<(Entity, &Text), With<TimeLeft>>();
        let (clock, shown) = clocks.single(world).expect("one quest is in the list");
        (clock, shown.0.clone())
    }

    #[test]
    fn a_clock_counts_minutes_hours_and_days_down() {
        for (limit, passed, expected) in [
            ([0, 0, 30, 0], 0, "0:30:00"),
            ([0, 0, 30, 0], 999, "0:30:00"),
            ([0, 0, 30, 0], 1_000, "0:29:59"),
            ([0, 2, 0, 0], 1_000, "1:59:59"),
            ([1, 1, 0, 5], 0, "25:00:05"),
            ([1, 0, 0, 0], 1_000, "23:59:59"),
            ([0, 0, 1, 0], 61_000, "0:00:00"),
        ] {
            let set = Duration::from_secs(7);
            let mut clocks = QuestClocks::default();
            clocks.set(&limited(limit), set);
            let left = clocks.left(57, set + Duration::from_millis(passed));
            assert_eq!(left.map(written).as_deref(), Some(expected));
        }
    }

    /// The seconds write the text alone: the row they stand in is not built anew.
    #[test]
    fn the_window_counts_down_from_what_the_server_said_last() {
        let mut app = comes_in(SHARED, limited([0, 0, 30, 0]));
        let (row, shown) = clock(&mut app);
        assert_eq!(shown, "0:30:00");
        wait(&mut app, 61);
        assert_eq!(clock(&mut app), (row, "0:28:59".into()));

        let without_a_time = ActiveQuest {
            ref_id: 57,
            ..default()
        };
        says(&mut app, QUEST_UPDATE_CHANGE, without_a_time);
        assert_eq!(clock(&mut app).1, "0:28:59");
        says(&mut app, QUEST_UPDATE_CHANGE, limited([0, 0, 20, 0]));
        assert_eq!(clock(&mut app).1, "0:20:00");

        let without_a_limit = ActiveQuest {
            time_remain: Some(QUEST_NO_TIME_LIMIT),
            ..limited([0; 4])
        };
        says(&mut app, QUEST_UPDATE_CHANGE, without_a_limit);
        assert_eq!(clock(&mut app).1, "");
    }

    #[test]
    fn a_goal_that_is_reached_ends_the_clock_in_a_world_of_its_own() {
        for (world, state, expected) in [
            (OF_A_TRIAL, OBJECTIVE_OPEN, "0:30:00"),
            (OF_A_TRIAL, OBJECTIVE_DONE, ""),
            (SHARED, OBJECTIVE_DONE, "0:30:00"),
        ] {
            let goal = QuestObjective {
                id: 1,
                state,
                name: String::new(),
                counted: true,
                tasks: vec![],
            };
            let quest = ActiveQuest {
                objectives: vec![goal],
                ..limited([0, 0, 30, 0])
            };
            let mut app = comes_in(world, quest);
            assert_eq!(clock(&mut app).1, expected);
        }
    }

    /// How many seconds are left by the notices that the player reads while so many `seconds` pass,
    /// and in which of them he reads each.
    fn read(app: &mut App, seconds: u64) -> Vec<(u64, u64)> {
        let strings = ClientUiStrings::from_rows(&[("UIIT_MSG_QUEST_INS_TIMEOUT", "%d left")]);
        app.insert_resource(Tables {
            ui_strings: strings,
            ..default()
        });
        let mut read = Vec::new();
        for passed in 1..=seconds {
            wait(app, 1);
            let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
            let left = |toast: ShowToast| toast.text.strip_suffix(" left")?.parse::<u64>().ok();
            read.extend(toasts.drain().filter_map(left).map(|left| (passed, left)));
        }
        read
    }

    #[test]
    fn the_last_minute_is_told_at_the_seconds_of_the_original() {
        let mut app = comes_in(OF_A_TRIAL, limited([0, 0, 1, 1]));
        let tens = [50, 40, 30, 20];
        let expected = tens.into_iter().chain((1..=10).rev());
        let expected = expected.map(|left| (61 - left, left));
        assert_eq!(read(&mut app, 61), Vec::from_iter(expected));
    }

    /// In the world of all, of an hour that is not the last one, and of a quest that is over.
    #[test]
    fn no_other_last_minute_is_told() {
        let mut app = comes_in(SHARED, limited([0, 0, 0, 51]));
        assert!(read(&mut app, 1).is_empty());
        let mut app = comes_in(OF_A_TRIAL, limited([0, 1, 0, 51]));
        assert!(read(&mut app, 1).is_empty());

        says(&mut app, QUEST_UPDATE_CHANGE, limited([0, 0, 0, 51]));
        says(&mut app, QUEST_UPDATE_END, limited([0, 0, 0, 51]));
        assert!(read(&mut app, 1).is_empty());
    }
}
