//! Capture the Flag: a player registers for it at an NPC (0x74B2), and the server tells how it goes
//! (0x34B1) [F OpenVSRO, e404152d5].
//!
//! Idea: nothing of a match is kept here. What the server tells becomes words, the clock beside the
//! minimap, or the bar over who is at a flagpole.

use std::time::Duration;

use bevy::prelude::*;
use packets::agent::flagwar::{FlagWarNotice, FlagWarOffer, FlagWarRequest, FlagWarUpdate};

use crate::net::out::NetOut;
use crate::plugins::capes::OutfitChange;
use crate::plugins::hud::match_clock::MatchClock;
use crate::plugins::hud::npc_dialog::flag_war::ChooseFlagWar;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::net::news::NewsTeller;
use crate::plugins::player::Player;
use crate::plugins::teams::Team;
use crate::scenes::SceneState;

mod news;
#[cfg(test)]
mod tests;

/// For how long they fight.
const LENGTH: Duration = Duration::from_secs(20 * 60);
/// The seconds that it takes to get a flag off a flagpole, or on it.
const AT_FLAGPOLE: u8 = 5;

/// What the player asked for last. The server says yes without a word to what.
#[derive(Resource, Default)]
struct Asked(Option<FlagWarOffer>);

fn ask(mut chosen: MessageReader<ChooseFlagWar>, mut asked: ResMut<Asked>, out: NetOut) {
    for ChooseFlagWar(offer) in chosen.read() {
        asked.0 = Some(*offer);
        out.send(FlagWarRequest);
    }
}

fn tell(
    mut updates: MessageReader<FlagWarUpdate>,
    asked: Res<Asked>,
    player: Query<(&CharacterInfo, Option<&Team>), With<Player>>,
    mut teller: NewsTeller,
) {
    let (info, team) = player.single().ok().unzip();
    let hearer = news::Hearer {
        asked: asked.0,
        side: team.flatten().map(|team| team.0),
        world: info.and_then(world_of),
    };
    for news in updates.read().filter_map(|update| hearer.news(update)) {
        teller.tell(news);
    }
}

/// The game world that the player is in, without which copy of it that is.
fn world_of(info: &CharacterInfo) -> Option<u16> {
    info.extras.as_ref().map(|extras| extras.world as u16)
}

/// The clock may show another fight, and only its own end stops that one.
fn run_clock(
    mut updates: MessageReader<FlagWarUpdate>,
    player: Query<&CharacterInfo, With<Player>>,
    mut clock: ResMut<MatchClock>,
    mut is_ours: Local<bool>,
) {
    let own_world = player.single().ok().and_then(world_of);
    for update in updates.read() {
        let left = match update {
            FlagWarUpdate::Fights { world } if own_world == Some(*world) => Some(LENGTH),
            FlagWarUpdate::Notice {
                notice: FlagWarNotice::Clock { elapsed_ms },
            } => {
                let elapsed = Duration::from_millis(u64::from(*elapsed_ms));
                Some(LENGTH.saturating_sub(elapsed))
            }
            FlagWarUpdate::Over if *is_ours => None,
            _ => continue,
        };
        *is_ours = left.is_some();
        match left {
            Some(left) => clock.start(left),
            None => clock.stop(),
        }
    }
}

fn show_work(
    mut updates: MessageReader<FlagWarUpdate>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    for update in updates.read() {
        let FlagWarUpdate::AtFlagpole { unique_id } = update else {
            continue;
        };
        if let Some(who) = index.get(*unique_id) {
            let work = OutfitChange::new(AT_FLAGPOLE, None);
            commands.entity(who).try_insert(work);
        }
    }
}

#[derive(Default)]
pub struct FlagWarPlugin;

impl Plugin for FlagWarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Asked>().add_systems(
            Update,
            (ask, tell, run_clock, show_work).run_if(in_state(SceneState::GameWorld)),
        );
    }
}
