//! The marks the server puts over the NPCs that have something to do with the
//! quests of the player (`0x30D6`, `0x30D7`). What they look like is up to
//! `hud::quest::signs`: a net system runs without a HUD (AGENTS.md).

use std::collections::{BTreeMap, HashSet};

use bevy::prelude::*;
use packets::agent::ingame::CharacterDataBegin;
use packets::agent::quest::{QuestMarkAdd, QuestMarkRemove};

/// The marks that are placed now, by the number the server gave each: the
/// unique id of the NPC and a `QUEST_MARK_*`.
#[derive(Resource, Default, Debug)]
pub struct QuestMarks(BTreeMap<u32, (u32, u8)>);

impl QuestMarks {
    /// The marked NPCs. One with several marks shows the first of them
    /// [F OpenVSRO, e404152d5].
    pub fn over_npcs(&self) -> impl Iterator<Item = (u32, u8)> + '_ {
        let mut seen = HashSet::new();
        let marks = self.0.values().copied();
        marks.filter(move |(npc, _)| seen.insert(*npc))
    }
}

/// A character that is loaded anew gets its marks anew.
fn forget_marks(mut loads: MessageReader<CharacterDataBegin>, mut marks: ResMut<QuestMarks>) {
    if loads.read().count() > 0 {
        marks.0.clear();
    }
}

fn on_quest_mark_add(mut added: MessageReader<QuestMarkAdd>, mut marks: ResMut<QuestMarks>) {
    for add in added.read() {
        if let Some(npc) = add.target_unique_id {
            marks.0.insert(add.mark_id, (npc, add.mark));
        }
    }
}

fn on_quest_mark_remove(
    mut removed: MessageReader<QuestMarkRemove>,
    mut marks: ResMut<QuestMarks>,
) {
    for remove in removed.read() {
        marks.0.remove(&remove.mark_id);
    }
}

/// Part of the networking core, as the marks come with the login, before any
/// HUD is up.
pub struct QuestMarkPlugin;

impl Plugin for QuestMarkPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<QuestMarks>().add_systems(
            Update,
            (forget_marks, on_quest_mark_add, on_quest_mark_remove).chain(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::quest::{QUEST_MARK_COMPLETE, QUEST_MARK_NEW};

    fn app() -> App {
        let mut app = App::new();
        app.add_message::<CharacterDataBegin>()
            .add_message::<QuestMarkAdd>()
            .add_message::<QuestMarkRemove>()
            .add_plugins(QuestMarkPlugin);
        app
    }

    fn add(app: &mut App, mark_id: u32, npc: Option<u32>, mark: u8) {
        app.world_mut().write_message(QuestMarkAdd {
            mark_id,
            flags: 0x82,
            mark,
            region: 25000,
            x: 1584,
            y: 0,
            z: 1407,
            target_unique_id: npc,
        });
    }

    fn shown(app: &mut App) -> Vec<(u32, u8)> {
        app.update();
        app.world().resource::<QuestMarks>().over_npcs().collect()
    }

    #[test]
    fn an_npc_shows_the_first_of_its_marks_until_it_is_removed() {
        let mut app = app();
        add(&mut app, 9, Some(243), QUEST_MARK_NEW);
        add(&mut app, 5, Some(243), QUEST_MARK_COMPLETE);
        add(&mut app, 7, Some(55), QUEST_MARK_NEW);
        add(&mut app, 8, None, QUEST_MARK_NEW);
        let both = [(243, QUEST_MARK_COMPLETE), (55, QUEST_MARK_NEW)];
        assert_eq!(shown(&mut app), both);

        for mark_id in [5, 0xdead] {
            app.world_mut().write_message(QuestMarkRemove { mark_id });
        }
        let left = [(55, QUEST_MARK_NEW), (243, QUEST_MARK_NEW)];
        assert_eq!(shown(&mut app), left);
    }

    #[test]
    fn a_character_that_loads_anew_has_only_its_new_marks() {
        let mut app = app();
        add(&mut app, 5, Some(243), QUEST_MARK_NEW);
        assert_eq!(shown(&mut app).len(), 1);

        app.world_mut().write_message(CharacterDataBegin);
        add(&mut app, 6, Some(55), QUEST_MARK_NEW);
        assert_eq!(shown(&mut app), [(55, QUEST_MARK_NEW)]);
    }
}
