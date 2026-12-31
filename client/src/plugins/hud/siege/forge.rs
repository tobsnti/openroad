//! The window of the smith and of the trainer of a fortress, where the guild that holds it has
//! wares for its war made.
//!
//! Idea: what the NPC said is [`FortressForge`], and the window draws it from the player's own
//! `iffortressmakeitemwnd.txt`, with a row of `iffortressmakeitemwndslot.txt` for everything that
//! `siegefortressitemforge.txt` has for the fortress. There is one order at a time, so nothing
//! else can be made while there is one. The server says once how long it still takes, and the
//! window counts on by itself [F OpenVSRO, e404152d5]. It goes with the talk to the NPC.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use packets::agent::siege_request::{SiegeAsk, SiegeRequest};
use sro_ui::gauge::Gauge;

use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::layout::{control_by_id, control_rect, spawn_controls, HudLayouts};
use crate::plugins::hud::layout_window::{open_layout_window, LayoutWindow};
use crate::plugins::hud::message_box::{change, read_number, MessageBoxes};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::npc_dialog::ui::{PRODUCTION, TRAINING};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::{Forge, FortressForge, FortressHolders, Job, Maker};
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::scenes::SceneState;

use super::UiText;

const WINDOW_FILE: &str = "iffortressmakeitemwnd.txt";
const ROW_FILE: &str = "iffortressmakeitemwndslot.txt";

/// `FortressMakeItem` in `ginterface.txt`.
const SIZE: (f32, f32) = (428.0, 570.0);

/// The controls of the window, by their `ID`: the list, what is made, the two buttons for it, how
/// long it still takes, the marks below its bar, how many are made, and the bar.
const LIST: i32 = 210;
const PICTURE: i32 = 212;
const NAME: i32 = 213;
const TAKE: i32 = 214;
const CANCEL: i32 = 215;
const LEFT: i32 = 231;
const MARKS: [i32; 5] = [232, 233, 234, 235, 236];
const COUNT: i32 = 238;
const BAR: i32 = 240;

/// The controls of a row. The original never shows its two other buttons.
const GROUND: i32 = 10;
const ICON: i32 = 11;
const WARE: i32 = 12;
const MAKE: i32 = 13;
const ROW_SIZE: (f32, f32) = (340.0, 32.0);
/// The list shows so many rows, and the ones without a ware are empty.
const ROWS: usize = 7;
const TAB_ART: &str = "interface\\ifcommon\\com_tab_on.ddj";
/// The side of an arrow of the bar beside the list.
const ARROW: f32 = 16.0;

const SIEGE_WEAPONS: UiText = ("UIIT_STT_FORT_ETC_SIEGEWEAPON", "Siege weapon");
const VEHICLES: UiText = ("SN_TAB_VEHICLE", "Vehicle");

const REMAINS: UiText = ("UIIT_STT_REMAIN_TIME", "Remaining time");
const DAYS: UiText = ("PARAM_DAY", "Day");
const HOURS: UiText = ("UIIT_STT_HOUR", "Hours");
const MINUTES: UiText = ("UIIT_STT_MINUTE", "Minutes");
const SECONDS: UiText = ("PARAM_SECOND", "Second");

const ASK_MAKE: UiText = (
    "UIIT_MSG_FORT_SMITH_PRODUCT_WINDOW",
    "Do you want to produce [%s]?",
);
const ASK_CANCEL: UiText = (
    "UIIT_MSG_FORT_SMITH_PRODUCT_CANCEL_WINDOW",
    "Do you want to cancel production of [%s]?",
);

/// The box that asks how many: its section of `ifmessagebox.txt`, its size, and its question, its
/// field and its buttons.
const SECTION: &str = "MsgBoxMakeItem";
const BOX_SIZE: (f32, f32) = (286.0, 160.0);
const ASKS: i32 = 114;
const FIELD: i32 = 116;
const YES: i32 = 111;
const NO: i32 = 110;
const SHOWN: [i32; 6] = [FIELD, 115, ASKS, 112, YES, NO];
/// So many can be ordered at a time [F OpenVSRO, e404152d5].
const MOST: u64 = 20;

