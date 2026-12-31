//! The window through the whole HUD: what a packet makes of it.

use std::net::TcpStream;

use bevy::time::TimeUpdateStrategy;
use bevy::ui_widgets::Activate;
use bytes::BytesMut;
use packets::agent::entity_spawn::Pass;
use packets::agent::ingame::{DesertGateUsers, SelectEntityResponse, SethGateUsers};
use sro_ui::gauge::Gauge;
use sro_ui::tooltip::{Tooltip, TooltipSource};

use super::gate::{DESERT_GATES, SETH_GATE, TOMB_GATE};
use super::sign::ShrineSign;
use super::window::{
    ShrineBar, ShrineText, ShrineWindow, CONTENT_SIZE, LAYOUT, LEAST_SHARE, PERIOD, THIEVES, TIME,
    TRADERS_AND_HUNTERS, UNION,
};
use super::*;
use crate::assets::textdata::characterdata::CharacterData;
use crate::assets::textdata::names::TextdataNames;
use crate::assets::textdata::teleport::TeleportTable;
use crate::assets::textdata::test_row;
use crate::assets::twodt::testing::{record, window as twodt_file};
use crate::assets::twodt::{Jmxv2dtType, TwoDtAsset};
use crate::net::connection::{AgentConnection, SilkroadConnection};
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::error_text::refusals_told;
use crate::plugins::hud::focus::HudWindow;
use crate::plugins::hud::npc_dialog::model::{DialogPage, NpcDialogState};
use crate::plugins::hud::npc_dialog::ui::{DialogLine, NpcSpeechScroll};
use crate::plugins::hud::system_message::model::SystemMessageLine;
use crate::plugins::hud::window_smoke::{hud_app, reached};
use crate::plugins::net::entities::{CharacterRef, Gate, NetworkId};
use crate::plugins::textdata::{
    ClientCharacterData, ClientTeleport, ClientTextNames, ClientUiStrings, Tables,
};

const GREEN: &str = "interface\\ifcommon\\com_green_grad_gage.ddj";

/// A record of a plate. The lookup of its parent needs the parent's own parent as well: the window.
fn in_plate(kind: Jmxv2dtType, id: u32, plate: u32, rect: [u32; 4], art: &str) -> [u8; 976] {
    let mut bytes = record(kind, id, plate, rect, art);
    bytes[844..848].copy_from_slice(&166_u32.to_le_bytes());
    bytes
}

/// The file of the player's data as far as the window reads it: the two plates, each with its
/// labels and its bar.
fn file() -> TwoDtAsset {
    let main = record(Jmxv2dtType::CNIFMainFrame, 166, 0, [0, 0, 385, 509], "");
    let mut records = vec![main];
    for (plate, top) in [(4, 50), (20, 273)] {
        let slot = [22, top, 342, 211];
        records.push(record(Jmxv2dtType::CNIFSlot, plate, 166, slot, ""));
        for control in [6, 7, 8, 9, 10, 11, 12, 18, 19] {
            let label = [30, top + control, 100, 16];
            records.push(in_plate(Jmxv2dtType::CNIFStatic, control, plate, label, ""));
        }
        let bar = [30, top + 140, 302, 16];
        let gauge = Jmxv2dtType::CNIFBothSidesGauge;
        records.push(in_plate(gauge, 14, plate, bar, GREEN));
    }
    twodt_file(&records)
}

/// Anubis is open for the traders and the hunters, who have three times the points of the
/// thieves; Haroeris is open for nobody, and the traders and the hunters have none.
fn how_they_stand() -> (ShrineStand, ShrineStand) {
    let anubis = ShrineStand {
        side: 1,
        times: ShrineTimes {
            since: [12, 28, 0, 0],
            opens: [12, 31, 20, 30],
        },
        points: ShrinePoints {
            traders_and_hunters: 300,
            thieves: 100,
        },
    };
    let haroeris = ShrineStand {
        side: 0,
        times: ShrineTimes {
            since: [1, 2, 3, 4],
            opens: [5, 6, 7, 8],
        },
        points: ShrinePoints {
            traders_and_hunters: 0,
            thieves: 5,
        },
    };
    (anubis, haroeris)
}

