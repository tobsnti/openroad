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
//!   (0x30D5) changes the list afterwards ([`QuestJournal::apply_update`]).

use bevy::prelude::*;

use crate::assets::textdata::quest::{conventional_title_key, QuestTable};
use crate::assets::textdata::questreward::QuestRewardValue;
use crate::core::keys::{KeyAction, KeyActionPressed};
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_QUEST;
use crate::plugins::textdata::Tables;
use crate::scenes::intro_v2::fill_placeholders;
use packets::agent::character_data::{
    ActiveQuest, QuestObjective, OBJECTIVE_OPEN, QUEST_NO_TIME_LIMIT,
};
use packets::agent::quest::{
    QuestAbandonResponse, QuestJournalUpdate, QuestNotice, QUEST_UPDATE_ABANDON,
    QUEST_UPDATE_CHANGE,
};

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
    /// Completed quest ids, in wire order, then in the order quests finish.
    pub completed: Vec<u32>,
    /// In-progress quests as CHARACTER_DATA sent them and `0x30D5` changed
    /// them since; `None` when the record did not parse that far.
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

    /// Fold one `0x30D5` into the journal, as the original's handler does: a
    /// quest is added, or changed when it is active, or finished, which takes
    /// it out of the in-progress list and puts its id on the completed one.
    /// What the original would crash on is dropped with a warning instead.
    ///
    /// The completed list is the one of a new login. A quest that is done again
    /// leaves it, and one that is given up goes on it only if it was done before;
    /// the original has both on it until then `[F OpenVSRO, e404152d5]`.
    pub fn apply_update(&mut self, update: &QuestJournalUpdate, table: Option<&QuestTable>) {
        let id = update.quest_id;
        if update.removes_quest() {
            let done_before = self
                .active_quest(id)
                .is_some_and(|quest| times(quest).0 > 0);
            if let Some(active) = self.active.as_mut() {
                active.retain(|quest| quest.ref_id != id);
            }
            let done = update.kind != QUEST_UPDATE_ABANDON || done_before;
            if done && !self.completed.contains(&id) {
                self.completed.push(id);
            }
            return;
        }
        let Some(record) = &update.quest else {
            return;
        };
        let Some(active) = self.active.as_mut() else {
            warn!("quest {id}: update dropped, the in-progress list was not read at login");
            return;
        };
        let at = active.iter().position(|quest| quest.ref_id == id);
        let quest = match (update.kind, at) {
            (QUEST_UPDATE_CHANGE, None) => {
                warn!("quest {id}: changed but not in progress; update dropped");
                return;
            }
            (QUEST_UPDATE_CHANGE, Some(at)) => changed(&active[at], record),
            _ => record.clone(),
        };
        if !admits(&quest, table) {
            return;
        }
        self.completed.retain(|done| *done != id);
        match at {
            Some(at) => active[at] = quest,
            None => active.push(quest),
        }
    }
}

/// `quest` after a change. The server sends only what changed: the first kill
/// the state alone, every kill the objective it counted, the clock the time
/// alone. The original reads that into the quest it has, so what the change
/// does not name stays. The exception is the NPC list, which only a change
/// with a time leaves standing `[F OpenVSRO, e404152d5]`.
fn changed(quest: &ActiveQuest, change: &ActiveQuest) -> ActiveQuest {
    let mut quest = ActiveQuest {
        achievements: change.achievements,
        auto_share_required: change.auto_share_required,
        quest_type: quest.quest_type | change.quest_type,
        time_remain: change.time_remain.or(quest.time_remain),
        state: change.state.or(quest.state),
        ..quest.clone()
    };
    for objective in &change.objectives {
        let known = quest.objectives.iter_mut().find(|o| o.id == objective.id);
        match known {
            Some(known) => *known = objective.clone(),
            None => quest.objectives.push(objective.clone()),
        }
    }
    if change.time_remain.is_none() {
        quest.target_npcs.clear();
    }
    quest.target_npcs.extend(&change.target_npcs);
    quest
}

