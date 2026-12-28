//! A tip in the system window every minute, for who has not turned them off.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;
use rand::seq::IndexedRandom;

use crate::plugins::hud::skill_window::model::SkillTreeRace;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::options_game::toggle_on;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// [F OpenVSRO, e404152d5]
const EVERY: Duration = Duration::from_secs(60);

/// `GameGuideCheckBox` of the options.
const ARE_WANTED: u16 = 2001;

pub struct TipsPlugin;

impl Plugin for TipsPlugin {
    fn build(&self, app: &mut App) {
        let in_the_game = in_state(SceneState::GameWorld);
        app.add_systems(
            Update,
            give_tip.run_if(in_the_game.and_then(on_timer(EVERY))),
        );
    }
}

/// Any of the tips for the country and the level of the character. The original goes by the
/// level it came into the game with [F OpenVSRO, e404152d5].
fn give_tip(
    options: Res<GameOptions>,
    tables: Res<Tables>,
    race: Res<SkillTreeRace>,
    progress: Res<PlayerProgress>,
    mut log: ResMut<SystemMessageLog>,
) {
    if !toggle_on(&options, ARE_WANTED) {
        return;
    }
    let country = match *race {
        SkillTreeRace::Chinese => 0,
        SkillTreeRace::European => 1,
    };
    let tips = tables.tips.of(country, progress.level);
    let tip = tips.choose(&mut rand::rng());
    if let Some(text) = tip.and_then(|key| tables.game_guide.text(key)) {
        log.tell(text);
    }
}
