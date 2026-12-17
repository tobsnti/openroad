//! Quest journal state and the pure functions the window's view needs.
//!
//! Idea: the journal is **wire-first, table-decorated**. The server owns which
//! quests a character has; `questdata.txt` / `questcontentsdata.txt` only say
//! what a quest id is called, what level it wants and what its objectives
//! read (`assets/textdata/quest.rs` explains why the two tables are joined by
//! two independent keys). So [`QuestJournal`] holds ids the wire sent and
//! nothing else, and [`quest_detail`] turns one id into display text against
//! the tables, falling back to the raw codename or id instead of inventing a
//! title.
//!
//! What the wire gives us:
//!
//! * **Completed quests: verified.** CHARACTER_DATA (0x3013) carries the
//!   completed-id list, and `packets::agent::character_data::QuestSection`
//!   decodes it. The journal is seeded from it when the player spawns.
//! * **In-progress quests: verified.** The active-quest records behind that
//!   list are read by the same parser [V capture, peer vSRO], and the journal
//!   keeps them as the wire sent them: the quest id, its objectives with their
//!   live counters, the NPCs it names. [`QuestJournal::active`] is `None` only
//!   when the record did not parse that far ("not known", shown as such: an
//!   empty list would claim the character has no quests). The quest update
//!   opcode (0x30D5) is not read yet, so the journal holds the state at spawn.

use bevy::prelude::*;

use crate::assets::textdata::quest::{conventional_title_key, QuestTable};
use crate::assets::textdata::questreward::QuestRewardValue;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_QUEST;
use crate::plugins::settings::options::GameOptions;
use crate::scenes::intro_v2::fill_placeholders;
use packets::agent::character_data::{ActiveQuest, QuestObjective};

/// Which list the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuestTab {
    #[default]
    InProgress,
    Completed,
}

/// Whether the quest window is up, which tab it shows and which quest the
/// detail pane describes. Toggled by `KeyQuest` (`Q` by default).
#[derive(Resource, Default, Debug)]
pub struct QuestWindowState {
    pub open: bool,
    pub tab: QuestTab,
    pub selected: Option<u32>,
}

/// The character's quests, as the server reported them.
#[derive(Resource, Default, Debug)]
pub struct QuestJournal {
    /// Completed quest ids, in wire order.
    pub completed: Vec<u32>,
    /// In-progress quests as CHARACTER_DATA sent them; `None` when the record
    /// did not parse that far.
    pub active: Option<Vec<ActiveQuest>>,
}

impl QuestJournal {
    /// The ids the given tab lists.
    pub fn ids(&self, tab: QuestTab) -> Vec<u32> {
        match tab {
            QuestTab::Completed => self.completed.clone(),
            QuestTab::InProgress => self
                .active
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|quest| quest.ref_id)
                .collect(),
        }
    }

    /// The wire's record of an in-progress quest, if it is one.
    pub fn active_quest(&self, id: u32) -> Option<&ActiveQuest> {
        self.active
            .as_deref()?
            .iter()
            .find(|quest| quest.ref_id == id)
    }
}

/// The `KeyQuest` shortcut toggles the window, unless the chat input is
/// capturing keystrokes. Rebindable via the Key Map tab.
pub fn toggle_quest(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Res<GameOptions>,
    mut state: ResMut<QuestWindowState>,
) {
    let Some(key) = options.key_for(KEY_QUEST) else {
        return;
    };
    if keys.just_pressed(key) && !chat.input_open {
        state.open = !state.open;
    }
}

/// Seed the journal from the CHARACTER_DATA record when the player spawns.
pub fn seed_journal(
    added: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut journal: ResMut<QuestJournal>,
    mut state: ResMut<QuestWindowState>,
) {
    let Some(info) = added.iter().next() else {
        return;
    };
    journal.completed = info.completed_quests.clone();
    journal.active = info.active_quests.clone();
    state.selected = None;
}

