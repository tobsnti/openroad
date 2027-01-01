//! What a player does between the line of the manager and the request, on windows with the
//! controls of the files that matter here.

use bevy::state::app::StatesPlugin;
use packets::agent::barena::{ArenaNotice, ArenaRegistration, ArenaUpdate};
use packets::agent::guild::{GuildData, GuildMember, GUILD_CLASS_MEMBER};

use super::*;
use crate::assets::twodt::testing::{record, window as twodt_file};
use crate::assets::twodt::{Jmxv2dtType, TwoDtAsset};
use crate::net::connection::{AgentConnection, SilkroadConnection};
use crate::plugins::hud::message_box::testing::{box_app, control, text_on};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::yes_no::testing as yes_no;
use crate::plugins::net::guild::GuildRoster;

/// The two windows, by their numbers in the files.
const RULES: u32 = 162;
const MEMBERS: u32 = 160;
/// The first row of games in the window with the rules.
const FIRST_ROW: i32 = 10;

const SCORE: ArenaRound = ArenaRound {
    kind: ArenaKind::Random,
    games: ArenaGame::Score.bit(),
};

/// The windows alone, in the world and with a server.
fn arena() -> App {
    let mut app = box_app();
    yes_no::the_box(&mut app);
    app.add_plugins(StatesPlugin)
        .insert_state(SceneState::GameWorld)
        .init_asset::<TwoDtAsset>()
        .init_resource::<GuildRoster>()
        .init_resource::<SystemMessageLog>()
        .add_message::<ChooseArena>()
        .add_message::<ArenaUpdate>()
        .add_plugins(ArenaEntryPlugin);
    let (connection, _) = SilkroadConnection::loopback();
    app.world_mut().spawn((connection, AgentConnection));
    app
}

/// A control in another one, which is in `outer`. Its name says where it is.
fn part(kind: Jmxv2dtType, id: i32, parent: u32, outer: u32) -> [u8; 976] {
    let mut bytes = record(kind, id as u32, parent, [0, 0, 100, 20], "");
    let name = format!("@{outer}/{parent}/{id}");
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    bytes[844..848].copy_from_slice(&outer.to_le_bytes());
    bytes
}

fn file_comes(app: &mut App, path: &'static str, window: u32, parts: &[[u8; 976]]) {
    app.update();
    let frame = [0, 0, 400, 300];
    let frame = record(Jmxv2dtType::CNIFMainFrame, window, 0, frame, "");
    let file = twodt_file(&[&[frame], parts].concat());
    let server = app.world().resource::<AssetServer>();
    let handle = server.get_handle::<TwoDtAsset>(path);
    let handle = handle.expect("the window asks for its file");
    let mut files = app.world_mut().resource_mut::<Assets<TwoDtAsset>>();
    files.insert(&handle, file).expect("the handle is alive");
    app.update();
}

fn choose(app: &mut App, round: ArenaRound) {
    app.world_mut().write_message(ChooseArena(round));
}

fn rules_come(app: &mut App) {
    use Jmxv2dtType::*;
    let row = FIRST_ROW as u32;
    let parts = [
        part(CNIFSlot, FIRST_ROW, RULES, 0),
        part(CNIFBarWnd, rules::PLATE, row, RULES),
        part(CNIFStatic, rules::NAME, row, RULES),
        part(CNIFTextBox, rules::DESCRIPTION, RULES, 0),
        part(CNIFButton, rules::REGISTER, RULES, 0),
        part(CNIFButton, rules::CANCEL, RULES, 0),
    ];
    file_comes(app, rules::LAYOUT, RULES, &parts);
}

