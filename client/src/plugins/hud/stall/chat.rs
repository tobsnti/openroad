//! The chat under the stall's grid, the original's `CIFChatModule`: what is
//! said at the stall, what is sold there, and who is there.
//!
//! A line goes out as chat type 9. It comes back to everyone at the stall, the
//! speaker too, and to nobody else [F OpenVSRO, 3fd41c714]. It is shown here
//! alone, neither in the chat window nor over the speaker [F OpenVSRO,
//! e404152d5]. The chat is a child of the window next to the board, whose
//! rebuilds would take away what is being typed.

use std::collections::VecDeque;

use bevy::input::mouse::MouseScrollUnit;
use bevy::input_focus::InputFocus;
use bevy::picking::events::PointerScroll;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle};
use bevy::ui::{Overflow, OverflowAxis, ScrollPosition};
use bevy::ui_widgets::TextInput;

use packets::agent::chat::{chat_type, ChatRequest, ChatUpdate};
use packets::agent::stall::{
    StallCreateResponse, StallEntityAction, StallTalkResponse, StallUpdateAck, StallUpdateResponse,
};
use packets::agent::stall_network::{stall_network_entry, stall_network_fee};

use crate::assets::resinfo::interface_text::{font_index_px, InterfaceTextAsset};
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::focus::{enter_pressed, EnterConsumed, EscConsumed};
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::{
    art_of, control, control_rect, section_with, spawn_controls, Art, HudLayouts,
};
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::stall::model::StallState;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::{DisplayName, NetworkEntities, NetworkId};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

const LAYOUT_FILE: &str = "ifchatmodule.txt";

// The original's numbers [F OpenVSRO, e404152d5].
/// How many lines are kept.
const KEPT: usize = 50;
/// The height of a line. Five fit, and six names.
const ROW: f32 = 15.0;
/// The longest line one can say, in characters.
const LONGEST: usize = 512;
/// What the client says itself. What people say is white.
const TOLD: Color = Color::srgb_u8(0xDB, 0xC9, 0x9B);

/// The lines since the window opened, the oldest first.
#[derive(Resource, Default)]
pub struct StallLines(VecDeque<(String, Color)>);

impl StallLines {
    fn tell(&mut self, line: String, color: Color) {
        if self.0.len() >= KEPT {
            self.0.pop_front();
        }
        self.0.push_back((line, color));
    }
}

/// The id and the name of everyone at the stall, in the order of the list.
#[derive(Resource, Default)]
pub struct StallPeople(Vec<(u32, String)>);

/// The chat's place in the window, until its file has loaded.
#[derive(Component)]
pub struct ChatPending;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum ChatList {
    Lines,
    People,
}

#[derive(Component)]
pub struct StallChatField;

/// Who is at the stall. The chat starts anew with a stall one opens or enters.
/// Its owner is the first in the list and oneself the last
/// [F OpenVSRO, e404152d5].
pub fn on_people(
    mut opened: MessageReader<StallCreateResponse>,
    mut entered: MessageReader<StallTalkResponse>,
    mut moves: MessageReader<StallEntityAction>,
    tables: Res<Tables>,
    (entities, names): (Res<NetworkEntities>, Query<&DisplayName>),
    own: Query<&NetworkId, With<Player>>,
    (mut lines, mut people): (ResMut<StallLines>, ResMut<StallPeople>),
) {
    let named = |id: u32| {
        let name = entities.get(id).and_then(|entity| names.get(entity).ok())?;
        Some((id, name.0.clone()))
    };
    let own = own.iter().next().map(|id| id.0);
    let mut there: Option<Vec<u32>> = None;
    if opened.read().any(|response| response.result == 1) {
        there = Some(Vec::from_iter(own));
    }
    for response in entered.read() {
        if let StallTalkResponse::Success { unique_id, .. } = response {
            let stall = response.snapshot(&tables.item_data);
            let others = stall.map(|stall| stall.viewers).unwrap_or_default();
            there = Some([*unique_id].into_iter().chain(others).chain(own).collect());
        }
    }
    if let Some(there) = there {
        *lines = StallLines::default();
        *people = StallPeople(there.into_iter().filter_map(named).collect());
    }
    for action in moves.read() {
        match action {
            StallEntityAction::Enter { unique_id } => people.0.extend(named(*unique_id)),
            StallEntityAction::Exit { unique_id } => people.0.retain(|(id, _)| id != unique_id),
            _ => {}
        }
    }
}