/// Forget the character's quests when leaving the world.
pub fn reset_journal(mut journal: ResMut<QuestJournal>, mut state: ResMut<QuestWindowState>) {
    *journal = QuestJournal::default();
    *state = QuestWindowState::default();
}

/// Everything the detail pane draws for one quest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestDetail {
    pub title: String,
    /// `questdata.txt` column 3; `None` when the table has no row for the id.
    pub required_level: Option<u8>,
    pub objectives: Vec<String>,
    /// Title of the quest this one chains into.
    pub follow_up: Option<String>,
    pub reward: Option<QuestRewardValue>,
}

/// The display title for a quest id: the table's title key (or the
/// `SN_<codename>` convention for a titleless row) through the speech table,
/// then the codename, then the bare id. Never an invented name.
pub fn quest_title<'a>(
    table: Option<&QuestTable>,
    speech: impl Fn(&str) -> Option<&'a str>,
    id: u32,
) -> String {
    let Some(row) = table.and_then(|table| table.quest(id)) else {
        return format!("#{id}");
    };
    let key = row
        .title_key
        .clone()
        .unwrap_or_else(|| conventional_title_key(&row.codename));
    speech(&key).unwrap_or(&row.codename).to_string()
}

/// Build the detail pane for `id`.
///
/// An in-progress quest (`active`, the wire's record) shows the wire's
/// objectives with their live counters, since the server is what the player
/// is actually doing, and leaves out those the original gives no text
/// ([`objective_line`]); a completed quest has only the table's objectives. A
/// key the speech table does not carry is shown raw rather than dropped, so a
/// missing string is visible.
pub fn quest_detail<'a>(
    table: Option<&QuestTable>,
    speech: impl Fn(&str) -> Option<&'a str> + Copy,
    reward: impl Fn(u32) -> Option<QuestRewardValue>,
    active: Option<&ActiveQuest>,
    id: u32,
) -> QuestDetail {
    let row = table.and_then(|table| table.quest(id));
    let contents = row.and_then(|row| table.and_then(|table| table.contents(&row.codename)));
    let objectives = match (active, contents) {
        (Some(quest), _) => quest
            .objectives
            .iter()
            .filter_map(|objective| objective_line(objective, speech))
            .collect(),
        (None, Some(contents)) => contents
            .objective_keys
            .iter()
            .map(|key| speech(key).unwrap_or(key).to_string())
            .collect(),
        (None, None) => Vec::new(),
    };
    let follow_up = contents.and_then(|contents| contents.follow_up.as_deref());
    QuestDetail {
        title: quest_title(table, speech, id),
        required_level: row.map(|row| row.required_level),
        objectives,
        follow_up: follow_up.map(|codename| {
            speech(&conventional_title_key(codename))
                .unwrap_or(codename)
                .to_string()
        }),
        reward: reward(id),
    }
}

/// One objective of an in-progress quest, `None` when the original gives it
/// no text: only an enabled objective with exactly one counter has a line
/// [V original handler]. (The original's one exception, a tutorial key
/// prefix, matches no key in the player's data.) The line is the objective's
/// `SN_CON_*` sentence from the player's speech strings with that counter in
/// its `%d`, or the raw key when the strings lack it.
pub(crate) fn objective_line<'a>(
    objective: &QuestObjective,
    speech: impl Fn(&str) -> Option<&'a str>,
) -> Option<String> {
    if !objective.enabled || objective.tasks.len() != 1 {
        return None;
    }
    Some(match speech(&objective.name) {
        Some(text) => fill_placeholders(text, &objective.tasks),
        None => objective.name.clone(),
    })
}

#[cfg(test)]
mod test {
    use super::*;
    use std::collections::HashMap;