/// Whether the journal takes a record. The original looks a record without a
/// time up in `questdata.txt` and crashes on a quest that has no row there
/// `[V original handler]`, read statically and never observed. The server of
/// our captures sends two such quests (220 and 399). Such a record is left
/// out, with a warning. Without a loaded table nothing is known to be missing,
/// so nothing is left out.
fn admits(quest: &ActiveQuest, table: Option<&QuestTable>) -> bool {
    let timed = quest
        .time_remain
        .is_some_and(|time| time != QUEST_NO_TIME_LIMIT);
    let missing = table.is_some_and(|table| table.quest(quest.ref_id).is_none());
    if !timed && missing {
        warn!(
            "quest {}: no time and no questdata.txt row, which the original client crashes on; \
             left out of the journal",
            quest.ref_id
        );
    }
    timed || !missing
}

/// The `KeyQuest` shortcut, `Q` unless the player rebound it.
pub(crate) const QUEST_KEY: KeyAction = KeyAction { option: KEY_QUEST };

/// The quest shortcut toggles the window.
pub fn toggle_quest(
    mut pressed: MessageReader<KeyActionPressed>,
    mut state: ResMut<QuestWindowState>,
) {
    for _ in pressed.read().filter(|press| press.is(QUEST_KEY)) {
        state.open = !state.open;
    }
}

/// Seed the journal from the CHARACTER_DATA record when the player spawns.
pub fn seed_journal(
    added: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    tables: Res<Tables>,
    mut journal: ResMut<QuestJournal>,
    mut state: ResMut<QuestWindowState>,
) {
    let table = &tables.quest_table;
    let Some(info) = added.iter().next() else {
        return;
    };
    journal.completed = info.completed_quests.clone();
    journal.active = info.active_quests.as_ref().map(|quests| {
        quests
            .iter()
            .filter(|quest| admits(quest, table.table()))
            .cloned()
            .collect()
    });
    state.selected = None;
}

/// Fold every `0x30D5` the server sent into the journal.
pub fn apply_quest_updates(
    mut updates: MessageReader<QuestJournalUpdate>,
    tables: Res<Tables>,
    mut journal: ResMut<QuestJournal>,
) {
    let table = &tables.quest_table;
    for update in updates.read() {
        journal.apply_update(update, table.table());
    }
}

/// 0x30EC: what there is to tell of a quest, over the world, in the words of its own or
/// in those of the windows [F OpenVSRO, e404152d5].
pub fn tell_quest_notices(
    mut notices: MessageReader<QuestNotice>,
    tables: Res<Tables>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for notice in notices.read() {
        let own = tables.speech_text.get(&notice.text);
        if let Some(text) = own.or_else(|| tables.ui_strings.get(&notice.text)) {
            toasts.write(ShowToast::new(ToastKind::QuestUpdate, text));
        }
    }
}

/// 0xB0D9: the server did not give a quest up.
pub fn tell_quest_refusals(
    mut answers: MessageReader<QuestAbandonResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let QuestAbandonResponse::Refused { code } = answer {
            refusals.write(Refusal::QuestAbandon(u16::from(*code)));
        }
    }
}

/// Forget the character's quests when leaving the world.
pub fn reset_journal(mut journal: ResMut<QuestJournal>, mut state: ResMut<QuestWindowState>) {
    *journal = QuestJournal::default();
    *state = QuestWindowState::default();
}

#[derive(Clone, Debug, PartialEq)]
pub struct ObjectiveLine {
    pub text: String,
    pub done: bool,
}

/// Everything the detail pane draws for one quest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestDetail {
    pub title: String,
    /// `questdata.txt` column 3; `None` when the table has no row for the id.
    pub required_level: Option<u8>,
    pub objectives: Vec<ObjectiveLine>,
    /// Titles of the quests this one leads to.
    pub follow_ups: Vec<String>,
    pub reward: Option<QuestRewardValue>,
    /// Whether it cannot be taken again once it is given up.
    pub once: bool,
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

/// How often a quest in progress was done, and how often it can be
/// `[F OpenVSRO, e404152d5]`.
fn times(quest: &ActiveQuest) -> (u8, u8) {
    (quest.achievements & 15, quest.achievements >> 4)
}