/// The bits of the posts in the guild: the master may order everything, and the smith and the
/// trainer have an administrator each.
const MASTER: u8 = 1;

fn administrator(maker: Maker) -> u8 {
    match maker {
        Maker::Smith => 8,
        Maker::Trainer => 16,
    }
}

/// The window, which stays while the player talks to the NPC.
#[derive(Component)]
pub struct ForgeWindow {
    npc: Entity,
}

/// On the window, until the box is drawn that asks how many of this ware are made.
#[derive(Component)]
pub struct Wanted(u32);

/// A line of the order, or its bar, by its `ID`.
#[derive(Component)]
pub struct Line(i32);

/// The picture of what is made.
#[derive(Component)]
pub struct Picture;

/// What a press of a button does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Make(u32),
    Take,
    Cancel,
}

/// The box that asks how many of this ware are to be made.
#[derive(Component)]
pub struct ForgeBox(u32);

/// The field of that box.
#[derive(Component)]
pub struct Pieces;

enum Wish {
    Make(u16),
    Take(u16),
    Cancel,
}

/// The NPC that the window is for, and what it said.
#[derive(SystemParam)]
pub struct Counter<'w, 's> {
    forge: Res<'w, FortressForge>,
    windows: Query<'w, 's, &'static ForgeWindow>,
    ids: Query<'w, 's, &'static NetworkId>,
}

impl Counter<'_, '_> {
    /// The trainer has requests of its own for the same wishes.
    fn request(&self, item: u32, wish: Wish) -> Option<SiegeRequest> {
        let now = self.forge.0.as_ref()?;
        let npc = self.windows.single().ok()?.npc;
        let target = self.ids.get(npc).ok()?.0;
        let fortress_id = now.fortress_id;
        let ask = match (now.maker, wish) {
            (Maker::Smith, Wish::Make(count)) => SiegeAsk::ForgeOrder {
                fortress_id,
                item,
                count,
            },
            (Maker::Smith, Wish::Take(count)) => SiegeAsk::ForgeCollect {
                fortress_id,
                item,
                count,
            },
            (Maker::Smith, Wish::Cancel) => SiegeAsk::ForgeCancel { fortress_id, item },
            (Maker::Trainer, Wish::Make(count)) => SiegeAsk::TrainingOrder {
                fortress_id,
                item,
                count,
            },
            (Maker::Trainer, Wish::Take(count)) => SiegeAsk::TrainingCollect {
                fortress_id,
                item,
                count,
            },
            (Maker::Trainer, Wish::Cancel) => SiegeAsk::TrainingCancel { fortress_id, item },
        };
        Some(SiegeRequest { target, ask })
    }
}

/// What the smith or the trainer of the fortress makes, what needs the lowest level first: the
/// trainer the scrolls that call a beast of burden, and the smith the rest.
pub fn wares(tables: &Tables, fortress_id: u32, maker: Maker) -> Vec<u32> {
    let row = |item: u32| tables.item_data.get(&(item as i32));
    let is_beast = |item| row(item).and_then(|row| row.type_ids()) == Some((3, 3, 3, 2));
    let all = tables.forge_wares.rows().iter();
    let mut wares: Vec<u32> = all
        .filter(|ware| ware.fortress_id == fortress_id)
        .map(|ware| ware.item)
        .filter(|item| is_beast(*item) == (maker == Maker::Trainer))
        .collect();
    wares.sort_by_key(|item| row(*item).and_then(|row| row.required_level()));
    wares
}

fn name(tables: &Tables, item: u32) -> &str {
    let row = tables.item_data.get(&(item as i32));
    let key = row.and_then(|row| row.name_key());
    key.and_then(|key| tables.text_names.name(key))
        .unwrap_or_default()
}

fn picture(tables: &Tables, item: u32) -> Option<String> {
    let row = tables.item_data.get(&(item as i32));
    row.and_then(|row| row.icon_path())
}