    /// Rows in the file's own shape (the same ones `textdata::quest` tests).
    const QUESTDATA: &str =
        "1\t3\tQNO_CH_SMITH_1\t0\t<KOR>\tSN_QNO_CH_SMITH_1\tx\txxx\tx\tx\tx\t\n\
         1\t57\tQNO_CH_GENARAL_1\t13\t<KOR>\tSN_QNO_CH_GENARAL_1\tx\txxx\tx\tx\tx\t\n\
         1\t1\tQEVENT_GUIDE\t0\t<KOR>\txxx\txxx\txxx\txxx\txxx\txxx\t";
    const QUESTCONTENTS: &str = "QNO_CH_GENARAL_1\t<KOR>\t0\tQNO_CH_GENARAL_2\t1\tSN_CON_QNO_CH_GENARAL_1_01\tSN_CON_QNO_CH_GENARAL_1_02\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QNO_CH_SMITH_1\t<KOR>\t0\txxx\t1\tSN_CON_QNO_CH_SMITH_1\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0";

    fn table() -> QuestTable {
        QuestTable::parse(QUESTDATA, QUESTCONTENTS)
    }

    fn speech() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("SN_QNO_CH_GENARAL_1", "General's Request"),
            ("SN_QNO_CH_GENARAL_2", "General's Second Request"),
            ("SN_CON_QNO_CH_GENARAL_1_01", "Hunt 10 wolves"),
        ])
    }

    #[test]
    fn a_title_comes_from_the_speech_table_then_the_codename_then_the_id() {
        let table = table();
        let speech = speech();
        let lookup = |key: &str| speech.get(key).copied();
        assert_eq!(quest_title(Some(&table), lookup, 57), "General's Request");
        // a row whose string is missing shows its codename
        assert_eq!(quest_title(Some(&table), lookup, 3), "QNO_CH_SMITH_1");
        // the titleless row falls back through the SN_<codename> convention
        assert_eq!(quest_title(Some(&table), lookup, 1), "QEVENT_GUIDE");
        // an id the table does not carry, or no table at all
        assert_eq!(quest_title(Some(&table), lookup, 220), "#220");
        assert_eq!(quest_title(None, lookup, 57), "#57");
    }

    #[test]
    fn the_detail_joins_level_objectives_follow_up_and_reward() {
        let table = table();
        let speech = speech();
        let detail = quest_detail(
            Some(&table),
            |key: &str| speech.get(key).copied(),
            |id| (id == 57).then_some(QuestRewardValue { gold: 50, exp: 300 }),
            None,
            57,
        );
        assert_eq!(detail.title, "General's Request");
        assert_eq!(detail.required_level, Some(13));
        // a missing objective string stays visible as its key
        assert_eq!(
            detail.objectives,
            ["Hunt 10 wolves", "SN_CON_QNO_CH_GENARAL_1_02"]
        );
        assert_eq!(
            detail.follow_up.as_deref(),
            Some("General's Second Request")
        );
        assert_eq!(detail.reward, Some(QuestRewardValue { gold: 50, exp: 300 }));
    }

    /// An in-progress record as the CHARACTER_DATA parser builds one: state,
    /// objectives and the NPC list (`quest_type` 88, the shape 170 of the 765
    /// captured records have).
    fn active(id: u32, objectives: &[(&str, &[u32])], npcs: &[u32]) -> ActiveQuest {
        ActiveQuest {
            ref_id: id,
            achievements: 16,
            auto_share_required: 0,
            quest_type: 88,
            time_remain: None,
            state: Some(1),
            objectives: objectives
                .iter()
                .zip(1..)
                .map(|((name, tasks), id)| QuestObjective {
                    id,
                    enabled: true,
                    name: name.to_string(),
                    counted: true,
                    tasks: tasks.to_vec(),
                })
                .collect(),
            target_npcs: npcs.to_vec(),
        }
    }

    #[test]
    fn wire_objectives_win_over_the_tables() {
        let table = table();
        let wire = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[0])], &[]);
        let detail = quest_detail(Some(&table), |_: &str| None, |_| None, Some(&wire), 57);
        assert_eq!(detail.objectives, ["SN_CON_QNO_CH_GENARAL_1_01"]);
    }

    /// The objective sentence carries the record's live counter in its `%d`;
    /// shown raw, the player read "(%d)".
    #[test]
    fn an_active_objective_reads_with_its_live_counter() {
        let wire = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[3])], &[]);
        let detail = quest_detail(
            Some(&table()),
            |key: &str| (key == "SN_CON_QNO_CH_GENARAL_1_01").then_some("Hunt 10 wolves (%d)"),
            |_| None,
            Some(&wire),
            57,
        );
        assert_eq!(detail.objectives, ["Hunt 10 wolves (3)"]);
    }

    /// The line of an objective worded "Hunt 10 wolves (%d)". The original
    /// words it only when it is enabled and has exactly one counter.
    fn wolves_line(enabled: bool, tasks: &[u32]) -> Option<String> {
        let objective = QuestObjective {
            id: 1,
            enabled,
            name: "SN_CON_QNO_CH_GENARAL_1_01".to_string(),
            counted: true,
            tasks: tasks.to_vec(),
        };
        objective_line(&objective, |_: &str| Some("Hunt 10 wolves (%d)"))
    }

    #[test]
    fn a_disabled_objective_has_no_line() {
        assert_eq!(wolves_line(false, &[3]), None);
    }

    #[test]
    fn an_objective_without_exactly_one_counter_has_no_line() {
        assert_eq!(wolves_line(true, &[]), None);
        assert_eq!(wolves_line(true, &[3, 4]), None);
    }

    #[test]
    fn an_unknown_active_set_lists_nothing_but_is_not_empty_knowledge() {
        let journal = QuestJournal {
            completed: vec![3, 57],
            active: None,
        };
        assert_eq!(journal.ids(QuestTab::Completed), [3, 57]);
        assert!(journal.ids(QuestTab::InProgress).is_empty());
        assert!(journal.active.is_none(), "unknown, not 'no quests'");

        let journal = QuestJournal {
            completed: vec![],
            active: Some(vec![active(
                57,
                &[("SN_CON_QNO_CH_GENARAL_1_01", &[0])],
                &[],
            )]),
        };
        assert_eq!(journal.ids(QuestTab::InProgress), [57]);
        assert_eq!(
            journal.active_quest(57).map(|quest| quest.objectives.len()),
            Some(1)
        );
        assert_eq!(journal.active_quest(3), None);
    }

    /// End to end through the real systems: the player's CHARACTER_DATA seeds
    /// the completed list.
    #[test]
    fn spawning_the_player_seeds_the_completed_list() {
        let mut app = App::new();
        app.init_resource::<QuestJournal>()
            .init_resource::<QuestWindowState>()
            .add_systems(Update, seed_journal);
        app.world_mut().spawn((
            Player,
            CharacterInfo {
                completed_quests: vec![3, 6, 57],
                ..default()
            },
        ));
        app.update();
        assert_eq!(app.world().resource::<QuestJournal>().completed, [3, 6, 57]);
        assert!(app.world().resource::<QuestJournal>().active.is_none());
    }

    /// The in-progress list is what the player's CHARACTER_DATA sent; before,
    /// the window said these records were not decoded.
    #[test]
    fn spawning_the_player_seeds_the_active_quests_the_wire_sent() {
        let mut app = App::new();
        app.init_resource::<QuestJournal>()
            .init_resource::<QuestWindowState>()
            .add_systems(Update, seed_journal);
        let quest = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[3])], &[2037]);
        app.world_mut().spawn((
            Player,
            CharacterInfo {
                active_quests: Some(vec![quest.clone()]),
                ..default()
            },
        ));
        app.update();
        let journal = app.world().resource::<QuestJournal>();
        assert_eq!(journal.ids(QuestTab::InProgress), [57]);
        assert_eq!(journal.active_quest(57), Some(&quest));
    }
}
