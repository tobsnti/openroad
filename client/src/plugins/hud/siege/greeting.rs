//! What the guild that holds a fortress says of itself on the map of the world,
//! `res_ui/guild_intro.2dt`. The manager of the fortress shows it to the whole guild, and its
//! master writes it [F OpenVSRO, e404152d5].
//!
//! Idea: the window opens with what the manager said and goes with the talk to him. Only the field
//! of the master changes while it is open, and the count of its letters.

use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use packets::agent::guild::GuildMember;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeRequest, SiegeResponse};

use super::UiText;
use crate::net::out::NetOut;
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::focus::{EnterConsumed, FocusKeys};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::player::Player;

const LAYOUT: &str = "media://res_ui/guild_intro.2dt";
/// What the frame of the window leaves of the 453 x 303 in the file.
const CONTENT_SIZE: (f32, f32) = (429.0, 251.0);
/// Of the window and of the line of the manager that opens it.
pub const TITLE: UiText = ("UIIT_PAG_GUILD_INTRODUCE", "About Guild");

// The controls.
const TIP: i32 = 1214;
const FIELD: i32 = 1215;
const COUNT: i32 = 1216;
const CONFIRM: i32 = 1228;

const TIP_WORDS: UiText = (
    "UIIT_STT_GUILD_INTRODUCE_TIP",
    "The content in About Guild will be displayed in the fortress tool tip in the world map upon \
     occupying the fortress.",
);
const COUNT_WORDS: UiText = (
    "UIIT_STT_GUILD_INTRODUCE_LIMIT",
    "Max. number of characters (%d/%d)",
);
const CONFIRM_WORDS: UiText = ("UIIT_CTL_CONFIRM", "Confirm");

/// In letters.
const LONGEST: usize = 120;

#[derive(Component)]
pub struct GreetingWindow {
    npc: Entity,
    fortress_id: u32,
}

/// Where the master writes.
#[derive(Component)]
pub struct GreetingField;

/// The count of the letters in the field, by its words in the player's language.
#[derive(Component)]
pub struct LetterCount(String);

fn counted(words: &str, text: &str) -> String {
    let count = text.chars().count().to_string();
    format_template(words, &[&count, &LONGEST.to_string()])
}

/// Another answer of the manager opens the window anew.
pub fn show_window(
    mut answers: MessageReader<SiegeResponse>,
    mut told: Local<Option<(u32, String)>>,
    state: Res<NpcDialogState>,
    windows: Query<(Entity, &GreetingWindow)>,
    (roster, players): (Res<GuildRoster>, Query<&CharacterInfo, With<Player>>),
    mut files: FileWindows,
) {
    for answer in answers.read() {
        if let SiegeResponse::Done(SiegeDone::Greeting { fortress_id, text }) = answer {
            *told = Some((*fortress_id, text.clone()));
        }
    }
    let npc = state.npc();
    for (window, shown) in &windows {
        if told.is_some() || Some(shown.npc) != npc {
            files.commands.entity(window).despawn();
        }
    }
    let Some(npc) = npc else {
        *told = None;
        return;
    };
    let Some((fortress_id, text)) = told.clone() else {
        return;
    };
    let window = GreetingWindow { npc, fortress_id };
    let opened = files.open(window, LAYOUT, CONTENT_SIZE, TITLE, close);
    let Some((window, controls)) = opened else {
        return;
    };
    *told = None;

    let name = players.iter().next().and_then(|own| own.name.as_deref());
    let own = name.and_then(|name| roster.member(name));
    let is_master = own.is_some_and(GuildMember::is_master);
    let word = |(key, english): UiText| files.tables.ui_strings.get_or(key, english).to_owned();
    let [tip, count, confirm] = [TIP_WORDS, COUNT_WORDS, CONFIRM_WORDS].map(word);
    for mut control in controls {
        control.text_key = match control.id {
            TIP => Some(tip.clone()),
            COUNT => Some(counted(&count, &text)),
            CONFIRM => Some(confirm.clone()),
            FIELD if !is_master => Some(text.clone()),
            _ => None,
        };
        // Ours: the count has two lines, one would run under the button.
        if control.id == COUNT || (control.id == FIELD && !is_master) {
            control.class = String::from("CIFTextBox");
        }
        let (entity, words) = files.spawn(&control, window);
        match (control.id, words) {
            (FIELD, Some(field)) if is_master => {
                let written = EditableText {
                    max_characters: Some(LONGEST),
                    visible_lines: None,
                    allow_newlines: true,
                    ..EditableText::new(&text)
                };
                let cursor = TextCursorStyle {
                    color: Color::WHITE,
                    ..default()
                };
                let lines = (LineHeight::default(), TextLayout::default());
                let parts = (GreetingField, written, cursor, AutoFocus, lines);
                files.commands.entity(field).insert(parts);
            }
            (COUNT, Some(words)) => {
                let count = LetterCount(count.clone());
                files.commands.entity(words).insert(count);
            }
            (CONFIRM, _) if is_master => {
                files.commands.entity(entity).observe(press_confirm);
            }
            (CONFIRM, _) => {
                files.commands.entity(entity).insert(InteractionDisabled);
            }
            _ => {}
        }
    }
}