/// Both lists, with one row of each: all others are drawn like it.
fn members_come(app: &mut App) {
    use Jmxv2dtType::*;
    let mut parts = Vec::new();
    for id in [members::TO_TEAM, members::TO_GUILD, members::CONFIRM] {
        parts.push(part(CNIFButton, id, MEMBERS, 0));
    }
    for place in &members::PLACES {
        let row = place.first_row as u32;
        parts.push(part(CNIFStatic, place.count, MEMBERS, 0));
        parts.push(part(CNIFVirticalScroll, place.bar, MEMBERS, 0));
        parts.push(part(CNIFSlot, place.first_row, MEMBERS, 0));
        parts.push(part(CNIFBarWnd, members::PLATE, row, MEMBERS));
        parts.push(part(CNIFStatic, members::NAME, row, MEMBERS));
    }
    file_comes(app, members::LAYOUT, MEMBERS, &parts);
}

/// A button of a window, by its number. Nothing else may be in its place and take the press.
fn button(app: &mut App, window: u32, id: i32) -> Option<Entity> {
    let world = app.world_mut();
    let name = Name::new(format!("@0/{window}/{id}"));
    let mut controls = world.query::<(Entity, &Name)>();
    let there = controls.iter(world).filter(|(_, found)| **found == name);
    let there: Vec<Entity> = there.map(|(found, _)| found).collect();
    assert!(there.len() < 2, "{name} is there {} times", there.len());
    there.first().copied()
}

fn click(app: &mut App, window: u32, id: i32) {
    let entity = button(app, window, id).expect("the button is there");
    app.world_mut().trigger(Activate { entity });
    app.update();
}

/// The text of a control that says `words`.
fn text(app: &mut App, words: &str) -> Option<Entity> {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let mut texts = texts.iter(world);
    texts
        .find(|(_, text)| text.0 == words)
        .map(|(found, _)| found)
}

/// A click on the row that says `words`.
fn pick(app: &mut App, words: &str) {
    let text = text(app, words).expect("the row is there");
    let world = app.world_mut();
    let within = |entity: Entity| world.get::<ChildOf>(entity).expect("a row").parent();
    let entity = within(within(text));
    world.trigger(Activate { entity });
    app.update();
}

fn answer(app: &mut App, id: i32) {
    let entity = control(app.world_mut(), id).expect("the question is up");
    app.world_mut().trigger(Activate { entity });
    app.update();
}

fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
    let mut connections = app.world_mut().query::<&SilkroadConnection>();
    let connection = connections.single(app.world()).expect("a connection");
    connection.queued()
}

#[test]
fn a_yes_registers_for_the_game_that_is_picked() {
    let mut app = arena();
    choose(&mut app, SCORE);
    rules_come(&mut app);
    pick(&mut app, "Score");
    let goal = "Earn points in a limited time by killing players and monsters. The team with the \
                most points wins the match.";
    assert!(text(&mut app, goal).is_some());

    click(&mut app, RULES, rules::REGISTER);
    yes_no::file_comes(&mut app);
    let question = text_on(app.world_mut(), yes_no::WORDS);
    let expected = "Do you want to enter [Random matching Arena-Score]?";
    assert_eq!(question.as_deref(), Some(expected));
    answer(&mut app, yes_no::NO);
    assert_eq!(sent(&mut app), []);

    click(&mut app, RULES, rules::REGISTER);
    answer(&mut app, yes_no::YES);
    assert_eq!(sent(&mut app), [(0x74D3, vec![1, 0, 1])]);
    app.update();
    assert_eq!(button(&mut app, RULES, rules::REGISTER), None);

    choose(&mut app, SCORE);
    app.update();
    app.update();
    click(&mut app, RULES, rules::REGISTER);
    let asked = control(app.world_mut(), yes_no::YES);
    assert_eq!(asked, None, "nothing is picked in a new window");
}

#[test]
fn who_cancels_is_not_asked_any_more() {
    let mut app = arena();
    choose(&mut app, SCORE);
    rules_come(&mut app);
    pick(&mut app, "Score");
    click(&mut app, RULES, rules::REGISTER);
    yes_no::file_comes(&mut app);
    click(&mut app, RULES, rules::CANCEL);
    app.update();
    assert_eq!(control(app.world_mut(), yes_no::YES), None);
    assert_eq!(button(&mut app, RULES, rules::REGISTER), None);
    assert_eq!(sent(&mut app), []);
}

