//! What the EXP bar tells under the pointer: the EXP of this level, what is left of it, and how
//! fast it has come lately. The bar itself has the percentage alone. **Ours**, with our words.

use std::collections::VecDeque;

use bevy::prelude::*;
use packets::agent::prelude::ReceiveExperience;
use sro_ui::tooltip::{TipLine, TipText, Tooltip, TooltipSource};

use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::hud::underbar::ui::UbExpText;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The EXP of so many seconds make the pace: long enough that one monster does not change it
/// much, short enough that it is that of the place where the player fights now.
const LATELY: f64 = 600.0;
/// Sooner after the first EXP than this nobody can tell a pace.
const SOONEST: f64 = 60.0;
/// The pace falls while no EXP comes. The bubble is built anew for that, so not in each frame.
const REFRESH: f64 = 10.0;

/// The EXP that came lately, and since when it comes.
#[derive(Default)]
pub struct Pace {
    gains: VecDeque<(f64, i64)>,
    since: f64,
}

impl Pace {
    fn add(&mut self, now: f64, exp: i64) {
        if self.gains.is_empty() {
            self.since = now;
        }
        self.gains.push_back((now, exp));
    }

    /// EXP per hour; none where there is no telling, or where a death took more than came.
    fn per_hour(&mut self, now: f64) -> Option<f64> {
        while self.gains.front().is_some_and(|(at, _)| now - at > LATELY) {
            self.gains.pop_front();
        }
        let seconds = (now - self.since).min(LATELY);
        let exp: i64 = self.gains.iter().map(|(_, exp)| exp).sum();
        (seconds >= SOONEST && exp > 0).then(|| exp as f64 / seconds * 3600.0)
    }
}

/// The lines for `exp` of `need` in `level`. A server with rates of its own may want less than
/// our table says, or more.
fn lines(level: u8, exp: u64, need: Option<u64>, per_hour: Option<f64>) -> Vec<String> {
    let have = format_thousands(exp);
    let Some(need) = need.filter(|need| *need > 0) else {
        return vec![format!("EXP {have}")];
    };
    let percent = |exp: f64| exp / need as f64 * 100.0;
    let share = percent(exp as f64).min(100.0);
    let left = format_thousands(need.saturating_sub(exp));
    let mut lines = vec![
        format!("EXP {have} / {} ({share:.2}%)", format_thousands(need)),
        format!("{left} to level {}", u16::from(level) + 1),
    ];
    lines.extend(per_hour.map(|exp| format!("{:.1}% per hour lately", percent(exp))));
    lines
}

pub fn update_exp_tip(
    mut gained: MessageReader<ReceiveExperience>,
    came_in: Query<(), (With<Player>, Added<CharacterInfo>)>,
    (progress, tables, time): (Res<PlayerProgress>, Res<Tables>, Res<Time>),
    bars: Query<(Entity, Option<&TooltipSource>), With<UbExpText>>,
    mut pace: Local<Pace>,
    mut told: Local<f64>,
    mut commands: Commands,
) {
    let now = time.elapsed_secs_f64();
    if !came_in.is_empty() {
        *pace = Pace::default();
    }
    for gain in gained.read().filter(|gain| gain.experience != 0) {
        pace.add(now, gain.experience);
    }
    let Ok((bar, shown)) = bars.single() else {
        return;
    };
    if shown.is_some() && !progress.is_changed() && now - *told < REFRESH {
        return;
    }
    *told = now;
    let need = tables.level_data.max_exp(progress.level);
    let words = lines(
        progress.level,
        progress.exp_offset,
        need,
        pace.per_hour(now),
    );
    let line = |words| TipLine {
        text: TipText::Plain(words),
        color: None,
    };
    let tip = TooltipSource(Tooltip {
        lines: words.into_iter().map(line).collect(),
    });
    if shown != Some(&tip) {
        commands.entity(bar).insert(tip);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::assets::textdata::leveldata::LevelData;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientLevelData;

    #[test]
    fn the_pace_is_that_of_the_last_minutes() {
        let mut pace = Pace::default();
        assert_eq!(pace.per_hour(1000.0), None);
        pace.add(1000.0, 50);
        pace.add(1030.0, 50);
        assert_eq!(pace.per_hour(1059.0), None, "too soon");
        assert_eq!(pace.per_hour(1100.0), Some(3600.0));
        // the first 50 are too long ago
        assert_eq!(pace.per_hour(1620.0), Some(300.0));
        assert_eq!(pace.per_hour(1700.0), None);
        // a new start
        pace.add(5000.0, 100);
        assert_eq!(pace.per_hour(5100.0), Some(3600.0));
        pace.add(5100.0, -500);
        assert_eq!(pace.per_hour(5100.0), None, "a death took more");
    }

    #[test]
    fn the_lines_say_what_is_left() {
        let all = lines(17, 86_655, Some(161_798), Some(16_179.8));
        let want = [
            "EXP 86,655 / 161,798 (53.56%)",
            "75,143 to level 18",
            "10.0% per hour lately",
        ];
        assert_eq!(all, want);
        assert_eq!(lines(17, 5, Some(161_798), None).len(), 2);
        assert_eq!(lines(140, 5, None, Some(9.0)), ["EXP 5"]);
    }

    #[test]
    fn the_bar_has_the_tooltip_and_it_follows_the_exp() {
        let mut app = hud_app();
        let data = LevelData {
            exp: HashMap::from([(17, 1000)]),
            ..default()
        };
        let world = app.world_mut();
        world.resource_mut::<Tables>().level_data = ClientLevelData::from_data(data);
        let mut first = |exp_offset: u64| {
            *app.world_mut().resource_mut::<PlayerProgress>() = PlayerProgress {
                level: 17,
                exp_offset,
                ..default()
            };
            app.update();
            let world = app.world_mut();
            let mut tips = world.query_filtered::<&TooltipSource, With<UbExpText>>();
            tips.single(world).expect("one bar").0.lines[0].text.clone()
        };
        let plain = |words: &str| TipText::Plain(words.into());
        assert_eq!(first(250), plain("EXP 250 / 1,000 (25.00%)"));
        assert_eq!(first(500), plain("EXP 500 / 1,000 (50.00%)"));
    }
}