/// How much of the order is done, from 0 to 1. An administrator in the guild makes it faster, as
/// the server reckons it.
fn done(tables: &Tables, roster: &GuildRoster, forge: &Forge, job: &Job, left: u64) -> f32 {
    let mut wares = tables.forge_wares.rows().iter();
    let ware = wares.find(|ware| (ware.fortress_id, ware.item) == (forge.fortress_id, job.item));
    let minutes = ware.map_or(0, |ware| ware.minutes);
    let bit = administrator(forge.maker);
    let guild = roster.data.as_ref();
    let mut members = guild.iter().flat_map(|guild| &guild.members);
    let rate = match members.any(|member| member.fortress_position & bit != 0) {
        true => 0.85,
        false => 1.0,
    };
    let whole = 60.0 * minutes as f32 * f32::from(job.count) * rate;
    if left == 0 || whole == 0.0 {
        return 1.0;
    }
    (1.0 - left as f32 / whole).clamp(0.0, 1.0)
}

/// How long it still takes: below an hour in begun minutes, below a minute in seconds.
fn left_text(ui: &ClientUiStrings, seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    let parts = match (days, hours, minutes) {
        (0, 0, 0) => vec![(seconds, SECONDS)],
        (0, 0, _) => vec![(minutes + 1, MINUTES)],
        (0, ..) => vec![(hours, HOURS), (minutes, MINUTES)],
        _ => vec![(days, DAYS), (hours, HOURS), (minutes, MINUTES)],
    };
    let word = |(key, english): UiText| ui.get_or(key, english).trim().to_owned();
    let parts: Vec<String> = parts
        .into_iter()
        .map(|(count, unit)| format!("{count} {}", word(unit)))
        .collect();
    format!("{} : {}", word(REMAINS), parts.join(" "))
}

/// How many seconds the order still takes, a begun one as a whole one.
fn seconds_left(job: &Job, now: Duration) -> u64 {
    job.done_at.saturating_sub(now).as_secs_f32().ceil() as u64
}

