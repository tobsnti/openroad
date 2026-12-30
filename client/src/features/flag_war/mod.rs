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
use crate::plugins::hud::way_back::WayBack;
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
/// For how long who falls waits for the way back. The original client counts ten seconds, but its
/// server takes thirty.
const WAIT: Duration = Duration::from_secs(30);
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

type Own<'a> = (Option<&'a CharacterInfo>, Option<&'a Team>);

/// Everybody hears how the matches go, but only who is in the world of one is told what to do
/// there.
fn tell(
    mut updates: MessageReader<FlagWarUpdate>,
    asked: Res<Asked>,
    player: Query<Own, With<Player>>,
    mut teller: NewsTeller,
) {
    let (info, team) = player.single().unwrap_or_default();
    let hearer = news::Hearer {
        asked: asked.0,
        side: team.map(|team| team.0),
        world: world_of(info),
    };
    for update in updates.read() {
        if let Some(news) = hearer.news(update) {
            teller.tell(news);
        }
    }
}

/// The game world that the player is in, without which copy of it that is.
fn world_of(info: Option<&CharacterInfo>) -> Option<u16> {
    let extras = info.and_then(|info| info.extras.as_ref())?;
    Some(extras.world as u16)
}

fn run_clock(
    mut updates: MessageReader<FlagWarUpdate>,
    player: Query<&CharacterInfo, With<Player>>,
    mut clock: ResMut<MatchClock>,
    mut way_back: ResMut<WayBack>,
    mut runs: Local<bool>,
) {
    let mut start = |clock: &mut MatchClock, left| {
        clock.start(left);
        *runs = true;
    };
    for update in updates.read() {
        match update {
            FlagWarUpdate::Fights { world } if world_of(player.single().ok()) == Some(*world) => {
                start(&mut clock, LENGTH);
            }
            FlagWarUpdate::Notice {
                notice: FlagWarNotice::Clock { elapsed_ms },
            } => {
                let elapsed = Duration::from_millis(u64::from(*elapsed_ms));
                start(&mut clock, LENGTH.saturating_sub(elapsed));
            }
            FlagWarUpdate::Notice {
                notice: FlagWarNotice::BackToCamp,
            } => way_back.starts_in(WAIT),
            _ => {}
        }
    }
}
