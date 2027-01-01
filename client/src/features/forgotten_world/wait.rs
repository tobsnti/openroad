//! How long the player waits until it may go into another copy of worlds that belong together
//! (0x320C).
//!
//! Idea: the original shows such a wait among the buffs, with the picture and the words that
//! `groupworld_config_forclient.txt` has for the group of the worlds. A group that is not there
//! has no sign [F OpenVSRO, e404152d5].

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use packets::agent::wait::WaitUpdate;
use sro_textdata::media_path;

use crate::plugins::textdata::Tables;

/// By the groups of the worlds.
#[derive(Resource, Default)]
pub struct WorldWaits(BTreeMap<u32, WorldWait>);

pub struct WorldWait {
    lasts: Duration,
    /// By the time of the app.
    ends: Duration,
}

impl WorldWaits {
    /// The groups for whose worlds the player still waits at `now`.
    pub fn running(&self, now: Duration) -> impl Iterator<Item = u32> + '_ {
        let running = self
            .0
            .iter()
            .filter(move |(_, wait)| !wait.left(now).is_zero());
        running.map(|(group, _)| *group)
    }

    pub fn get(&self, group: u32) -> Option<&WorldWait> {
        self.0.get(&group)
    }
}

impl WorldWait {
    pub fn left(&self, now: Duration) -> Duration {
        self.ends.saturating_sub(now)
    }

    pub fn part_left(&self, now: Duration) -> f32 {
        self.left(now).div_duration_f32(self.lasts).min(1.0)
    }

    /// How long it still is, in hours, minutes and seconds as the original has it.
    pub fn time_left(&self, now: Duration, tables: &Tables) -> String {
        let text = |key, english| tables.ui_strings.get_or(key, english);
        let left = self.left(now).as_secs();
        format!(
            "{}: {} {} {} {} {} {}",
            text("UIIT_STT_REMAIN_TIME", "Remaining time"),
            left / 3600,
            text("PARAM_HOUR", "Hour"),
            left / 60 % 60,
            text("PARAM_MINUTE", "Minute"),
            left % 60,
            text("PARAM_SECOND", "Second"),
        )
    }
}

/// What the table says under `key` of a group.
fn setting<'a>(tables: &'a Tables, group: u32, key: &str) -> Option<&'a str> {
    let mut rows = tables.world_groups.rows().iter();
    let row = rows.find(|row| u32::from(row.group) == group && row.key == key)?;
    Some(&row.value)
}

pub fn icon(tables: &Tables, group: u32) -> Option<String> {
    setting(tables, group, "TIMEDJOB_ICONURL_FORCLIENT").map(media_path)
}

/// The name of the wait, and what it means.
pub fn words(tables: &Tables, group: u32) -> [String; 2] {
    let keys = [
        "TIMEDJOB_SUBJECT_FORCLIENT",
        "TIMEDJOB_EXPANATION_FORCLIENT",
    ];
    keys.map(|key| {
        let text = setting(tables, group, key).unwrap_or_default();
        tables.ui_strings.get_or(text, text).to_string()
    })
}

/// 0x320C.
pub(super) fn hear(
    mut updates: MessageReader<WaitUpdate>,
    time: Res<Time>,
    tables: Res<Tables>,
    mut waits: ResMut<WorldWaits>,
) {
    for update in updates.read() {
        let WaitUpdate::Worlds { group, seconds } = *update else {
            continue;
        };
        let minutes = setting(&tables, group, "TIMEDJOB_COOL_TIME_FORCLIENT");
        let minutes = minutes.and_then(|minutes| minutes.parse::<u64>().ok());
        let (Some(minutes), Ok(seconds)) = (minutes, u64::try_from(seconds)) else {
            continue;
        };
        let lasts = Duration::from_secs(60 * minutes);
        let ends = time.elapsed() + Duration::from_secs(seconds);
        waits.0.insert(group, WorldWait { lasts, ends });
    }
}

pub(super) fn forget(mut waits: ResMut<WorldWaits>) {
    *waits = WorldWaits::default();
}

#[cfg(test)]
mod tests {
    use bevy::picking::hover::Hovered;
    use bevy::time::TimeUpdateStrategy;
    use sro_textdata::Table;

    use super::*;
    use crate::plugins::hud::magic_state_board::{BuffIcon, GaugeSource};
    use crate::plugins::hud::skill_window::ui::{
        SkillTooltipDesc, SkillTooltipReqs, SkillTooltipTitle,
    };
    use crate::plugins::hud::window_smoke::hud_app;

    /// As in the player's own file, but for the keys of the two texts.
    const GROUPS: &str = "1\tTIMEDJOB_COOL_TIME_FORCLIENT\t300\n\
                          1\tTIMEDJOB_ICONURL_FORCLIENT\ticon\\item\\etc\\teleprot_hole.ddj\n\
                          1\tTIMEDJOB_EXPANATION_FORCLIENT\tMEANING\n\
                          1\tTIMEDJOB_SUBJECT_FORCLIENT\tNAME\n";

    /// Through the whole HUD. The worlds of group 2 are in no table.
    ///
    /// Witness: the board of the states in the client [F OpenVSRO, e404152d5]. There is no
    /// capture.
    #[test]
    fn the_wait_for_the_next_world_has_a_sign_until_it_is_over() {
        let mut app = hud_app();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        let world = app.world_mut();
        world.resource_mut::<Tables>().world_groups = Table::parse(GROUPS).expect("rows");
        for group in [1, 2] {
            let seconds = 9_000;
            world.write_message(WaitUpdate::Worlds { group, seconds });
        }
        app.update();
        app.update();

        let world = app.world_mut();
        let now = world.resource::<Time>().elapsed();
        let waits = world.resource::<WorldWaits>();
        assert_eq!(waits.running(now).collect::<Vec<_>>(), [1]);
        assert_eq!(waits.get(1).map(|wait| wait.part_left(now)), Some(0.5));
        assert_eq!(waits.running(now + Duration::from_secs(9_000)).count(), 0);
        let picture = icon(world.resource::<Tables>(), 1);
        let hole = "media://icon/item/etc/teleprot_hole.ddj";
        assert_eq!(picture.as_deref(), Some(hole));

        let mut signs = world.query::<(Entity, &BuffIcon)>();
        let (sign, shown) = signs.single(world).expect("one sign");
        assert!(shown.0 == GaugeSource::WorldWait(1));
        world.entity_mut(sign).insert(Hovered(true));
        app.update();
        let world = app.world_mut();
        assert_eq!(text::<SkillTooltipTitle>(world), "NAME");
        assert_eq!(text::<SkillTooltipDesc>(world), "MEANING");
        let mut lines = world.query_filtered::<&Children, With<SkillTooltipReqs>>();
        let line = lines.single(world).expect("the hint has lines")[0];
        let line = &world.get::<Text>(line).expect("a line of text").0;
        assert_eq!(line, "Remaining time: 2 Hour 30 Minute 0 Second");
    }

    fn text<Of: Component>(world: &mut World) -> String {
        let mut texts = world.query_filtered::<&Text, With<Of>>();
        texts.single(world).expect("one text").0.clone()
    }
}