/// The whole HUD with a server, and the texts of the window.
fn game() -> (App, TcpStream) {
    let mut app = hud_app();
    let (connection, server) = SilkroadConnection::loopback();
    app.world_mut().spawn((connection, AgentConnection));
    let halls = [
        ("SN_ZONE_21837_2", "Punishment"),
        ("SN_ZONE_21836_2", "Atonement"),
        ("SN_ZONE_21836_4", "Immortality"),
        ("SN_ZONE_21836_5", "Dark"),
    ];
    let halls = halls.map(|(key, name)| (key.to_string(), name.to_string()));
    let mut tables = app.world_mut().resource_mut::<Tables>();
    tables.ui_strings = ClientUiStrings::from_rows(&[
        ("UIIT_STT_SCHEDULE", "%02d-%02d %02d:%02d"),
        ("UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION", "Union"),
        ("UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_EMPTY", "Nobody"),
        ("UIIT_STT_EGYPT_SHRINE_ENTRANCE_UNION_ALL", "Everybody"),
        ("UIIT_PAG_COMPANY_MERCHANT", "Traders"),
        ("UIIT_PAG_COMPANY_HENTER", "Hunters"),
        ("UIIT_PAG_COMPANY_THIEF", "Thieves"),
        ("UIIT_STT_EGYPT_REPUTATION_ICON_TOOLTIP", "Confirm"),
    ]);
    tables.text_names = ClientTextNames::from_table(TextdataNames(halls.into()));
    (app, server)
}

/// The answer of the server opens the window, as soon as the file of the player's data is there.
fn open(app: &mut App) {
    let (anubis, haroeris) = how_they_stand();
    app.world_mut()
        .write_message(ShrineWarResponse::Stand { anubis, haroeris });
    app.update();
    let server = app.world().resource::<AssetServer>();
    let handle = server.get_handle::<TwoDtAsset>(LAYOUT);
    let handle = handle.expect("the window asks for its file");
    let mut files = app.world_mut().resource_mut::<Assets<TwoDtAsset>>();
    files.insert(&handle, file()).expect("the handle is alive");
    app.update();
}

fn close(app: &mut App) {
    let world = app.world_mut();
    let mut windows = world.query_filtered::<&HudWindow, With<ShrineWindow>>();
    let close_button = windows.single(world).expect("the window").close_button;
    world.trigger(Activate {
        entity: close_button,
    });
}

/// The server shows the sign.
fn show_sign(app: &mut App) {
    app.world_mut()
        .write_message(ShrineSignUpdate { shown: true });
    app.update();
    app.update();
}

fn signs(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut signs = world.query_filtered::<Entity, With<ShrineSign>>();
    signs.iter(world).collect()
}

/// The NPC 7, which has the model 26800.
fn spawn_npc(app: &mut App) -> Entity {
    let npc = (NetworkId(7), CharacterRef(26800));
    app.world_mut().spawn(npc).id()
}

/// The player talks to `npc`, whose model has this code name in the data.
fn talk_to(app: &mut App, npc: Entity, code_name: &str) {
    let mut fields = vec![String::from("0"); 105];
    fields[2] = code_name.into();
    let rows = CharacterData([(26800, test_row(fields))].into());
    let world = app.world_mut();
    world.resource_mut::<Tables>().character_data = ClientCharacterData::from_table(rows);
    open_talk(app, npc);
}

fn open_talk(app: &mut App, npc: Entity) {
    let world = app.world_mut();
    world.insert_resource(SelectedEntity(Some(npc)));
    let (page, offers) = (DialogPage::Options, Vec::new());
    world.insert_resource(NpcDialogState::Open { npc, page, offers });
    app.update();
}

/// The lines of the talk to press, and what they read.
fn talk_lines(app: &mut App) -> (Vec<Entity>, Vec<String>) {
    let world = app.world_mut();
    let mut boxes = world.query_filtered::<&Children, With<NpcSpeechScroll>>();
    let mut texts = world.query_filtered::<&Text, With<DialogLine>>();
    let children = boxes.single(world).expect("one window").iter();
    let lines = children.filter_map(|line| Some((line, texts.get(world, line).ok()?.0.clone())));
    lines.unzip()
}

/// The refs of the buildings of the gates in the player's data: the two of the desert, Seth's, the
/// one to the tombs, and the gate of Jangan, which tells nothing.
const HUNTERS_REF: u32 = 27751;
const THIEVES_REF: u32 = 27752;
const SETH_REF: u32 = 27759;
const TOMBS_REF: u32 = 27744;
const JANGAN_REF: u32 = 2094;

