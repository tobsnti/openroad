use std::net::TcpStream;
use std::time::Duration;

use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use packets::agent::academy::{
    ACADEMY_APPRENTICE as APPRENTICE, ACADEMY_GUARDIAN as GUARDIAN, ACADEMY_LEADER as LEADER,
};
use packets::agent::academy_match::{
    AcademyMatchDeleteResponse, AcademyMatchJoinAck, AcademyMatchJoinNotify,
    AcademyMatchListResponse,
};
use packets::judge::decode_exact_as;

use super::boxes::{EntryBox, JoinBox, TitleField};
use super::model::Matching;
use super::ui::{BoardButton, MatchingWindow, Rows, Scrolled, WaitBox};
use super::ui::{ROW_FILE, WAIT_FILE, WINDOW_FILE};
use crate::net::connection::{AgentConnection, SilkroadConnection};
use crate::plugins::hud::academy::circles::Circle;
use crate::plugins::hud::modal_dialog;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::window_smoke::{hud_app, plant_tree, reached};
use crate::plugins::net::academy::tests::{academy, member};
use crate::plugins::net::academy::AcademyRoster;

/// The board as a player has opened it, and the server's end of its connection.
fn board(own: &str, level: u8, roles: &[u8]) -> (App, TcpStream) {
    let mut app = hud_app();
    let window = [
        15, 16, 18, 19, 20, 25, 45, 46, 55, 56, 60, 61, 62, 63, 65, 66, 67,
    ];
    plant_tree(&mut app, WINDOW_FILE, &window.map(|id| ("PART", id)));
    plant_tree(&mut app, WAIT_FILE, &[5, 11].map(|id| ("PART", id)));
    let cells: Vec<_> = (10..=18).map(|id| ("CELL", id)).collect();
    plant_tree(&mut app, ROW_FILE, &cells);
    let (connection, server) = SilkroadConnection::loopback();
    let world = app.world_mut();
    world.spawn((connection, AgentConnection));
    let mut vitals = world.resource_mut::<PlayerVitals>();
    (vitals.name, vitals.level) = (own.into(), level);
    let members = roles.iter().zip(1..).map(|(&role, id)| match role {
        LEADER => member(id, "Master", role),
        _ => member(id, &format!("Member{id}"), role),
    });
    let members: Vec<_> = members.collect();
    let roster = (!members.is_empty()).then(|| academy(members));
    world.insert_resource(AcademyRoster(roster));
    world.resource_mut::<Matching>().open = true;
    app.update();
    (app, server)
}

/// A page with these numbers, whom they look for, and the leaders.
fn page(entries: &[(u32, u8, &str)]) -> AcademyMatchListResponse {
    let mut wire = vec![1, 1, 0, entries.len() as u8];
    for (number, seeks, leader) in entries {
        let length = [leader.len() as u8, 0];
        for part in [
            &number.to_le_bytes()[..],
            &[9, 0, 0, 0, *seeks],
            b"\x04\0Join",
            // when, its level now and once, and its model
            &[0, 0, 0, 0, 60, 62, 0x73, 7, 0, 0],
            &length,
            leader.as_bytes(),
            // graduates, the honor rank, guardians and apprentices
            &[5, 0, 0, 0, 2, 1, 0, 0, 0, 4, 0, 0, 0],
        ] {
            wire.extend_from_slice(part);
        }
    }
    decode_exact_as(&wire).expect("a page")
}

fn hear(app: &mut App, packet: impl Message) {
    app.world_mut().write_message(packet);
    app.update();
}

fn press(app: &mut App, button: BoardButton) {
    let world = app.world_mut();
    let mut buttons = world.query::<(Entity, &BoardButton)>();
    let mut buttons = buttons.iter(world).filter(|(_, other)| **other == button);
    let (entity, _) = buttons.next().expect("the button is there");
    world.trigger(Activate { entity });
    app.update();
}

fn answer(app: &mut App, confirms: bool) {
    modal_dialog::press(app.world_mut(), confirms);
    app.update();
}