/// What the list of the window calls a quest: its title, and for one in progress
/// its [`times`].
pub fn row_title<'a>(
    journal: &QuestJournal,
    table: Option<&QuestTable>,
    speech: impl Fn(&str) -> Option<&'a str>,
    id: u32,
) -> String {
    let title = quest_title(table, speech, id);
    match journal.active_quest(id) {
        Some(quest) => {
            let (done, most) = times(quest);
            format!("{title} ({done}/{most})")
        }
        None => title,
    }
}

/// Build the detail pane for `id`.
///
/// An in-progress quest (`active`, the wire's record) shows the wire's
/// objectives with their live counters, since the server is what the player
/// is actually doing, and leaves out those the original gives no text
/// ([`objective_line`]); a completed quest has only the table's objectives, and
/// no count for them. A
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
            .filter_map(|objective| {
                Some(ObjectiveLine {
                    text: objective_line(objective, speech)?,
                    done: objective.state != OBJECTIVE_OPEN,
                })
            })
            .collect(),
        (None, Some(contents)) => contents
            .objective_keys
            .iter()
            .map(|key| ObjectiveLine {
                text: speech(key)
                    .unwrap_or(key)
                    .replace("(%d)", "")
                    .trim_end()
                    .to_string(),
                done: true,
            })
            .collect(),
        (None, None) => Vec::new(),
    };
    let follow_ups = contents.iter().flat_map(|contents| &contents.follow_ups);
    QuestDetail {
        title: quest_title(table, speech, id),
        required_level: row.map(|row| row.required_level),
        objectives,
        follow_ups: follow_ups
            .map(|codename| {
                speech(&conventional_title_key(codename))
                    .unwrap_or(codename)
                    .to_string()
            })
            .collect(),
        reward: reward(id),
        once: contents.is_some_and(|contents| contents.once),
    }
}