pub fn count_letters(
    fields: Query<&EditableText, With<GreetingField>>,
    mut lines: Query<(&LetterCount, &mut Text)>,
) {
    if let (Ok(field), Ok((count, mut line))) = (fields.single(), lines.single_mut()) {
        line.set_if_neq(Text(counted(&count.0, &field.value().to_string())));
    }
}

/// Enter in the field breaks the line, and may reach neither the chat nor a question that came up
/// meanwhile.
pub fn keep_enter(
    keys: FocusKeys,
    fields: Query<(), With<GreetingField>>,
    focus: Res<InputFocus>,
    mut consumed: ResMut<EnterConsumed>,
) {
    if keys.enter() && focus.get().is_some_and(|field| fields.contains(field)) {
        consumed.claim();
    }
}

/// Nothing but spaces is as good as nothing.
fn press_confirm(
    _: On<Activate>,
    fields: Query<&EditableText, With<GreetingField>>,
    windows: Query<(Entity, &GreetingWindow)>,
    npcs: Query<&NetworkId>,
    out: NetOut,
    mut commands: Commands,
) {
    let (Ok(field), Ok((window, shown))) = (fields.single(), windows.single()) else {
        return;
    };
    commands.entity(window).despawn();
    let Ok(npc) = npcs.get(shown.npc) else {
        return;
    };
    let mut text = field.value().to_string();
    if text.trim_matches(' ').is_empty() {
        text.clear();
    }
    let fortress_id = shown.fortress_id;
    let ask = SiegeAsk::SetGreeting { fortress_id, text };
    out.send(SiegeRequest { target: npc.0, ask });
}

fn close(_: On<Activate>, windows: Query<Entity, With<GreetingWindow>>, mut commands: Commands) {
    for window in &windows {
        commands.entity(window).despawn();
    }
}

#[cfg(test)]
mod tests {
    use bevy::input_focus::FocusCause;

    use super::*;
    use crate::assets::twodt::testing::{record as control, window as file};
    use crate::assets::twodt::{Jmxv2dtType, TwoDtAsset};
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::siege::test::{hear, jangan};
    use crate::plugins::hud::window_smoke::hud_app;

    const GREETING: &str = "Roads\nare ours";

    /// The player `name` is of the guild "Roadmen" and asks the manager of its fortress for the
    /// greeting. The file of the window comes after his answer.
    fn talk(name: &str) -> App {
        let mut app = hud_app();
        app.insert_resource(jangan());
        app.world_mut().resource_mut::<GuildRoster>().data = Some(record());
        let info = CharacterInfo {
            name: Some(name.to_owned()),
            ..default()
        };
        app.world_mut().spawn((Player, info));
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        let said = SiegeDone::Greeting {
            fortress_id: 1,
            text: GREETING.to_owned(),
        };
        hear(&mut app, said);

        let server = app.world().resource::<AssetServer>();
        let handle = server.get_handle::<TwoDtAsset>(LAYOUT);
        let handle = handle.expect("the window asks for its file");
        let place = [9, 9, 99, 19];
        let part = |kind, id: i32| control(kind, id as u32, 181, place, "");
        let mut button = part(Jmxv2dtType::CNIFButton, CONFIRM);
        button[..7].copy_from_slice(b"CONFIRM");
        let file = file(&[
            control(Jmxv2dtType::CNIFMainFrame, 181, 0, [0, 0, 453, 303], ""),
            part(Jmxv2dtType::CNIFStatic, TIP),
            part(Jmxv2dtType::CNIFEdit, FIELD),
            part(Jmxv2dtType::CNIFStatic, COUNT),
            button,
        ]);
        let mut files = app.world_mut().resource_mut::<Assets<TwoDtAsset>>();
        files.insert(&handle, file).expect("the handle is alive");
        app.update();
        app.update();
        app
    }

