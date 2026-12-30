//! What the client does by itself for a player and academies. Who is new in the game and in none has
//! a mark at the edge of the screen (`CIFEventGuideSecond`), and a press on it opens the board where
//! academies look for members. Who comes into one sees its window, and the help book has a hint for
//! that [F OpenVSRO, e404152d5].

use std::ops::RangeInclusive;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use sro_ui::sound::UiSound;

use super::matching::model::Matching;
use super::AcademyWindowState;
use crate::plugins::hud::edge_marks::{mark, EdgeMarks};
use crate::plugins::hud::hints::{Ask, Kind};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::academy::{AcademyRoster, Membership};
use crate::scenes::loading_screen::LoadingProgress;

const ART: [&str; 2] = [
    "media://icon/etc/wintereventguide_1.ddj",
    "media://icon/etc/wintereventguide_2.ddj",
];

/// The levels of a new player [F OpenVSRO, e404152d5]. It has level 0 until the server names it.
const NEW: RangeInclusive<u8> = 1..=39;

#[derive(Component)]
pub struct AcademyMark;

/// Who founds an academy or enters one sees its window. The board has no entry of one that is over.
pub fn on_membership(
    mut changes: MessageReader<Membership>,
    mut window: ResMut<AcademyWindowState>,
    mut board: ResMut<Matching>,
) {
    for change in changes.read() {
        match change {
            Membership::Founded | Membership::Entered => window.open = true,
            Membership::Over => board.own = None,
        }
    }
}

/// The mark comes to a new player with the world, and to one of any level that enters an academy or
/// is in it no more. It stays until the player leaves the world.
pub fn light_mark(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    (roster, vitals): (Res<AcademyRoster>, Res<PlayerVitals>),
    mut changes: MessageReader<Membership>,
    loading: Query<(), With<LoadingProgress>>,
    marks: Query<(), With<AcademyMark>>,
    rows: Query<Entity, With<EdgeMarks>>,
    mut sounds: MessageWriter<UiSound>,
) {
    let mut lights = false;
    for change in changes.read() {
        lights |= *change != Membership::Founded;
    }
    // The server names the academy of a member while the world still loads.
    lights |= loading.is_empty() && roster.0.is_none() && NEW.contains(&vitals.level);
    if !lights || !marks.is_empty() {
        return;
    }
    let Some(row) = rows.iter().next() else {
        return;
    };
    commands
        .spawn((
            AcademyMark,
            Name::from("Academy Mark"),
            mark(&asset_server, ART),
            ChildOf(row),
        ))
        .observe(
            |_: On<Activate>, mut board: ResMut<Matching>, mut ask: Ask| {
                board.open = true;
                ask.hint(Kind::Other, "6");
            },
        );
    sounds.write(UiSound {
        handle: "SND_QUEST",
        source: Entity::PLACEHOLDER,
    });
}