/// The five gates are in the data: the one to the tombs leads to three places, Seth's to none that
/// is written there, and each other to one.
fn gates_in_data(app: &mut App) {
    let gates = [
        (HUNTERS_REF, DESERT_GATES[0], 1),
        (THIEVES_REF, DESERT_GATES[1], 1),
        (SETH_REF, SETH_GATE, 0),
        (TOMBS_REF, TOMB_GATE, 3),
        (JANGAN_REF, "STORE_CH_GATE", 1),
    ];
    let teleporter = |id: u32, name: &str, owner: u32| {
        format!("1\t{id}\t{name}\t{owner}\tSN_ZONE\t25000\t0\t0\t0\t0\t0\t0\t1\n")
    };
    let link = |source: u32| format!("1\t{source}\t8\t0\t0\t0\t0\t2{}\n", "\t0".repeat(15));
    let mut teleporters = teleporter(8, "GATE_TD", 2197);
    let (mut links, mut buildings) = (String::new(), String::new());
    for (id, (owner, code_name, ways)) in (1..).zip(gates) {
        teleporters += &teleporter(id, code_name, owner);
        links += &link(id).repeat(ways);
        buildings +=
            &format!("1\t{owner}\t{code_name}\t????\txxx\tSN_{code_name}\txxx\t0\t0\t0\t0\t0\t0\n");
    }
    let table = TeleportTable::parse(&teleporters, &links, &buildings).expect("rows");
    app.world_mut().resource_mut::<Tables>().teleport = ClientTeleport::from_table(table);
}

/// The player talks to the gate whose building has this ref.
fn talk_at_gate(app: &mut App, npc: Entity, owner: u32) {
    app.world_mut().entity_mut(npc).insert(CharacterRef(owner));
    open_talk(app, npc);
}

/// The server answers the selection of the gate NPC 7 with the numbers it tells, and no options.
fn gate_tells(app: &mut App, numbers: impl FnOnce(&mut BytesMut)) {
    let mut tail = BytesMut::new();
    numbers(&mut tail);
    tail.extend_from_slice(&[0]);
    gate_answers(app, tail);
}

/// The server answers the selection of the gate NPC 7 with this.
fn gate_answers(app: &mut App, tail: BytesMut) {
    let tail = tail.freeze();
    let answer = SelectEntityResponse {
        result: 1,
        unique_id: 7,
        tail,
    };
    app.world_mut().write_message(answer);
    app.update();
    app.update();
}

fn desert_tells(app: &mut App, hunter_side: u16, thief_side: u16) {
    let users = DesertGateUsers {
        hunter_side,
        thief_side,
    };
    gate_tells(app, |tail| users.write(tail));
}

/// Everything the window says below the greeting: the notes, then the lines.
fn talk_words(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut boxes = world.query_filtered::<&Children, With<NpcSpeechScroll>>();
    let mut texts = world.query::<&Text>();
    let children = boxes.single(world).expect("one window").iter();
    let words = children.filter_map(|child| Some(texts.get(world, child).ok()?.0.clone()));
    words.skip(1).collect()
}

/// The player presses a line of the talk.
fn press(app: &mut App, line: usize) {
    let (lines, _) = talk_lines(app);
    app.world_mut().trigger(Activate {
        entity: lines[line],
    });
    app.update();
}

fn windows(app: &mut App) -> usize {
    let world = app.world_mut();
    let mut windows = world.query_filtered::<(), With<ShrineWindow>>();
    windows.iter(world).count()
}

/// What a control of a plate says of how its shrine stands.
fn words(app: &mut App, plate: usize, control: i32) -> String {
    let world = app.world_mut();
    let mut texts = world.query::<(&ShrineText, &Text)>();
    let mut found = texts
        .iter(world)
        .filter(|(text, _)| text.plate == plate && text.control == control);
    let (_, words) = found.next().expect("the control");
    words.0.clone()
}

/// How far the left side's colour goes in the bar of each plate.
fn shares(app: &mut App) -> [f32; 2] {
    let world = app.world_mut();
    let mut bars = world.query::<(&ShrineBar, &Gauge)>();
    let mut shares = [0.0; 2];
    for (bar, gauge) in bars.iter(world) {
        shares[bar.0] = gauge.0;
    }
    shares
}