/// One objective of an in-progress quest, `None` when the original gives it
/// no text: only an objective with exactly one counter has a line
/// [V original handler]. (The original's one exception, a tutorial key
/// prefix, matches no key in the player's data.) The line is the objective's
/// `SN_CON_*` sentence from the player's speech strings with that counter in
/// its `%d`, or the raw key when the strings lack it.
pub(crate) fn objective_line<'a>(
    objective: &QuestObjective,
    speech: impl Fn(&str) -> Option<&'a str>,
) -> Option<String> {
    if objective.tasks.len() != 1 {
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
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientQuestTable;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::log::tracing_subscriber::fmt;
    use bytes::Bytes;
    use packets::agent::character_data::{OBJECTIVE_DONE, QUEST_HAS_STATE, QUEST_HAS_TIME};
    use packets::agent::ingame::ServerTime;
    use packets::agent::quest::{ABANDON_TALKING, QUEST_UPDATE_ADD, QUEST_UPDATE_END};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Rows in the file's own shape (the same ones `textdata::quest` tests).
    const QUESTDATA: &str =
        "1\t3\tQNO_CH_SMITH_1\t0\t<KOR>\tSN_QNO_CH_SMITH_1\tx\txxx\tx\tx\tx\t\n\
         1\t57\tQNO_CH_GENARAL_1\t13\t<KOR>\tSN_QNO_CH_GENARAL_1\tx\txxx\tx\tx\tx\t\n\
         1\t1\tQEVENT_GUIDE\t0\t<KOR>\txxx\txxx\txxx\txxx\txxx\txxx\t";
    const QUESTCONTENTS: &str = "QNO_CH_GENARAL_1\t<KOR>\t0\tQNO_CH_GENARAL_2\t1\tSN_CON_QNO_CH_GENARAL_1_01\tSN_CON_QNO_CH_GENARAL_1_02\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0\n\
         QNO_CH_SMITH_1\t<KOR>\t0\txxx\t1\tSN_CON_QNO_CH_SMITH_1\txxx\txxx\txxx\txxx\txxx\txxx\txxx\t0\txxx\txxx\t0";

    fn table() -> QuestTable {
        QuestTable::parse(QUESTDATA, QUESTCONTENTS).unwrap()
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
    fn the_detail_joins_level_objectives_follow_ups_and_reward() {
        let reward = QuestRewardValue {
            gold: 50,
            exp: 300,
            ..default()
        };
        let table = table();
        let speech = speech();
        let detail = quest_detail(
            Some(&table),
            |key: &str| speech.get(key).copied(),
            |id| (id == 57).then_some(reward),
            None,
            57,
        );
        assert_eq!(detail.title, "General's Request");
        assert_eq!(detail.required_level, Some(13));
        // a missing objective string stays visible as its key
        assert_eq!(
            lines(&detail),
            [
                ("Hunt 10 wolves", true),
                ("SN_CON_QNO_CH_GENARAL_1_02", true)
            ]
        );
        assert_eq!(detail.follow_ups, ["General's Second Request"]);
        assert_eq!(detail.reward, Some(reward));
    }

    /// Some sentences of the player's data have no space before the counter.
    #[test]
    fn a_finished_quest_shows_no_counter_with_or_without_a_space() {
        let table = table();
        let speech = |key: &str| match key {
            "SN_CON_QNO_CH_GENARAL_1_01" => Some("Hunt 10 wolves (%d)"),
            "SN_CON_QNO_CH_GENARAL_1_02" => Some("Collect 5 pelts(%d)"),
            _ => None,
        };
        let detail = quest_detail(Some(&table), speech, |_| None, None, 57);
        assert_eq!(
            lines(&detail),
            [("Hunt 10 wolves", true), ("Collect 5 pelts", true)]
        );
    }

    fn lines(detail: &QuestDetail) -> Vec<(&str, bool)> {
        let objectives = detail.objectives.iter();
        objectives
            .map(|line| (line.text.as_str(), line.done))
            .collect()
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
                    state: OBJECTIVE_OPEN,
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
        assert_eq!(lines(&detail), [("SN_CON_QNO_CH_GENARAL_1_01", false)]);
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
        assert_eq!(lines(&detail), [("Hunt 10 wolves (3)", false)]);
    }

    #[test]
    fn an_objective_that_is_done_keeps_its_line() {
        let mut wire = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[10])], &[]);
        wire.objectives[0].state = OBJECTIVE_DONE;
        let speech = |_: &str| Some("Hunt 10 wolves (%d)");
        let detail = quest_detail(None, speech, |_| None, Some(&wire), 57);
        assert_eq!(lines(&detail), [("Hunt 10 wolves (10)", true)]);
    }

    #[test]
    fn an_objective_without_exactly_one_counter_has_no_line() {
        for tasks in [&[][..], &[3, 4]] {
            let wire = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", tasks)], &[]);
            let detail = quest_detail(None, |_: &str| None, |_| None, Some(&wire), 57);
            assert!(detail.objectives.is_empty());
        }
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
            .init_resource::<crate::plugins::textdata::Tables>()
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
            .init_resource::<crate::plugins::textdata::Tables>()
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

    /// The warnings `run` logs on this thread. `with_default`, never
    /// `set_default`: that also installs the process-wide `log` bridge.
    fn warnings(run: impl FnOnce()) -> Vec<String> {
        #[derive(Clone, Default)]
        struct Lines(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("lines").extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber = fmt()
            .with_max_level(bevy::log::Level::WARN)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        bevy::log::tracing::subscriber::with_default(subscriber, run);
        let text = String::from_utf8(lines.0.lock().expect("lines").clone()).expect("utf-8");
        text.lines().map(str::to_string).collect()
    }

    fn update(kind: u8, quest_id: u32, quest: Option<ActiveQuest>) -> QuestJournalUpdate {
        QuestJournalUpdate {
            kind,
            quest_id,
            quest,
        }
    }

    /// A quest the server adds is in progress, a change moves its counter, and
    /// a finish takes it out and puts its id on the completed list.
    #[test]
    fn an_update_adds_changes_and_finishes_a_quest() {
        let wolves = |counter| active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[counter])], &[]);
        let mut journal = QuestJournal {
            completed: vec![3],
            active: Some(vec![]),
        };
        journal.apply_update(&update(QUEST_UPDATE_ADD, 57, Some(wolves(0))), None);
        assert_eq!(journal.active, Some(vec![wolves(0)]));
        journal.apply_update(&update(QUEST_UPDATE_CHANGE, 57, Some(wolves(3))), None);
        assert_eq!(journal.active, Some(vec![wolves(3)]));
        journal.apply_update(&update(QUEST_UPDATE_END, 57, None), None);
        assert!(journal.ids(QuestTab::InProgress).is_empty());
        assert_eq!(journal.completed, [3, 57]);
    }

    #[test]
    fn a_quest_given_up_is_completed_only_if_it_was_done_before() {
        for (achievements, completed) in [(0x30, vec![]), (0x31, vec![57])] {
            let quest = ActiveQuest {
                achievements,
                ..active(57, &[], &[])
            };
            let mut journal = QuestJournal {
                completed: vec![],
                active: Some(vec![quest]),
            };
            journal.apply_update(&update(QUEST_UPDATE_ABANDON, 57, None), None);
            assert_eq!(journal.active, Some(vec![]));
            assert_eq!(journal.completed, completed);
        }
    }

    #[test]
    fn a_quest_that_is_done_again_is_only_in_progress() {
        let mut journal = QuestJournal {
            completed: vec![3, 57],
            active: Some(vec![]),
        };
        let again = active(57, &[], &[]);
        journal.apply_update(&update(QUEST_UPDATE_ADD, 57, Some(again)), None);
        assert_eq!(journal.ids(QuestTab::Completed), [3]);
        assert_eq!(journal.ids(QuestTab::InProgress), [57]);
    }

    #[test]
    fn the_list_says_how_often_a_quest_was_done() {
        let table = table();
        let speech = speech();
        let lookup = |key: &str| speech.get(key).copied();
        let once_of_three = ActiveQuest {
            achievements: 0x31,
            ..active(57, &[], &[])
        };
        let journal = QuestJournal {
            completed: vec![3],
            active: Some(vec![once_of_three]),
        };
        let title = |id| row_title(&journal, Some(&table), lookup, id);
        assert_eq!(title(57), "General's Request (1/3)");
        assert_eq!(title(3), "QNO_CH_SMITH_1");
    }

    /// A change leaves alone what it does not name: a time, then a state, then
    /// one objective, each sent alone as the server sends them. Witness:
    /// OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture holds a 0x30D5.
    #[test]
    fn a_change_keeps_what_it_does_not_name() {
        let before = active(57, &[("SN_A", &[0]), ("SN_B", &[0])], &[2037]);
        let mut journal = QuestJournal {
            completed: vec![],
            active: Some(vec![before.clone()]),
        };
        let mut change = |blocks: &[u8]| {
            let head = [QUEST_UPDATE_CHANGE, 57, 0, 0, 0, 16, 0];
            let body = Bytes::from([&head[..], blocks].concat());
            let update = QuestJournalUpdate::try_from(body).expect("a whole body");
            journal.apply_update(&update, None);
            journal.active_quest(57).expect("in progress").clone()
        };

        let time = change(&[QUEST_HAS_TIME, 0x00, 0x04, 0xE6, 0x01]);
        let left = time.time_remain.expect("a time");
        assert_eq!((left.day(), left.hour(), left.minute()), (1, 12, 30));
        assert_eq!(
            (time.state, &time.objectives, &time.target_npcs),
            (before.state, &before.objectives, &before.target_npcs)
        );

        let state = change(&[QUEST_HAS_STATE, 7]);
        assert_eq!(state.state, Some(7));
        assert_eq!(state.objectives, before.objectives);
        assert_eq!(state.time_remain, Some(left));
        assert!(state.target_npcs.is_empty(), "no time in it, no list in it");

        // type byte 0x10, one objective: id 2, open, its key, one counter
        let count = change(b"\x10\x01\x02\x01\x04\x00SN_B\x01\x03\x00\x00\x00");
        assert_eq!(count.state, Some(7));
        assert_eq!(count.objectives[0], before.objectives[0]);
        assert_eq!(count.objectives[1].tasks, [3]);
    }

    /// What the original crashes on changes nothing and says so: a change for
    /// a quest that is not in progress, and any record when the list was not
    /// read at login.
    #[test]
    fn an_update_the_original_cannot_take_is_dropped_with_a_warning() {
        let wolves = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[3])], &[]);
        let mut empty = QuestJournal {
            completed: vec![],
            active: Some(vec![]),
        };
        let lines = warnings(|| {
            empty.apply_update(&update(QUEST_UPDATE_CHANGE, 57, Some(wolves.clone())), None);
        });
        assert_eq!(empty.active, Some(vec![]));
        assert!(
            lines.len() == 1 && lines[0].contains("quest 57:"),
            "{lines:?}"
        );

        let mut unread = QuestJournal::default();
        let lines = warnings(|| {
            unread.apply_update(&update(QUEST_UPDATE_ADD, 57, Some(wolves)), None);
        });
        assert_eq!(unread.active, None);
        assert!(
            lines.len() == 1 && lines[0].contains("quest 57:"),
            "{lines:?}"
        );
    }

    /// A record with no time and no `questdata.txt` row is left out with one
    /// warning: quest 220 as our server sends it. A row, a time, or no table
    /// loaded at all, and it is taken.
    #[test]
    fn a_record_the_original_would_crash_on_is_left_out_with_a_warning() {
        let table = table();
        let no_row = active(220, &[], &[]);
        let timed = |time| ActiveQuest {
            quest_type: no_row.quest_type | QUEST_HAS_TIME,
            time_remain: Some(ServerTime { packed: time }),
            ..no_row.clone()
        };
        let ids = |record: &ActiveQuest, table: Option<&QuestTable>| {
            let mut journal = QuestJournal {
                completed: vec![],
                active: Some(vec![]),
            };
            let lines = warnings(|| {
                journal.apply_update(
                    &update(QUEST_UPDATE_ADD, record.ref_id, Some(record.clone())),
                    table,
                );
            });
            (journal.ids(QuestTab::InProgress), lines.len())
        };
        assert_eq!(ids(&no_row, Some(&table)), (vec![], 1));
        assert_eq!(ids(&timed(0xFFFF_FFFF), Some(&table)), (vec![], 1));
        assert_eq!(ids(&timed(60), Some(&table)), (vec![220], 0));
        assert_eq!(ids(&active(57, &[], &[]), Some(&table)), (vec![57], 0));
        assert_eq!(ids(&no_row, None), (vec![220], 0));
    }

    /// The same rule holds for the record CHARACTER_DATA sent at login.
    #[test]
    fn the_seed_leaves_out_a_record_the_original_would_crash_on() {
        let mut app = App::new();
        app.init_resource::<QuestJournal>()
            .init_resource::<QuestWindowState>()
            .insert_resource(crate::plugins::textdata::Tables {
                quest_table: ClientQuestTable::from_table(table()),
                ..Default::default()
            });
        app.world_mut().spawn((
            Player,
            CharacterInfo {
                active_quests: Some(vec![active(57, &[], &[]), active(220, &[], &[])]),
                ..default()
            },
        ));
        let lines = warnings(|| {
            app.world_mut()
                .run_system_once(seed_journal)
                .expect("seed_journal runs");
        });
        let journal = app.world().resource::<QuestJournal>();
        assert_eq!(journal.ids(QuestTab::InProgress), [57]);
        assert!(
            lines.len() == 1 && lines[0].contains("quest 220:"),
            "{lines:?}"
        );
    }

    #[test]
    fn a_quest_that_is_not_given_up_is_told() {
        let mut app = hud_app();
        let code = ABANDON_TALKING;
        app.world_mut()
            .write_message(QuestAbandonResponse::Refused { code });
        app.update();
        assert_eq!(refusals_told(&mut app), [Refusal::QuestAbandon(5)]);
    }

    /// In the real HUD, an update the server sent reaches the journal.
    #[test]
    fn a_quest_update_from_the_server_reaches_the_journal() {
        let mut app = hud_app();
        app.world_mut().resource_mut::<QuestJournal>().active = Some(vec![]);
        let wolves = active(57, &[("SN_CON_QNO_CH_GENARAL_1_01", &[0])], &[]);
        app.world_mut()
            .write_message(update(QUEST_UPDATE_ADD, 57, Some(wolves)));
        app.update();
        let journal = app.world().resource::<QuestJournal>();
        assert_eq!(journal.ids(QuestTab::InProgress), [57]);
    }
}