#[test]
fn the_master_of_a_guild_names_who_comes_along() {
    let mut app = arena();
    let member = |(member_id, name): (u32, &str)| GuildMember {
        member_id,
        name: name.to_owned(),
        class: GUILD_CLASS_MEMBER,
        level: 40,
        guild_points: 0,
        permissions: 0,
        contribution: 0,
        war_kills: 0,
        war_deaths: 0,
        nickname: String::new(),
        model_id: 1907,
        fortress_position: 0,
        is_offline: false,
    };
    let members = [(3, "Ada"), (5, "Bob"), (9, "Cleo")].map(member).to_vec();
    let mut roster = GuildRoster::default();
    roster.data = Some(GuildData {
        guild_id: 42,
        name: "Wanderers".into(),
        level: 2,
        guild_points: 0,
        notice: String::new(),
        message: String::new(),
        crest: 0,
        mercenary_attr: 0,
        member_count: 3,
        members,
        elections: Vec::new(),
    });
    app.insert_resource(roster);
    let kind = ArenaKind::Guild;
    choose(&mut app, ArenaRound { kind, ..SCORE });
    members_come(&mut app);
    assert!(text(&mut app, "Guild member (3/3)").is_some());

    // The row stays picked: who came into it goes with the next press.
    pick(&mut app, "Bob");
    click(&mut app, MEMBERS, members::TO_TEAM);
    click(&mut app, MEMBERS, members::TO_TEAM);
    assert!(text(&mut app, "Guild member (1/3)").is_some());
    assert!(text(&mut app, "Arena participant (2/16)").is_some());
    pick(&mut app, "Bob");
    click(&mut app, MEMBERS, members::TO_GUILD);
    assert!(text(&mut app, "Arena participant (1/16)").is_some());

    click(&mut app, MEMBERS, members::CONFIRM);
    rules_come(&mut app);
    assert_eq!(button(&mut app, MEMBERS, members::CONFIRM), None);
    pick(&mut app, "Score");
    click(&mut app, RULES, rules::REGISTER);
    yes_no::file_comes(&mut app);
    answer(&mut app, yes_no::YES);
    assert_eq!(sent(&mut app), [(0x74D3, vec![1, 2, 1, 9, 0, 0, 0])]);
}

#[test]
fn the_messages_tell_of_a_round() {
    let mut app = arena();
    let ArenaRound { kind, games } = SCORE;
    let change = ArenaRegistration::Registered { kind };
    let [registered, points] = [
        ArenaNotice::Registration { change },
        ArenaNotice::Points { points: 6 },
    ]
    .map(|notice| ArenaUpdate::Notice { notice });
    let updates = [
        ArenaUpdate::Opens { kind, games },
        registered,
        ArenaUpdate::Fights { length_ms: 600_000 },
        points,
        ArenaUpdate::Ends { kind },
    ];
    for update in updates {
        app.world_mut().write_message(update);
    }
    app.update();
    let log = app.world().resource::<SystemMessageLog>();
    let lines: Vec<&str> = log.iter().map(|line| line.text.as_str()).collect();
    let expected = [
        "Battle Arena [Random matching Arena-Score] registration has begun.",
        "To participate in the Battle Arena, please speak with the town's Battle Arena NPC.",
        "[Random matching Arena] Registration has been completed.",
        "The Battle Arena has started.",
        "Earn [6]points.",
        "The Battle Arena has ended.",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_bar_is_over_a_player_at_a_flagpole() {
    let mut app = arena();
    let player = app.world_mut().spawn(Player).id();
    let mut bar_after = |notice| {
        app.world_mut()
            .write_message(ArenaUpdate::Notice { notice });
        app.update();
        app.world().get::<OutfitChange>(player).is_some()
    };
    assert!(!bar_after(ArenaNotice::FoeTookFlag));
    assert!(bar_after(ArenaNotice::AtFlagpole));
}