fn everything_said(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut texts = world.query::<&Text>();
    texts.iter(world).map(|text| text.0.clone()).collect()
}

#[test]
fn the_window_is_as_large_as_in_the_file() {
    use crate::plugins::hud::game_window::outer_size;
    assert_eq!(outer_size(CONTENT_SIZE), (385.0, 509.0));
}

#[test]
fn the_answer_opens_the_window_with_the_numbers_of_both_shrines() {
    let (mut app, _server) = game();
    assert_eq!(windows(&mut app), 0);
    open(&mut app);
    assert_eq!(windows(&mut app), 1);

    let controls = [UNION, TIME, PERIOD, TRADERS_AND_HUNTERS, THIEVES];
    let said = |app: &mut App, plate| controls.map(|control| words(app, plate, control));
    let anubis = [
        "Traders / Hunters",
        "12-31 20:30",
        "12-28 00:00 ~ 12-31 20:30",
        "300pt",
        "100pt",
    ];
    assert_eq!(said(&mut app, 0), anubis);
    let haroeris = [
        "Nobody",
        "05-06 07:08",
        "01-02 03:04 ~ 05-06 07:08",
        "0pt",
        "5pt",
    ];
    assert_eq!(said(&mut app, 1), haroeris);
    assert_eq!(shares(&mut app), [0.75, LEAST_SHARE]);

    let all = everything_said(&mut app);
    for text in ["Punishment / Atonement", "Immortality / Dark", "[ Union ]"] {
        assert!(all.iter().any(|said| said == text), "{text}");
    }
}

#[test]
fn a_poll_changes_the_points_and_nothing_else() {
    let (mut app, _server) = game();
    open(&mut app);
    let points = |traders_and_hunters, thieves| ShrinePoints {
        traders_and_hunters,
        thieves,
    };
    app.world_mut().write_message(ShrinePointsResponse {
        anubis: points(10, 30),
        haroeris: points(5, 5),
    });
    app.update();
    assert_eq!(words(&mut app, 0, TRADERS_AND_HUNTERS), "10pt");
    assert_eq!(words(&mut app, 0, THIEVES), "30pt");
    assert_eq!(words(&mut app, 0, TIME), "12-31 20:30");
    assert_eq!(words(&mut app, 1, UNION), "Nobody");
    assert_eq!(shares(&mut app), [0.25, 0.5]);
}

#[test]
fn a_notice_changes_whom_a_shrine_is_open_for_and_when_in_the_open_window() {
    let (mut app, _server) = game();
    open(&mut app);
    let times = ShrineTimes {
        since: [1, 2, 3, 4],
        opens: [5, 6, 7, 8],
    };
    app.world_mut().write_message(NoticeUpdate::ShrineOpens {
        shrine: 1,
        side: 2,
        times: Some(times),
    });
    app.world_mut()
        .write_message(NoticeUpdate::ShrineSide { shrine: 0, side: 3 });
    app.update();
    assert_eq!(words(&mut app, 1, UNION), "Thieves");
    assert_eq!(words(&mut app, 1, TIME), "05-06 07:08");
    assert_eq!(words(&mut app, 0, UNION), "Everybody");
    assert_eq!(words(&mut app, 0, TIME), "12-31 20:30", "the side alone");
}

/// The notice comes before the window has been asked for, and the points come after it.
#[test]
fn a_notice_makes_an_entry_of_zeros_for_the_first_two_shrines_and_the_points_find_it() {
    let (mut app, _server) = game();
    for shrine in [1, 2, 3] {
        let side = NoticeUpdate::ShrineSide { shrine, side: 3 };
        app.world_mut().write_message(side);
    }
    app.update();
    let points = ShrinePoints {
        traders_and_hunters: 7,
        thieves: 9,
    };
    app.world_mut().write_message(ShrinePointsResponse {
        anubis: points,
        haroeris: points,
    });
    app.update();
    let war = app.world().resource::<ShrineWar>();
    let times = ShrineTimes {
        since: [0; 4],
        opens: [0; 4],
    };
    assert_eq!(war.shrines[0], None, "there is no entry for the points");
    assert_eq!(
        war.shrines[1],
        Some(ShrineStand {
            side: 3,
            times,
            points
        })
    );
    assert!(!war.open);
}

