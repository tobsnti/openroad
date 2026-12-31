//! What the server tells of a match, and what becomes of that for a player in its world.

use bevy::state::app::StatesPlugin;
use packets::agent::barena::ArenaSide;
use packets::agent::character_data::PlayerExtras;

use super::*;
use crate::net::connection::{AgentConnection, SilkroadConnection};
use crate::net::out::queued;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::entities::NetworkId;

const OWN_WORLD: u16 = 29;
const PLAYER: u32 = 7;

/// A player of the red side in the second copy of [`OWN_WORLD`].
fn red_player() -> App {
    let mut app = App::new();
    app.add_plugins(StatesPlugin)
        .insert_state(SceneState::GameWorld)
        .init_resource::<SystemMessageLog>()
        .init_resource::<MatchClock>()
        .init_resource::<NetworkEntities>()
        .add_message::<ChooseFlagWar>()
        .add_message::<FlagWarUpdate>()
        .add_plugins(FlagWarPlugin);
    let extras = PlayerExtras {
        world: 2 << 16 | u32::from(OWN_WORLD),
        ..default()
    };
    let info = CharacterInfo {
        extras: Some(extras),
        ..default()
    };
    let world = app.world_mut();
    let (connection, _) = SilkroadConnection::loopback();
    world.spawn((connection, AgentConnection));
    world.spawn((Player, NetworkId(PLAYER), info, Team(ArenaSide::A)));
    app
}

fn noted(notice: FlagWarNotice) -> FlagWarUpdate {
    FlagWarUpdate::Notice { notice }
}

/// What the player reads then.
fn reads(app: &mut App, update: FlagWarUpdate) -> Vec<String> {
    let seen = app.world().resource::<SystemMessageLog>().pushed();
    app.world_mut().write_message(update);
    app.update();
    let log = app.world().resource::<SystemMessageLog>();
    log.after(seen).map(|line| line.text.clone()).collect()
}

/// The server says yes to both with the same word.
#[test]
fn who_asked_reads_what_the_yes_is_for() {
    let mut app = red_player();
    for (offer, words) in [
        (
            FlagWarOffer::Register,
            "Match registration has been accepted.",
        ),
        (
            FlagWarOffer::Withdraw,
            "Match registration has been cancelled.",
        ),
    ] {
        app.world_mut().write_message(ChooseFlagWar(offer));
        app.update();
        let sent = queued::<AgentConnection>(app.world_mut());
        assert_eq!(sent, [(0x74B2, vec![])]);
        assert_eq!(reads(&mut app, noted(FlagWarNotice::Done)), [words]);
    }
}

#[test]
fn each_side_reads_of_the_flag_and_the_key_what_is_for_it() {
    let mut app = red_player();
    let placed = |side| FlagWarNotice::FlagPlaced {
        side,
        by: "Hero".into(),
    };
    let found = |side| FlagWarNotice::KeyFound {
        zone: 1,
        side,
        by: "Hero".into(),
    };
    let lost = "Opponent team has attached the flag to the flagpole. You need to bring back the \
                flag from the opponent camp.";
    let opened = "[Hero] has obtained the key and the door has opened. Please obtain the flag.";
    let [red, blue] = [ArenaSide::A, ArenaSide::B];
    for (notice, words) in [
        (
            placed(red),
            Some("[Hero] has attached the flag to the flagpole."),
        ),
        (placed(blue), Some(lost)),
        (found(red), Some(opened)),
        (found(blue), None),
    ] {
        let read = reads(&mut app, noted(notice));
        assert_eq!(read, Vec::from_iter(words));
    }
}

/// The server tells everybody of each match that begins.
#[test]
fn the_clock_runs_for_the_match_of_the_own_world() {
    let mut app = red_player();
    let mut left = |update| {
        reads(&mut app, update);
        let clock = app.world().resource::<MatchClock>();
        clock.left().map(|left| left.as_secs())
    };
    let world = OWN_WORLD;
    let clock = FlagWarNotice::Clock { elapsed_ms: 60_000 };
    assert_eq!(left(FlagWarUpdate::Fights { world: world + 1 }), None);
    assert_eq!(left(FlagWarUpdate::Fights { world }), Some(20 * 60));
    assert_eq!(left(noted(clock)), Some(19 * 60));
    assert_eq!(left(FlagWarUpdate::Over), None);
}

/// It shows a fight of the Battle Arena too, which goes on.
#[test]
fn the_end_of_a_match_leaves_the_clock_of_another_fight() {
    let mut app = red_player();
    let hour = Duration::from_secs(60 * 60);
    app.world_mut().resource_mut::<MatchClock>().start(hour);
    reads(&mut app, FlagWarUpdate::Over);
    assert_eq!(app.world().resource::<MatchClock>().left(), Some(hour));
}

#[test]
fn who_works_at_a_flagpole_has_the_bar_of_a_change() {
    let mut app = red_player();
    let unique_id = PLAYER;
    reads(&mut app, FlagWarUpdate::AtFlagpole { unique_id });
    let world = app.world_mut();
    let mut at_work = world.query_filtered::<&NetworkId, With<OutfitChange>>();
    assert_eq!(at_work.single(world).expect("one bar").0, PLAYER);
}