pub fn hint_at_window(window: Res<AcademyWindowState>, mut ask: Ask) {
    if window.is_changed() && window.open {
        ask.hint(Kind::Window, "77");
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use packets::agent::academy::{
        AcademyCreationResponse, AcademyEntry, AcademyUpdate, ACADEMY_LEADER,
    };
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::eventguide::HintRow;
    use crate::assets::textdata::gameguide::GuideIndex;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::window_smoke::{hud_app, reached};
    use crate::plugins::net::academy::tests::{academy, member};
    use crate::plugins::textdata::{ClientGameGuide, ClientHints, Tables};
    use crate::scenes::loading_screen::spawn_loading_chrome;

    /// The whole HUD with a server. The mark and the window have a hint of their own.
    fn game(level: u8) -> (App, TcpStream) {
        let rows = "1\t-\t-\t8\t77\t0\t50022\n1\t-\t-\t9\t6\t0\t50023\n";
        let book = "1\t50000\tHints\t0\t6\t\t\n\
                    1\t50022\tWindow\t1\t50000\t\t\n\
                    1\t50023\tMark\t1\t50000\t\t\n";
        let mut app = hud_app();
        let (connection, server) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let mut tables = app.world_mut().resource_mut::<Tables>();
        let rows = Table::<HintRow>::parse(rows).unwrap().into_rows();
        tables.hints = ClientHints::from_rows(rows);
        tables.game_guide = ClientGameGuide::from_index(GuideIndex::parse(book).unwrap());
        app.world_mut().resource_mut::<PlayerVitals>().level = level;
        (app, server)
    }

    fn marks(app: &mut App) -> Vec<Entity> {
        let mut marks = app
            .world_mut()
            .query_filtered::<Entity, With<AcademyMark>>();
        marks.iter(app.world()).collect()
    }

    fn hear(app: &mut App, packet: impl Message) {
        app.world_mut().write_message(packet);
        app.update();
        app.update();
    }

    fn window_is_open(app: &App) -> bool {
        app.world().resource::<AcademyWindowState>().open
    }

    /// The topics that the client has asked for, by their place in the category.
    fn asked(server: &mut TcpStream) -> Vec<u32> {
        let bodies = reached(server, 0x70EA).into_iter();
        let flags = bodies.map(|body| u64::from_le_bytes(body.try_into().unwrap()));
        flags.map(u64::trailing_zeros).collect()
    }

    #[test]
    fn a_new_player_in_no_academy_has_the_mark_once_the_world_shows() {
        let (mut app, _server) = game(0);
        let world = app.world_mut();
        let assets = world.resource::<AssetServer>().clone();
        let mut commands = world.commands();
        let mut screen = commands.spawn_empty();
        screen.with_children(|screen| spawn_loading_chrome(screen, &assets, true));
        let screen = screen.id();
        world.flush();

        let marks_at = |app: &mut App, level, roster| {
            app.world_mut().resource_mut::<PlayerVitals>().level = level;
            app.insert_resource(AcademyRoster(roster));
            app.update();
            marks(app).len()
        };
        assert_eq!(marks_at(&mut app, 39, None), 0, "the world loads");
        app.world_mut().despawn(screen);
        assert_eq!(marks_at(&mut app, 0, None), 0, "no level is known yet");
        assert_eq!(marks_at(&mut app, 40, None), 0);
        assert_eq!(marks_at(&mut app, 39, Some(academy(Vec::new()))), 0);
        assert_eq!(marks_at(&mut app, 39, None), 1);
        assert_eq!(marks_at(&mut app, 40, None), 1, "it stays");
    }

    #[test]
    fn a_press_on_the_mark_opens_the_board() {
        let (mut app, mut server) = game(1);
        app.update();
        let entity = marks(&mut app)[0];
        app.world_mut().trigger(Activate { entity });
        app.update();
        assert!(app.world().resource::<Matching>().open);
        assert_eq!(asked(&mut server), [22]);
    }

    #[test]
    fn who_comes_into_an_academy_sees_its_window() {
        let (mut app, mut server) = game(60);
        let own = academy(vec![member(1, "Me", ACADEMY_LEADER)]);
        hear(
            &mut app,
            AcademyCreationResponse {
                result: 1,
                academy: Some(own.clone()),
                error_code: None,
                seconds_left: None,
            },
        );
        assert!(window_is_open(&app) && marks(&mut app).is_empty());
        assert_eq!(asked(&mut server), [21]);

        app.world_mut().resource_mut::<AcademyWindowState>().open = false;
        hear(&mut app, AcademyUpdate::Disbanded);
        assert!(!window_is_open(&app));
        assert_eq!(marks(&mut app).len(), 1);

        let entry = AcademyEntry {
            result: 1,
            academy: Some(own),
            error_code: None,
        };
        hear(&mut app, AcademyUpdate::Entered { entry });
        assert!(window_is_open(&app));
        assert_eq!(marks(&mut app).len(), 1);
    }
}