#[test]
fn the_open_window_asks_for_the_points_every_ten_seconds() {
    let (mut app, mut server) = game();
    open(&mut app);
    assert!(reached(&mut server, 0x74E0).is_empty());
    app.insert_resource(TimeUpdateStrategy::ManualDuration(POINTS_EVERY));
    for _ in 0..2 {
        app.update();
        assert_eq!(reached(&mut server, 0x74E0).len(), 1);
    }
    close(&mut app);
    app.update();
    app.update();
    assert!(reached(&mut server, 0x74E0).is_empty());
}

#[test]
fn the_close_button_closes_the_window() {
    let (mut app, _server) = game();
    open(&mut app);
    close(&mut app);
    app.update();
    assert!(!app.world().resource::<ShrineWar>().open);
    assert_eq!(windows(&mut app), 0);
}

#[test]
fn the_sign_going_takes_the_numbers_but_leaves_the_window() {
    let (mut app, _server) = game();
    open(&mut app);
    app.world_mut()
        .write_message(ShrineSignUpdate { shown: false });
    app.update();
    let war = app.world().resource::<ShrineWar>();
    assert!(war.open && war.shrines.iter().all(Option::is_none));
    assert_eq!(windows(&mut app), 1);
    assert_eq!(words(&mut app, 0, TRADERS_AND_HUNTERS), "300pt");
}

/// The original has a text for the one who is not of the side of the NPC, and none for the rest.
#[test]
fn only_a_refusal_that_has_a_text_is_told() {
    let (mut app, _server) = game();
    let codes = [
        shrine_error::FAILED,
        shrine_error::OTHER_SIDE,
        shrine_error::NO_NPC,
        shrine_error::NO_JOB,
        shrine_error::LEVEL_TOO_LOW,
    ];
    for code in codes {
        let refused = ShrineWarResponse::Refused { code };
        app.world_mut().write_message(refused);
    }
    app.update();
    assert_eq!(refusals_told(&mut app), [Refusal::Interaction(0x1C26)]);
    assert!(!app.world().resource::<ShrineWar>().open);
}

#[test]
fn the_sign_shows_for_as_long_as_the_server_shows_it() {
    let (mut app, _server) = game();
    assert!(signs(&mut app).is_empty());
    show_sign(&mut app);
    show_sign(&mut app);
    assert_eq!(signs(&mut app).len(), 1);
    app.world_mut()
        .write_message(ShrineSignUpdate { shown: false });
    app.update();
    app.update();
    assert!(signs(&mut app).is_empty());
}

#[test]
fn a_press_on_the_sign_asks_how_both_sides_stand() {
    let (mut app, mut server) = game();
    show_sign(&mut app);
    let sign = signs(&mut app)[0];
    app.world_mut().trigger(Activate { entity: sign });
    app.update();
    assert_eq!(reached(&mut server, 0x74DF), vec![vec![1_u8]]);
}

#[test]
fn the_sign_says_what_it_is_for_in_the_words_of_the_data() {
    let (mut app, _server) = game();
    show_sign(&mut app);
    let sign = signs(&mut app)[0];
    let tip = app.world().entity(sign).get::<TooltipSource>().cloned();
    assert_eq!(tip, Some(TooltipSource(Tooltip::plain("Confirm"))));
}

#[test]
fn the_menu_of_a_master_has_the_line_that_asks_how_both_sides_stand() {
    let (mut app, mut server) = game();
    let npc = spawn_npc(&mut app);
    for master in MASTERS {
        talk_to(&mut app, npc, master);
        let texts = talk_lines(&mut app).1;
        assert_eq!(texts, ["1. Temple area Point", "2. End conversation."]);
    }
    let (lines, _) = talk_lines(&mut app);
    app.world_mut().trigger(Activate { entity: lines[0] });
    app.update();
    assert_eq!(reached(&mut server, 0x74DF), vec![vec![0_u8, 7, 0, 0, 0]]);
}

#[test]
fn the_menu_of_another_npc_has_not() {
    let (mut app, _server) = game();
    let npc = spawn_npc(&mut app);
    talk_to(&mut app, npc, "NPC_CH_DOCTOR");
    assert_eq!(talk_lines(&mut app).1, ["1. End conversation."]);
}