fn count<C: Component>(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&C>().iter(world).count()
}

/// The numbers of the entries in the rows below `C`.
fn numbers<C: Component>(app: &mut App) -> Vec<u32> {
    let world = app.world_mut();
    let mut rows = world.query::<(&BoardButton, &ChildOf)>();
    let rows = rows.iter(world).filter_map(|(button, row)| match button {
        BoardButton::Pick(number) => world.get::<C>(row.parent()).and(*number),
        _ => None,
    });
    rows.collect()
}

#[test]
fn the_own_entry_stays_above_the_others() {
    let (mut app, mut server) = board("Master", 60, &[LEADER]);
    assert_eq!(reached(&mut server, 0x747D), [[0]], "the first page");
    hear(
        &mut app,
        page(&[(7, 1, "Master"), (3, 2, "Other"), (7, 1, "Master")]),
    );
    assert_eq!(numbers::<Rows>(&mut app), [7]);
    assert_eq!(numbers::<Scrolled>(&mut app), [3]);
    let world = app.world_mut();
    let texts: Vec<_> = world.query::<&Text>().iter(world).collect();
    for shown in ["7", "60(62)", "CHN", "Master", "Join", "5", "6/8", "(2)"] {
        assert!(texts.iter().any(|text| text.0 == shown), "{shown}");
    }

    // a member who does not lead has no entry of its own
    let (mut app, _server) = board("Member2", 60, &[LEADER, GUARDIAN]);
    hear(
        &mut app,
        page(&[(7, 1, "Master"), (3, 2, "Other"), (7, 1, "Master")]),
    );
    assert!(numbers::<Rows>(&mut app).is_empty());
    assert_eq!(numbers::<Scrolled>(&mut app), [3, 7]);
}

#[test]
fn a_button_waits_until_it_can_do_something() {
    use BoardButton::{Change, Delete, Join, Refresh, Search, Whisper, Write};
    let own: &[_] = &[(7, 1, "Master"), (3, 2, "Other")];
    let others: &[_] = &[(3, 2, "Other")];
    let full = [&[LEADER, GUARDIAN, GUARDIAN][..], &[APPRENTICE; 5]].concat();
    for (name, level, roles, entries, free) in [
        (
            "Master",
            60,
            &[LEADER][..],
            own,
            &[Whisper, Change, Delete][..],
        ),
        ("Master", 60, &[LEADER], others, &[Whisper, Write]),
        ("Master", 60, &full, others, &[Whisper]),
        ("Member2", 60, &[LEADER, GUARDIAN], others, &[Whisper]),
        ("Master", 59, &[LEADER], others, &[Join, Whisper]),
        ("Nobody", 59, &[], others, &[Join, Whisper]),
        ("Nobody", 60, &[], others, &[Whisper]),
    ] {
        let (mut app, _server) = board(name, level, roles);
        hear(&mut app, page(entries));
        press(&mut app, BoardButton::Pick(Some(3)));
        app.update();
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<&BoardButton, Without<InteractionDisabled>>();
        let is_free: Vec<_> = buttons.iter(world).copied().collect();
        for button in [Join, Whisper, Write, Change, Delete, Search, Refresh] {
            let expected = free.contains(&button) || matches!(button, Search | Refresh);
            let told = format!("{name} at {level}: {button:?}");
            assert_eq!(is_free.contains(&button), expected, "{told}");
        }
    }
}

/// Who asked to join waits for the leader, and no longer than that one has time.
#[test]
fn the_window_waits_with_the_player() {
    let (mut app, mut server) = board("Nobody", 20, &[]);
    hear(&mut app, page(&[(3, 2, "Other")]));
    for answered in [true, false] {
        press(&mut app, BoardButton::Pick(Some(3)));
        press(&mut app, BoardButton::Join);
        assert_eq!(reached(&mut server, 0x747E), [[3, 0, 0, 0]]);
        app.update();
        assert_eq!(count::<WaitBox>(&mut app), 1);
        if answered {
            let no = AcademyMatchJoinAck {
                result: 1,
                answer: Some(0),
                error_code: None,
            };
            hear(&mut app, no);
        } else {
            let frame = Duration::from_millis(250);
            app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
            for _ in 0..=60 {
                app.update();
            }
        }
        app.update();
        assert_eq!(count::<WaitBox>(&mut app), 0, "{answered}");
    }
    app.world_mut().resource_mut::<Matching>().open = false;
    app.update();
    assert_eq!(count::<MatchingWindow>(&mut app), 0);
}