    fn parts(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut windows = world.query_filtered::<Entity, With<GreetingWindow>>();
        let window = windows.single(world).expect("the window");
        let mut children = world.query::<&Children>();
        children.query(world).iter_descendants(window).collect()
    }

    /// Everything that can be read in the window.
    fn words(app: &mut App) -> Vec<String> {
        let parts = parts(app).into_iter();
        let words = parts.filter_map(|part| app.world().get::<Text>(part));
        words.map(|text| text.0.clone()).collect()
    }

    /// Where one can write in the window.
    fn fields(app: &mut App) -> Vec<Entity> {
        let mut parts = parts(app);
        parts.retain(|part| app.world().get::<EditableText>(*part).is_some());
        parts
    }

    /// The button below the field.
    fn button(app: &mut App) -> Entity {
        let world = app.world_mut();
        let mut controls = world.query::<(Entity, &Name)>();
        let mut controls = controls.iter(world);
        let button = controls.find(|(_, name)| name.as_str() == "CONFIRM");
        button.expect("the button").0
    }

    /// The master finds the old greeting in the field. His new one goes out when he confirms it,
    /// and nothing but spaces takes the greeting away.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 26, the
    /// fortress and the text.
    #[test]
    fn the_master_writes_the_greeting() {
        for (typed, goes) in [("Blues", "Blues"), ("  ", "")] {
            let mut app = talk("Master");
            let limit = |text: &str| {
                let count = text.len();
                format!("Max. number of characters ({count}/120)")
            };
            assert!(words(&mut app).contains(&limit(GREETING)));
            let fields = fields(&mut app);
            let world = app.world_mut();
            let mut written =
                world.query_filtered::<(Entity, &EditableText), With<GreetingField>>();
            let (field, text) = written.single(world).expect("the field");
            assert_eq!(fields, [field]);
            assert_eq!(text.value().to_string(), GREETING);
            world.entity_mut(field).insert(EditableText::new(typed));
            app.update();
            assert!(words(&mut app).contains(&limit(typed)));

            let (connection, _peer) = SilkroadConnection::loopback();
            let agent = app.world_mut().spawn((connection, AgentConnection)).id();
            let entity = button(&mut app);
            let world = app.world_mut();
            world.trigger(Activate { entity });
            world.flush();
            let connection = world.get::<SilkroadConnection>(agent);
            let sent = connection.expect("the connection").queued();
            let length = goes.len() as u8;
            let head = [7, 0, 0, 0, 26, 1, 0, 0, 0, length, 0];
            assert_eq!(sent, [(0x705E, [&head, goes.as_bytes()].concat())]);
            assert_eq!(world.query::<&GreetingWindow>().iter(world).count(), 0);
        }
    }

    /// The others of the guild only read it, as long as they talk to the manager.
    #[test]
    fn the_others_only_read_the_greeting() {
        let mut app = talk("Grunt");
        assert!(words(&mut app).contains(&GREETING.to_owned()));
        assert!(fields(&mut app).is_empty());
        let button = button(&mut app);
        assert!(app.world().get::<InteractionDisabled>(button).is_some());

        app.insert_resource(NpcDialogState::Closed);
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&GreetingWindow>().iter(world).count(), 0);
    }

    /// Enter breaks the line in the field, and opens no chat.
    #[test]
    fn enter_stays_in_the_field() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<EnterConsumed>()
            .init_resource::<InputFocus>()
            .add_systems(Update, keep_enter);
        let world = app.world_mut();
        let field = world.spawn(GreetingField).id();
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::Enter);
        app.update();
        assert!(!app.world().resource::<EnterConsumed>().0);
        let mut focus = app.world_mut().resource_mut::<InputFocus>();
        focus.set(field, FocusCause::Navigated);
        app.update();
        assert!(app.world().resource::<EnterConsumed>().0);
    }
}