/// What the chat says: what is said, what is sold, and when the stall goes on
/// sale and off it [F OpenVSRO, e404152d5]. It runs while the row that is sold
/// still has its item.
pub fn on_lines(
    mut said: MessageReader<ChatUpdate>,
    mut actions: MessageReader<StallEntityAction>,
    mut edits: MessageReader<StallUpdateResponse>,
    stall: Res<StallState>,
    tables: Res<Tables>,
    mut lines: ResMut<StallLines>,
) {
    let texts = &tables.ui_strings;
    for update in said.read() {
        if let ChatUpdate::Stall { sender, message } = update {
            let message = message.replace("\\n", "").replace(['\r', '\n'], "");
            lines.tell(format!("{sender}:{message}"), Color::WHITE);
        }
    }
    for action in actions.read() {
        let StallEntityAction::Buy {
            stall_slot,
            buyer_name,
            by_network,
            ..
        } = action
        else {
            continue;
        };
        let row = stall.slots.get(usize::from(*stall_slot));
        if let Some(row) = row.and_then(Option::as_ref) {
            let (key, fallback) = match by_network {
                true => (
                    "UIIT_MSG_WARENETWORK_BUY_SUCCESS",
                    "[%s] has purchased [%s] through stall network.",
                ),
                false => (
                    "UIIT_MSG_STREET_STORE_SELL_COMMODITY",
                    "[%s]bought item [%s].",
                ),
            };
            let template = texts.get_or(key, fallback);
            lines.tell(format_template(template, &[buyer_name, &row.name]), TOLD);
            if *by_network && stall.owner && row.price > 0 {
                let template = texts.get_or(
                    "UIIT_MSG_WARENETWORK_CHARGE",
                    "[%s]gold has been paid as commission.",
                );
                let fee = format_thousands(stall_network_fee(row.price));
                lines.tell(format_template(template, &[&fee]), TOLD);
            }
        }
    }
    for edit in edits.read() {
        if let StallUpdateResponse::Success(StallUpdateAck::State {
            is_open,
            stall_network_result,
        }) = edit
        {
            let (key, fallback) = match is_open {
                1 => ("UIIT_STT_STALL_CONDITION_START", "The stall is open."),
                _ => (
                    "UIIT_STT_STALL_CONDITION_END",
                    "The stall is being modified.",
                ),
            };
            lines.tell(texts.get_or(key, fallback).to_string(), TOLD);
            if *is_open == 1 && *stall_network_result == stall_network_entry::JOINED {
                let joined = texts.get_or(
                    "UIIT_MSG_WARENETWORK_REGIST_SUCCESS",
                    "Registering of stall items at stall network is successful.",
                );
                lines.tell(joined.to_string(), TOLD);
            }
        }
    }
}

/// The font of the file's `FontIndex` 0, which all of the chat has.
fn font(fonts: &FontAssets) -> TextFont {
    TextFont {
        font: fonts.three.clone().into(),
        font_size: FontSize::Px(text_px(font_index_px(0), hud_scale())),
        ..default()
    }
}

/// Fills the chat's place once its file has loaded.
pub fn build_chat(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    mut layouts: ResMut<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    pending: Query<Entity, With<ChatPending>>,
) {
    let Ok(place) = pending.single() else {
        return;
    };
    layouts.request(&asset_server, LAYOUT_FILE);
    let Some(file) = layouts.get(LAYOUT_FILE, &files) else {
        if layouts.failed(LAYOUT_FILE, &asset_server) {
            warn!("stall: resinfo/{LAYOUT_FILE} did not load, so the stall has no chat");
            commands.entity(place).remove::<ChatPending>();
        }
        return;
    };
    commands.entity(place).remove::<ChatPending>();
    let Some(section) = section_with(file, "GDR_CHAT_CHATMESSAGE") else {
        warn!("stall: resinfo/{LAYOUT_FILE} has no place for the lines of the chat");
        return;
    };
    let font = font(&fonts);
    let painted = section.structs.iter();
    spawn_controls(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &font,
        painted.filter(|control| art_of(control) != Art::None),
        place,
        hud_scale(),
    );
    for (list, name) in [
        (ChatList::Lines, "GDR_CHAT_CHATMESSAGE"),
        (ChatList::People, "GDR_CHAT_OTHERUSER"),
    ] {
        let Some(area) = control(section, name).map(control_rect) else {
            continue;
        };
        commands
            .spawn((
                list,
                Node {
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow {
                        x: OverflowAxis::Clip,
                        y: OverflowAxis::Scroll,
                    },
                    ..plate_node(area)
                },
                ScrollPosition::default(),
                ChildOf(place),
            ))
            .observe(on_wheel);
    }
    if let Some((x, y, w, h)) = control(section, "GDR_CHAT_INPUTBOX").map(control_rect) {
        // The file centers the line in its place.
        let line = (x, y + (h - ROW) / 2.0, w, ROW);
        commands.spawn((field(line, font), ChildOf(place)));
    }
}