/// The one tab of the window, which the original draws in code.
fn tab(words: &str) -> Element {
    let rect = Value::Rect {
        x: 25,
        y: 55,
        width: 72,
        height: 24,
    };
    let entries = [
        ("Rect", rect),
        ("DDJ", Value::Str(TAB_ART.to_owned())),
        ("Text", Value::Str(words.to_owned())),
        ("HAlign", Value::Integer(1)),
        ("VAlign", Value::Integer(1)),
    ];
    Element {
        name: "TAB".to_owned(),
        typ: "CIFStatic".to_owned(),
        entries: entries.map(|(key, value)| (key.to_owned(), value)).into(),
    }
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// What a smith said is not kept for the next game.
pub fn close(mut forge: ResMut<FortressForge>) {
    forge.0 = None;
}

fn press_close(_: On<Activate>, mut forge: ResMut<FortressForge>) {
    forge.0 = None;
}

/// Opens the window for what the NPC said, and shuts it when that is dropped, with the box that
/// asks. It is for the NPC that the player talks to, and ends with that talk.
pub fn show_window(
    mut forge: ResMut<FortressForge>,
    (state, cameras): (Res<NpcDialogState>, Query<Entity, With<Camera2d>>),
    (windows, asking): (Query<(Entity, &ForgeWindow)>, Query<Entity, With<ForgeBox>>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let npc = state.npc();
    let open = windows.iter().next();
    let talking = open.map_or(npc.is_some(), |(_, window)| Some(window.npc) == npc);
    if !talking {
        forge.set_if_neq(FortressForge(None));
    }
    let Some(now) = &forge.0 else {
        for shown in windows.iter().map(|(window, _)| window).chain(&asking) {
            commands.entity(shown).despawn();
        }
        return;
    };
    let (None, Some(npc), Ok(camera)) = (open, npc, cameras.single()) else {
        return;
    };
    let trees = [WINDOW_FILE, ROW_FILE].map(|file| layouts.get(file, &files));
    let [Some(tree), Some(rows)] = trees else {
        return;
    };
    let mut sections = tree.0.iter();
    let Some(list) = sections.find_map(|section| control_by_id(section, LIST)) else {
        return;
    };

    let (title, (key, english)) = match now.maker {
        Maker::Smith => (PRODUCTION, SIEGE_WEAPONS),
        Maker::Trainer => (TRAINING, VEHICLES),
    };
    let LayoutWindow { content, scale } = open_layout_window(
        &mut commands,
        (&asset_server, &fonts, &tables),
        camera,
        ForgeWindow { npc },
        SIZE,
        title,
        press_close,
    );
    let ui = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    let mut controls = vec![tab(ui.get_or(key, english))];
    let sections = tree.0.iter().rev();
    controls.extend(sections.flat_map(|section| section.structs.iter().cloned()));
    for (id, percent) in MARKS.into_iter().zip((0..).step_by(25)) {
        change(&mut controls, id, "Text", Value::Str(format!("{percent}%")));
    }
    let parts = spawn_controls(
        &mut commands,
        &asset_server,
        ui,
        &font,
        controls.iter(),
        content,
        scale,
    );
    for id in [NAME, LEFT, COUNT] {
        if let Some(text) = parts.text_by_id.get(&id) {
            commands.entity(*text).insert((Line(id), Text::default()));
        }
    }
    if let Some(bar) = parts.by_id.get(&BAR) {
        commands.entity(*bar).insert((Line(BAR), Gauge(0.0)));
    }
    if let Some(slot) = parts.by_id.get(&PICTURE) {
        commands.entity(*slot).insert(Picture);
    }
    for (id, does) in [(TAKE, Does::Take), (CANCEL, Does::Cancel)] {
        if let Some(button) = parts.by_id.get(&id) {
            commands.entity(*button).insert(does).observe(press);
        }
    }

    let (x, y, width, height) = control_rect(list);
    // The way of the thumb: between the two arrows, and shorter by the thumb itself.
    let bar = (x + width - ARROW, y + ARROW, ARROW, height - 3.0 * ARROW);
    let place = (x, y, ROW_SIZE.0, height);
    let mut list = Entity::PLACEHOLDER;
    commands.entity(content).with_children(|content| {
        list = spawn_scroll_list(content, &asset_server, place, bar, ROW_SIZE.1, scale).id();
    });
    let wares = wares(&tables, now.fortress_id, now.maker);
    for row in 0..wares.len().max(ROWS) {
        let ware = wares.get(row).copied();
        let shown: &[i32] = match ware {
            Some(_) => &[GROUND, ICON, WARE, MAKE],
            None => &[GROUND],
        };
        let sections = rows.0.iter();
        let cells: Vec<&Element> = sections
            .flat_map(|section| shown.iter().filter_map(|id| control_by_id(section, *id)))
            .collect();
        let at = abs_node(
            (0.0, row as f32 * ROW_SIZE.1, ROW_SIZE.0, ROW_SIZE.1),
            scale,
        );
        let row = commands.spawn((at, ChildOf(list))).id();
        let cells = spawn_controls(
            &mut commands,
            &asset_server,
            ui,
            &font,
            // The upper ones come first.
            cells.into_iter().rev(),
            row,
            scale,
        );
        let Some(ware) = ware else {
            continue;
        };
        if let Some(text) = cells.text_by_id.get(&WARE) {
            let named = Text::new(name(&tables, ware));
            commands.entity(*text).insert(named);
        }
        if let (Some(slot), Some(art)) = (cells.by_id.get(&ICON), picture(&tables, ware)) {
            commands.entity(*slot).insert(drawn(&asset_server, art));
        }
        if let Some(button) = cells.by_id.get(&MAKE) {
            let make = Does::Make(ware);
            commands.entity(*button).insert(make).observe(press);
        }
    }
}

fn drawn(asset_server: &AssetServer, art: String) -> ImageNode {
    ImageNode {
        image: asset_server.load(art),
        image_mode: NodeImageMode::Stretch,
        ..default()
    }
}

/// Shows the order and which buttons there are for it, when the NPC said something, when a post
/// changed, and each second for the time that is left. Only the master and the administrator of
/// the NPC may press them [F OpenVSRO, e404152d5].
pub fn show_job(
    forge: Res<FortressForge>,
    (holders, roster, vitals): (Res<FortressHolders>, Res<GuildRoster>, Res<PlayerVitals>),
    (tables, asset_server, time): (Res<Tables>, Res<AssetServer>, Res<Time>),
    (added, mut last): (Query<(), Added<ForgeWindow>>, Local<Option<u64>>),
    (mut texts, mut bars, pictures, mut buttons): (
        Query<(&Line, &mut Text)>,
        Query<&mut Gauge, With<Line>>,
        Query<Entity, With<Picture>>,
        Query<(Entity, &Does, &mut Visibility)>,
    ),
    mut commands: Commands,
) {
    let Some(now) = &forge.0 else {
        return;
    };
    let job = now.job.as_ref();
    let left = job.map(|job| seconds_left(job, time.elapsed()));
    let told = forge.is_changed() || holders.is_changed() || roster.is_changed();
    if !told && *last == left && added.is_empty() {
        return;
    }
    *last = left;

    for (line, mut text) in &mut texts {
        let words = match (line.0, job, left) {
            (NAME, Some(job), _) => name(&tables, job.item).to_owned(),
            (COUNT, Some(job), _) => job.count.to_string(),
            (LEFT, _, Some(left @ 1..)) => left_text(&tables.ui_strings, left),
            _ => String::new(),
        };
        text.set_if_neq(Text(words));
    }
    let full = job.zip(left);
    let full = full.map_or(0.0, |(job, left)| done(&tables, &roster, now, job, left));
    for mut bar in &mut bars {
        bar.set_if_neq(Gauge(full));
    }
    let art = job.and_then(|job| picture(&tables, job.item));
    for slot in &pictures {
        let mut slot = commands.entity(slot);
        match art.clone() {
            Some(art) => slot.insert(drawn(&asset_server, art)),
            None => slot.remove::<ImageNode>(),
        };
    }

    let post = holders.post(now.fortress_id, &roster, &vitals.name);
    let may = post.is_some_and(|post| post & (MASTER | administrator(now.maker)) != 0);
    for (button, does, mut shown) in &mut buttons {
        let (here, free) = match does {
            Does::Make(_) => (true, job.is_none()),
            Does::Take => (left == Some(0), true),
            Does::Cancel => (left.is_some_and(|left| left > 0), true),
        };
        shown.set_if_neq(match here {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
        let mut button = commands.entity(button);
        match may && free {
            true => button.remove::<InteractionDisabled>(),
            false => button.insert(InteractionDisabled),
        };
    }
}

/// Making asks how many first, and giving up asks as well. Of what is done one stack is taken at
/// a time: the original asks for all of it, which its server refuses above a stack.
fn press(
    press: On<Activate>,
    (buttons, windows): (Query<&Does>, Query<Entity, With<ForgeWindow>>),
    (counter, out): (Counter, NetOut),
    mut pending: ResMut<PendingPetition>,
    mut boxes: MessageBoxes,
) {
    let job = counter.forge.0.as_ref().and_then(|now| now.job.as_ref());
    match (buttons.get(press.entity), job) {
        (Ok(Does::Make(item)), None) => {
            for window in &windows {
                boxes.commands.entity(window).insert(Wanted(*item));
            }
        }
        (Ok(Does::Take), Some(job)) => {
            let row = boxes.tables.item_data.get(&(job.item as i32));
            let stack = row.and_then(|row| row.max_stack()).unwrap_or(1);
            let count = job.count.min(stack.try_into().unwrap_or(u16::MAX));
            if let Some(request) = counter.request(job.item, Wish::Take(count)) {
                out.send(request);
            }
        }
        (Ok(Does::Cancel), Some(job)) => {
            let named = name(&boxes.tables, job.item);
            let lines = vec![format_template(&boxes.word(ASK_CANCEL), &[named])];
            if let Some(request) = counter.request(job.item, Wish::Cancel) {
                pending.0 = Some(Question::Fortress { request, lines });
            }
        }
        _ => {}
    }
}

/// The number in the box starts at none, as in the original. While the file of its layout is
/// loading, it is tried again each frame.
pub fn ask_how_many(
    wanted: Query<(Entity, &Wanted)>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    let Ok((window, &Wanted(item))) = wanted.single() else {
        return;
    };
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    boxes.commands.entity(window).remove::<Wanted>();
    let words = format_template(&boxes.word(ASK_MAKE), &[name(&boxes.tables, item)]);
    change(&mut controls, ASKS, "Text", Value::Str(words));
    let root = (
        ForgeBox(item),
        Name::from("Fortress Smith Order"),
        DespawnOnExit(SceneState::GameWorld),
    );
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let Some(asked) = boxes.open(root, BOX_SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| SHOWN.contains(&id));
    let [field, yes, no] = [FIELD, YES, NO].map(|id| drawn.by_id[&id]);
    boxes.button(yes, "ifcommon/com_button").observe(order);
    boxes.button(no, "ifcommon/com_button").observe(give_up);
    boxes.answers(&asked, yes, no);
    let mut field = boxes.number_field(field, 0, MOST);
    field.insert(Pieces);
    focus.set(field.id(), FocusCause::Navigated);
}

/// A number above what can be ordered at a time becomes that.
pub fn watch_number(mut fields: Query<&mut EditableText, With<Pieces>>) {
    for field in &mut fields {
        read_number(field, MOST);
    }
}

/// No number and none at all order nothing.
fn order(
    _: On<Activate>,
    asking: Query<(Entity, &ForgeBox)>,
    mut fields: Query<&mut EditableText, With<Pieces>>,
    (counter, out): (Counter, NetOut),
    mut commands: Commands,
) {
    let (Ok((asked, ForgeBox(item))), Ok(field)) = (asking.single(), fields.single_mut()) else {
        return;
    };
    commands.entity(asked).despawn();
    let Some(count @ 1..) = read_number(field, MOST) else {
        return;
    };
    if let Some(request) = counter.request(*item, Wish::Make(count as u16)) {
        out.send(request);
    }
}

fn give_up(_: On<Activate>, asking: Query<Entity, With<ForgeBox>>, mut commands: Commands) {
    for asked in &asking {
        commands.entity(asked).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use packets::agent::siege_request::{ForgeInfo, ForgeJob, SiegeDone};
    use sro_textdata::itemdata::ItemData;
    use sro_textdata::names::TextdataNames;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::message_box::testing::{control, file_comes};
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::siege::test::hear;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::character_info::CharacterInfo;
    use crate::plugins::player::Player;
    use crate::plugins::textdata::{ClientItemData, ClientTextNames};

    const UID: u32 = 7;
    const BOMB: u32 = 11;
    const FLAG: u32 = 12;
    const LIZARD: u32 = 13;
    const AWAY: u32 = 14;

    /// The smith of the fortress 1 makes a bomb from the level 30 and a flag from the level 20,
    /// each in 10 minutes, and its trainer raises a lizard. The flag 14 is of another fortress.
    fn tables() -> Tables {
        let ware = |(fortress, item)| format!("1\t{fortress}\t{item}\t100\t5\t10\t");
        let wares = [(1, BOMB), (1, LIZARD), (1, FLAG), (3, AWAY)].map(ware);
        let item = |id: u32, name: &str, types: [u8; 2], level: u8| {
            let mut row = vec![String::from("0"); 161];
            row[1] = id.to_string();
            row[5] = format!("SN_{name}");
            for (field, kind) in (9..).zip([3, 3, types[0], types[1]]) {
                row[field] = kind.to_string();
            }
            row[33] = level.to_string();
            row[57] = "5".to_owned();
            (id as i32, test_row(row))
        };
        let items = [
            item(BOMB, "BOMB", [8, 1], 30),
            item(FLAG, "FLAG", [8, 1], 20),
            item(LIZARD, "LIZARD", [3, 2], 10),
            item(AWAY, "AWAY", [8, 1], 1),
        ];
        let named = ["BOMB", "FLAG", "LIZARD"].map(|it| (format!("SN_{it}"), it.to_owned()));
        Tables {
            forge_wares: Table::parse(&wares.join("\n")).expect("rows of the file"),
            item_data: ClientItemData::from_data(ItemData(items.into())),
            text_names: ClientTextNames::from_table(TextdataNames(named.into())),
            ..default()
        }
    }

    /// The player `name` is of the guild "Roadmen", which holds the fortress 1, and talks to an
    /// NPC of it. The second is its server.
    fn talk(name: &str) -> (App, TcpStream) {
        let mut app = hud_app();
        let controls = [
            ("LIST", LIST),
            ("NAME", NAME),
            ("LEFT", LEFT),
            ("COUNT", COUNT),
            ("TAKE", TAKE),
            ("CANCEL", CANCEL),
        ];
        plant_tree(&mut app, WINDOW_FILE, &controls);
        plant_tree(&mut app, ROW_FILE, &[("WARE", WARE), ("MAKE", MAKE)]);
        app.insert_resource(tables());
        let mut guild = record();
        // the server gives it to the master of every guild
        guild.members[1].fortress_position = MASTER;
        app.insert_resource(FortressHolders::with(1, &guild.name, "Master"));
        let world = app.world_mut();
        world.resource_mut::<GuildRoster>().data = Some(guild);
        let info = CharacterInfo {
            name: Some(name.to_owned()),
            ..default()
        };
        world.spawn((Player, info));
        let (connection, server) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        let npc = world.spawn(NetworkId(UID)).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        (app, server)
    }

    /// So many bombs are ordered, and take so many seconds.
    fn bombs(count: u16, seconds: i64) -> ForgeInfo {
        let job = ForgeJob {
            item: BOMB,
            count,
            finished: u8::from(seconds == 0),
            seconds,
        };
        ForgeInfo {
            fortress_id: 1,
            job: Some(job),
        }
    }

    fn nothing() -> ForgeInfo {
        ForgeInfo {
            fortress_id: 1,
            job: None,
        }
    }

    /// The names in the list from above, and the buttons that can be pressed.
    fn shown(app: &mut App) -> (Vec<String>, Vec<Does>) {
        let world = app.world_mut();
        let mut names = world.query::<(&Name, &Children)>();
        let mut texts = world.query::<&Text>();
        let mut rows = Vec::new();
        for (name, children) in names.iter(world) {
            if name.as_str() == "WARE" {
                let text = children
                    .iter()
                    .find_map(|child| texts.get(world, child).ok());
                rows.extend(text.map(|text| text.0.clone()));
            }
        }
        let mut buttons =
            world.query_filtered::<(&Does, &Visibility), Without<InteractionDisabled>>();
        let buttons = buttons.iter(world);
        let free = buttons.filter(|(_, shown)| **shown != Visibility::Hidden);
        (rows, free.map(|(does, _)| *does).collect())
    }

    fn lines(app: &mut App) -> [String; 3] {
        let world = app.world_mut();
        let mut lines = world.query::<(&Line, &Text)>();
        [NAME, COUNT, LEFT].map(|id| {
            let mut lines = lines.iter(world);
            let line = lines.find(|(line, _)| line.0 == id);
            line.expect("a line of the order").1 .0.clone()
        })
    }

    fn button(app: &mut App, does: Does) -> Entity {
        let world = app.world_mut();
        let mut buttons = world.query::<(Entity, &Does)>();
        let button = buttons.iter(world).find(|(_, it)| **it == does);
        button.expect("a button for it").0
    }

    /// What goes out for a press. The end of the frame writes it, so it is looked at before.
    fn press(app: &mut App, entity: Entity) -> Vec<(u16, Vec<u8>)> {
        let world = app.world_mut();
        world.trigger(Activate { entity });
        let mut connections = world.query::<&SilkroadConnection>();
        let sent = connections.single(world).expect("the server").queued();
        app.update();
        sent
    }

    #[test]
    fn the_window_shows_the_wares_and_the_one_order() {
        let (mut app, _server) = talk("Master");
        hear(&mut app, SiegeDone::Forge(nothing()));
        let make = [FLAG, BOMB].map(Does::Make).to_vec();
        let both = ["FLAG", "BOMB"].map(str::to_owned).to_vec();
        assert_eq!(shown(&mut app), (both.clone(), make));
        assert_eq!(lines(&mut app), ["", "", ""]);

        hear(&mut app, SiegeDone::Forge(bombs(2, 630)));
        assert_eq!(shown(&mut app), (both.clone(), vec![Does::Cancel]));
        let left = "Remaining time : 11 Minutes";
        assert_eq!(lines(&mut app), ["BOMB", "2", left]);

        hear(&mut app, SiegeDone::Forge(bombs(2, 0)));
        assert_eq!(shown(&mut app), (both, vec![Does::Take]));
        assert_eq!(lines(&mut app), ["BOMB", "2", ""]);

        app.insert_resource(NpcDialogState::default());
        app.update();
        app.update();
        let mut windows = app.world_mut().query::<&ForgeWindow>();
        assert_eq!(
            windows.iter(app.world()).count(),
            0,
            "it ends with the talk"
        );
    }

    /// Who has no post for it only looks on.
    #[test]
    fn the_trainer_raises_beasts_for_who_has_the_post() {
        let (mut app, _server) = talk("Grunt");
        hear(&mut app, SiegeDone::Training(nothing()));
        let lizard = vec!["LIZARD".to_owned()];
        assert_eq!(shown(&mut app), (lizard.clone(), Vec::new()));

        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        for member in &mut roster.data.as_mut().expect("the guild").members {
            member.fortress_position = administrator(Maker::Trainer);
        }
        app.update();
        app.update();
        assert_eq!(shown(&mut app), (lizard, vec![Does::Make(LIZARD)]));
    }

    /// Of ten bombs, one stack of five is taken at a time.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind, the
    /// fortress, the ware and how many.
    #[test]
    fn an_order_says_how_many_and_is_taken_by_the_stack() {
        let (mut app, _server) = talk("Master");
        hear(&mut app, SiegeDone::Forge(nothing()));
        let ordered = (0x705E, vec![7, 0, 0, 0, 14, 1, 0, 0, 0, 12, 0, 0, 0, 20, 0]);
        for (number, order) in [("0", vec![]), ("25", vec![ordered])] {
            let make = button(&mut app, Does::Make(FLAG));
            assert_eq!(press(&mut app, make), []);
            file_comes(&mut app, SECTION, SHOWN);
            let mut fields = app
                .world_mut()
                .query_filtered::<&mut EditableText, With<Pieces>>();
            let mut typed = fields.single_mut(app.world_mut()).expect("one field");
            *typed = EditableText::new(number);
            let yes = control(app.world_mut(), YES).expect("the yes of the box");
            assert_eq!(press(&mut app, yes), order, "{number}");
            let mut boxes = app.world_mut().query::<&ForgeBox>();
            assert_eq!(boxes.iter(app.world()).count(), 0);
        }
        hear(&mut app, SiegeDone::Forge(bombs(10, 0)));
        let take = button(&mut app, Does::Take);
        let taken = (0x705E, vec![7, 0, 0, 0, 16, 1, 0, 0, 0, 11, 0, 0, 0, 5, 0]);
        assert_eq!(press(&mut app, take), [taken]);
    }

    #[test]
    fn the_time_that_is_left_is_told_and_drawn() {
        let ui = ClientUiStrings::default();
        for (seconds, told) in [
            (90_061, "1 Day 1 Hours 1 Minutes"),
            (3_600, "1 Hours 0 Minutes"),
            (60, "2 Minutes"),
            (59, "59 Second"),
        ] {
            assert_eq!(left_text(&ui, seconds), format!("Remaining time : {told}"));
        }

        let forge = Forge {
            fortress_id: 1,
            maker: Maker::Smith,
            job: None,
        };
        let job = Job {
            item: BOMB,
            count: 2,
            done_at: Duration::ZERO,
        };
        let mut roster = GuildRoster::default();
        assert_eq!(done(&tables(), &roster, &forge, &job, 600), 0.5);
        let mut guild = record();
        guild.members[0].fortress_position = administrator(Maker::Smith);
        roster.data = Some(guild);
        assert_eq!(done(&tables(), &roster, &forge, &job, 510), 0.5);
    }
}