/// Every credit of a quest of the war is a line in the words of the data. No other kind of the
/// packet is.
#[test]
fn the_player_reads_what_a_quest_of_the_war_earned() {
    let (mut app, _server) = game();
    let words = [(
        "UIIT_STT_EGYPT_AP_POINT_RECOVER_RESULT",
        "%d points of the war",
    )];
    app.world_mut().resource_mut::<Tables>().ui_strings = ClientUiStrings::from_rows(&words);
    let before = app.world().resource::<SystemMessageLog>().len();
    for update in [
        CharacterPointsUpdate::Kind16 { value: 25 },
        CharacterPointsUpdate::Other { kind: 17 },
        CharacterPointsUpdate::Kind16 { value: 40 },
    ] {
        app.world_mut().write_message(update);
    }
    app.update();
    let log = app.world().resource::<SystemMessageLog>();
    let told: Vec<_> = log.iter().skip(before).cloned().collect();
    let line = |text: &str| SystemMessageLine {
        class: None,
        text: text.to_string(),
    };
    assert_eq!(
        told,
        [line("25 points of the war"), line("40 points of the war")]
    );
}

/// From thirty players on, the gates of the desert tell how they are split: the share of the
/// traders and the hunters in whole percent, rounded down, and the thieves have what is left. The
/// numbers are gone when the player asks for the way.
#[test]
fn the_gates_of_the_desert_tell_how_the_players_are_split() {
    let (mut app, _server) = game();
    let npc = spawn_npc(&mut app);
    gates_in_data(&mut app);
    let (places, end) = ("1. Select teleport area", "2. End conversation.");
    for owner in [HUNTERS_REF, THIEVES_REF] {
        talk_at_gate(&mut app, npc, owner);
        desert_tells(&mut app, 19, 10);
        assert_eq!(talk_words(&mut app), [places, end]);
        desert_tells(&mut app, 20, 10);
        let split = "Traders / Hunters 66%\nThieves 34%";
        assert_eq!(talk_words(&mut app), [split, places, end]);
        press(&mut app, 0);
        press(&mut app, 0);
        assert_eq!(app.world().resource::<GateUsers>(), &GateUsers::default());
    }
    talk_at_gate(&mut app, npc, JANGAN_REF);
    desert_tells(&mut app, 20, 10);
    assert_eq!(talk_words(&mut app), [places, end]);
}

/// The gate of Seth tells how many are in its temple and how many may be, above its one way.
#[test]
fn the_gate_of_seth_tells_how_many_are_inside_above_its_way() {
    let (mut app, _server) = game();
    let npc = spawn_npc(&mut app);
    gates_in_data(&mut app);
    let (pass, opened_with) = (Pass::EVERYBODY, 0);
    let gate = Gate { pass, opened_with };
    app.world_mut().entity_mut(npc).insert(gate);
    talk_at_gate(&mut app, npc, SETH_REF);

    let mut tail = BytesMut::new();
    let users = SethGateUsers {
        inside: 3,
        room: 32,
    };
    users.write(&mut tail);
    // one service, and one way of the kind 0
    tail.extend_from_slice(&[1, 0x1C, 1, 0]);
    gate_answers(&mut app, tail);
    let inside = "[number of people inside] 3 / 32";
    let (way, end) = ("1. Move to the last location.", "2. End conversation.");
    assert_eq!(talk_words(&mut app), [inside, way, end]);
}

/// The gate to the tombs tells how many of its three ways are open, the first ones. The others are
/// grey, and the player who presses one asks for nothing. An open one can be asked for again.
#[test]
fn a_tomb_that_is_not_open_cannot_be_chosen() {
    let grey = Color::srgb_u8(0x96, 0x96, 0x96);
    for open in 0..=3 {
        let (mut app, mut server) = game();
        let npc = spawn_npc(&mut app);
        gates_in_data(&mut app);
        talk_at_gate(&mut app, npc, TOMBS_REF);
        gate_tells(&mut app, |tail| tail.extend_from_slice(&[open]));
        press(&mut app, 0);

        let (lines, _) = talk_lines(&mut app);
        let color = |line: &Entity| app.world().get::<TextColor>(*line).unwrap().0;
        let shut: Vec<bool> = lines.iter().map(|line| color(line) == grey).collect();
        assert_eq!(shut, [open < 1, open < 2, open < 3, false], "{open} open");

        for way in 0..3 {
            press(&mut app, way);
        }
        let asked = reached(&mut server, 0x705A);
        assert_eq!(asked.len(), usize::from(open), "{open} open");
    }
}