#[test]
fn the_leader_writes_an_entry_and_changes_it() {
    let (mut app, mut server) = board("Master", 60, &[LEADER, GUARDIAN, GUARDIAN]);
    let write = |app: &mut App, title: &str, seeks: u8| {
        let world = app.world_mut();
        let mut circles = world.query::<(Entity, &Circle)>();
        let circle = circles.iter(world).find(|(_, circle)| circle.0 == seeks);
        let entity = circle.expect("a circle").0;
        world.trigger(Activate { entity });
        let mut fields = world.query_filtered::<&mut EditableText, With<TitleField>>();
        *fields.single_mut(world).unwrap() = EditableText::new(title);
        answer(app, true);
    };
    press(&mut app, BoardButton::Write);
    write(&mut app, " ", 1);
    assert_eq!(count::<EntryBox>(&mut app), 1, "it needs a title");
    write(&mut app, "Join", 2);
    assert_eq!(count::<EntryBox>(&mut app), 0, "there is no room");
    assert!(reached(&mut server, 0x747A).is_empty());
    press(&mut app, BoardButton::Write);
    write(&mut app, "Join", 1);
    app.update();
    let form = |number: u8, title: &[u8]| {
        let head = [number, 0, 0, 0, 3, 0, 0, 0, 1, title.len() as u8, 0];
        [&head[..], title].concat()
    };
    assert_eq!(reached(&mut server, 0x747A), [form(0, b"Join")]);

    hear(&mut app, page(&[(7, 1, "Master")]));
    press(&mut app, BoardButton::Change);
    let world = app.world_mut();
    let mut fields = world.query_filtered::<&EditableText, With<TitleField>>();
    let title = fields.single(world).unwrap().value().to_string();
    assert_eq!(title, "Join", "it starts with what the entry says");
    write(&mut app, "Join us", 1);
    app.update();
    assert_eq!(reached(&mut server, 0x747B), [form(7, b"Join us")]);
}

/// The client asks once, and the server may have been first.
#[test]
fn the_entry_of_a_full_academy_goes() {
    let full = [&[LEADER][..], &[APPRENTICE; 5]].concat();
    let (mut app, mut server) = board("Master", 60, &full);
    hear(&mut app, page(&[(7, 2, "Master")]));
    app.update();
    assert!(
        reached(&mut server, 0x747C).is_empty(),
        "guardians still fit in"
    );
    hear(&mut app, page(&[(7, 1, "Master")]));
    app.update();
    app.update();
    assert_eq!(reached(&mut server, 0x747C), [[7, 0, 0, 0]]);
    let gone = AcademyMatchDeleteResponse {
        result: 2,
        number: None,
        error_code: Some(2),
    };
    hear(&mut app, gone);
    assert_eq!(app.world().resource::<Matching>().own, None);
}

#[test]
fn the_leader_says_who_may_join() {
    let (mut app, mut server) = board("Master", 60, &[LEADER]);
    let asked = AcademyMatchJoinNotify {
        request_id: 4,
        join_id: 5,
        number: 7,
        applicant_id: 6,
        level: 20,
        highest_level: 20,
        ref_id: 1907,
        name: "Newcomer".into(),
    };
    for (confirms, said) in [(true, 1), (false, 0)] {
        hear(&mut app, asked.clone());
        answer(&mut app, confirms);
        assert_eq!(count::<JoinBox>(&mut app), 0);
        let sent = reached(&mut server, 0x347F);
        assert_eq!(sent, [[4, 0, 0, 0, 5, 0, 0, 0, said]]);
    }
}