/// The field for what one says.
fn field(line: Area, font: TextFont) -> impl Bundle {
    (
        StallChatField,
        TextInput,
        EditableText {
            max_characters: Some(LONGEST),
            ..default()
        },
        plate_node(line),
        font,
        TextColor(Color::WHITE),
        TextCursorStyle {
            color: Color::WHITE,
            ..default()
        },
    )
}

/// The wheel moves a list, a line per notch.
fn on_wheel(
    wheel: On<PointerScroll>,
    mut lists: Query<(&mut ScrollPosition, &ComputedNode), With<ChatList>>,
) {
    let Ok((mut position, list)) = lists.get_mut(wheel.entity) else {
        return;
    };
    let up = match wheel.unit {
        MouseScrollUnit::Line => wheel.y * ROW * hud_scale(),
        MouseScrollUnit::Pixel => wheel.y,
    };
    // Not from `position`, which a new line puts beyond the end.
    let here = list.scroll_position.y * list.inverse_scale_factor;
    position.0.y = (here - up).max(0.0);
}

/// Writes a list anew when what it shows has changed. Every new line brings the
/// end into view [F OpenVSRO, e404152d5].
pub fn refresh_chat(
    mut commands: Commands,
    lines: Res<StallLines>,
    people: Res<StallPeople>,
    fonts: Res<FontAssets>,
    mut lists: Query<(Entity, Ref<ChatList>, &mut ScrollPosition)>,
) {
    for (entity, list, mut position) in &mut lists {
        let changed = match *list {
            ChatList::Lines => lines.is_changed(),
            ChatList::People => people.is_changed(),
        };
        if !changed && !list.is_added() {
            continue;
        }
        let (rows, line_break): (Vec<(&String, Color)>, _) = match *list {
            ChatList::Lines => {
                // The layout stops at the end.
                position.0.y = f32::MAX;
                let rows = lines.0.iter().map(|(line, color)| (line, *color));
                (rows.collect(), LineBreak::WordOrCharacter)
            }
            ChatList::People => {
                let rows = people.0.iter().map(|(_, name)| (name, Color::WHITE));
                (rows.collect(), LineBreak::NoWrap)
            }
        };
        commands
            .entity(entity)
            .despawn_related::<Children>()
            .with_children(|list| {
                for (text, color) in rows {
                    list.spawn((
                        Text::new(text.clone()),
                        TextLayout::new(Justify::Left, line_break),
                        font(&fonts),
                        LineHeight::Px(text_px(ROW, hud_scale())),
                        TextColor(color),
                        Node {
                            flex_shrink: 0.0,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                }
            });
    }
}

/// Enter in the field says what is in it, and the field waits for the next
/// line. Enter in the empty field and Escape give the keyboard back to the game
/// [F OpenVSRO, e404152d5].
pub fn say(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut fields: Query<&mut EditableText, With<StallChatField>>,
    mut focus: ResMut<InputFocus>,
    (mut enter, mut escape): (ResMut<EnterConsumed>, ResMut<EscConsumed>),
    mut chat: ResMut<ChatState>,
    out: NetOut,
) {
    let Some(mut field) = focus.get().and_then(|at| fields.get_mut(at).ok()) else {
        return;
    };
    if keys.just_pressed(KeyCode::Escape) && escape.claim() {
        focus.clear();
        return;
    }
    if !enter_pressed(&keys) || !enter.claim() || field.is_composing() {
        return;
    }
    let message = field.value().to_string().trim().to_string();
    if message.is_empty() {
        focus.clear();
        return;
    }
    let now = time.elapsed_secs_f64();
    if chat.restricted_until.is_some_and(|until| now < until) {
        return;
    }
    let chat_index = chat.next_chat_index;
    let request = ChatRequest {
        chat_type: chat_type::STALL,
        chat_index,
        receiver: None,
        message,
    };
    if out.send(request) {
        chat.next_chat_index = chat_index.wrapping_add(1);
        field.clear();
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::FocusCause;
    use bytes::Bytes;

    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceText;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::focus::HudFocusPlugin;
    use crate::plugins::hud::stall::model::test_row;
    use crate::plugins::hud::stall::ui::{
        open_pending_stall, refresh_stall_window, spawn_stall_window,
    };
    use crate::plugins::hud::window_smoke::{type_text, typing_app};
    use crate::plugins::net::entities::NetworkEntitiesPlugin;

    #[test]
    fn enter_says_what_is_in_the_field() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = typing_app();
        app.add_plugins(HudFocusPlugin)
            .init_resource::<ChatState>()
            .add_systems(Update, say);
        let world = app.world_mut();
        let server = world.spawn((connection, AgentConnection)).id();
        let line = (0.0, 0.0, 270.0, ROW);
        let field = world.spawn(field(line, TextFont::default())).id();
        world
            .resource_mut::<InputFocus>()
            .set(field, FocusCause::Navigated);
        let said = (0x7025, b"\x09\0\x03\0Hi!".to_vec());

        for (typed, sent, focused) in [("Hi!\n", vec![said], Some(field)), ("\n", vec![], None)] {
            type_text(&mut app, typed);
            let world = app.world();
            let connection = world.get::<SilkroadConnection>(server);
            assert_eq!(connection.map(|server| server.queued()), Some(sent));
            let left = world.get::<EditableText>(field);
            assert_eq!(
                left.map(|field| field.value().to_string()).as_deref(),
                Some("")
            );
            assert_eq!(world.resource::<InputFocus>().get(), focused, "{typed:?}");
        }

        let world = app.world_mut();
        world
            .resource_mut::<InputFocus>()
            .set(field, FocusCause::Navigated);
        world
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        world.run_system_once(say).expect("the system runs");
        assert_eq!(world.resource::<InputFocus>().get(), None);
        assert!(world.resource::<EscConsumed>().0, "the window stays open");
    }

    /// A purchase names its row, so one of an empty row says nothing. What the network costs is
    /// said to the owner alone.
    #[test]
    fn what_is_said_and_done_at_the_stall_becomes_a_line() {
        const JOINED: &str = "Registering of stall items at stall network is successful.";
        let mut stall = StallState {
            owner: true,
            ..default()
        };
        stall.slots[2] = Some(test_row("Potion", 5, 250_000));
        let mut app = App::new();
        app.insert_resource(stall)
            .init_resource::<Tables>()
            .init_resource::<StallLines>()
            .add_message::<ChatUpdate>()
            .add_message::<StallEntityAction>()
            .add_message::<StallUpdateResponse>()
            .add_systems(Update, on_lines);
        let world = app.world_mut();
        world.write_message(ChatUpdate::Stall {
            sender: "Bo".into(),
            message: "Two\\n for\r\n one".into(),
        });
        let bought = |stall_slot, by_network| StallEntityAction::Buy {
            stall_slot,
            buyer_name: "Bo".into(),
            by_network,
            raw_rows: Bytes::new(),
        };
        for (stall_slot, by_network) in [(1, false), (2, false), (2, true)] {
            world.write_message(bought(stall_slot, by_network));
        }
        for (is_open, stall_network_result) in [(1, 0), (0, 0), (1, stall_network_entry::JOINED)] {
            world.write_message(StallUpdateResponse::Success(StallUpdateAck::State {
                is_open,
                stall_network_result,
            }));
        }
        app.update();

        let lines = app.world().resource::<StallLines>().0.iter();
        let lines: Vec<_> = lines.map(|(line, color)| (line.as_str(), *color)).collect();
        let sold = "[Bo] has purchased [Potion] through stall network.";
        let expected = [
            ("Bo:Two for one", Color::WHITE),
            ("[Bo]bought item [Potion].", TOLD),
            (sold, TOLD),
            ("[2,500]gold has been paid as commission.", TOLD),
            ("The stall is open.", TOLD),
            ("The stall is being modified.", TOLD),
            ("The stall is open.", TOLD),
            (JOINED, TOLD),
        ];
        assert_eq!(lines, expected);

        let world = app.world_mut();
        world.resource_mut::<StallState>().owner = false;
        world.insert_resource(StallLines::default());
        world.write_message(bought(2, true));
        app.update();
        let lines = &app.world().resource::<StallLines>().0;
        assert_eq!(*lines, [(sold.to_string(), TOLD)]);
    }

    /// The list and the lines start anew with each stall. Who comes later is
    /// below oneself.
    #[test]
    fn the_list_names_the_owner_first_and_oneself_last() {
        fn there(app: &App) -> Vec<&str> {
            let people = app.world().resource::<StallPeople>().0.iter();
            people.map(|(_, name)| name.as_str()).collect()
        }
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .init_resource::<Tables>()
            .init_resource::<StallPeople>()
            .insert_resource(StallLines([("Bo:Hi".into(), Color::WHITE)].into()))
            .add_message::<StallCreateResponse>()
            .add_message::<StallTalkResponse>()
            .add_message::<StallEntityAction>()
            .add_systems(Update, on_people);
        let world = app.world_mut();
        world.spawn((NetworkId(1), DisplayName("Me".into()), Player));
        for (id, name) in [(2, "Owner"), (3, "First"), (4, "Second")] {
            world.spawn((NetworkId(id), DisplayName(name.into())));
        }

        world.write_message(StallTalkResponse::Success {
            unique_id: 2,
            message: String::new(),
            is_open: true,
            flea_market_mode: 0,
            raw_tail: Bytes::from_static(b"\xFF\x01\x03\0\0\0"),
        });
        app.update();
        assert_eq!(there(&app), ["Owner", "First", "Me"]);
        assert!(app.world().resource::<StallLines>().0.is_empty());

        let world = app.world_mut();
        world.write_message(StallEntityAction::Enter { unique_id: 4 });
        world.write_message(StallEntityAction::Exit { unique_id: 3 });
        app.update();
        assert_eq!(there(&app), ["Owner", "Me", "Second"]);

        app.world_mut().write_message(StallCreateResponse {
            result: 1,
            error_code: None,
        });
        app.update();
        assert_eq!(there(&app), ["Me"]);
    }

    /// The board is built anew with every row that is sold.
    #[test]
    fn what_is_being_typed_outlives_a_change_of_the_stall() {
        let mut app = typing_app();
        app.init_asset::<Image>()
            .init_asset::<InterfaceTextAsset>()
            .init_resource::<Tables>()
            .init_resource::<HudLayouts>()
            .init_resource::<StallPeople>()
            .insert_resource(StallLines([("Bo:Hi".into(), Color::WHITE)].into()))
            .insert_resource(FontAssets {
                one: default(),
                two: default(),
                three: default(),
                nine: default(),
            })
            .insert_resource(StallState {
                open: true,
                ..default()
            })
            .add_systems(
                Update,
                (
                    spawn_stall_window.run_if(open_pending_stall),
                    refresh_stall_window,
                    build_chat,
                    refresh_chat,
                )
                    .chain(),
            );
        app.world_mut().spawn(Camera2d);
        app.update();

        // The player's own file is not here. These are its three places.
        let controls = [
            ("GDR_CHAT_CHATMESSAGE", "9,8,270,75"),
            ("GDR_CHAT_INPUTBOX", "9,86,270,20"),
            ("GDR_CHAT_OTHERUSER", "318,9,80,90"),
        ]
        .map(|(name, place)| format!("{name}:CIFStatic\n{{\nRect=RECT,\"{place}\"\n}}\n"));
        let file = format!("Section = Create,\"0\",\"0\"\n{{\n{}}}", controls.concat());
        let file = InterfaceText::from(file.lines().map(str::to_string).collect::<Vec<_>>());
        let world = app.world_mut();
        let handle = world
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>(format!("media://resinfo/{LAYOUT_FILE}"))
            .expect("the chat asks for its file");
        world
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, file.into())
            .expect("the handle is alive");
        app.update();

        let world = app.world_mut();
        let mut lists = world.query::<(&ChatList, &Children)>();
        let mut lists = lists.iter(world);
        let lines = lists.find(|(list, _)| **list == ChatList::Lines);
        let (_, lines) = lines.expect("the lines are there");
        let texts = lines.iter().filter_map(|line| world.get::<Text>(line));
        let texts: Vec<_> = texts.map(|text| text.0.as_str()).collect();
        assert_eq!(texts, ["Bo:Hi"]);

        let mut fields = world.query_filtered::<(Entity, &Node), With<StallChatField>>();
        let (field, place) = fields.single(world).expect("one field");
        assert_eq!(*place, plate_node((9.0, 88.5, 270.0, ROW)));
        world
            .resource_mut::<InputFocus>()
            .set(field, FocusCause::Navigated);
        type_text(&mut app, "Hi");
        app.world_mut().resource_mut::<StallState>().title = "Arms".into();
        app.update();
        let typed = app.world().get::<EditableText>(field);
        let typed = typed.map(|field| field.value().to_string());
        assert_eq!(typed.as_deref(), Some("Hi"));
    }
}
