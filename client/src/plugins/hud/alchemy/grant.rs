//! The window "Att.Grant", in which a smith gives a costume a magic option for nothing.
//!
//! Its size is from `resinfo/ginterface.txt`, its controls are those of
//! `resinfo/ifgrantmagicattributewnd.txt` [F OpenVSRO, e404152d5:
//! `CIFGrantMagicAttributeWnd`].
//!
//! The player drops a costume of its bag on the window, which says how many options it has
//! room for and lists those that it can have and has not. "Confirm" asks for the picked one
//! (0x34A9), and the answer (0x34AA) has the costume as it is then.
//!
//! **Three stated deviations (ADR 0009).** The line about the costume breaks, as it is longer
//! than its box in English. Its number stands without the word that makes "4Unit" of it. And
//! who closes the window is back at the talk with the smith, as after a store.

use std::collections::HashMap;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::character_data::{ItemTypeData, MagicParam};
use packets::agent::magic_option::{MagicOptionGrantRequest, MagicOptionGrantResponse};

use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::textdata::magicoption::MagicOptionRow;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::community::page::{caption, spawn_row, spawn_tree, text_font, ROW_PITCH};
use crate::plugins::hud::game_window::{
    abs_node, spawn_game_window_with, GameWindowStyle, WindowGeometry,
};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::DragGhost;
use crate::plugins::hud::layout::HudLayouts;
use crate::plugins::hud::modal_dialog::Area;
use crate::plugins::hud::npc_dialog::guild::AtNpc;
use crate::plugins::hud::npc_dialog::model::OpenGrant;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::storage::model::HoverTeller;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::scenes::SceneState;

const WINDOW_FILE: &str = "ifgrantmagicattributewnd.txt";
const TITLE: (&str, &str) = ("UIIT_STT_ALCHEMYBOX_ENCHANT_MAGIC_PARAM", "Att.Grant");
const GUIDE: (&str, &str) = (
    "UIIT_STT_AVATAR_MAGICOPTION_GUIDE",
    "Insert avatar item and choose the magic option you wish to grant.",
);
const SIZE: (f32, f32) = (272.0, 395.0);

/// The list and its bar. The file has five rows for it, which it makes itself.
const OPTIONS: Area = (20.0, 226.0, 215.0, 119.0);
const OPTIONS_BAR: Area = (235.0, 242.0, 16.0, 71.0);
const ROWS: usize = 5;

/// The line about the costume, with a second row for its end.
const ROOM: Area = (90.0, 73.0, 153.0, 30.0);
const ROOM_COLOR: Color = Color::srgb(1.0, 204.0 / 255.0, 38.0 / 255.0);

/// The `ID`s of the plate behind the slot, the buttons, the slot, the guide and the cap over
/// the bar.
const PLATE_ID: i32 = 1;
const CONFIRM_ID: i32 = 5;
const CANCEL_ID: i32 = 6;
const SLOT_ID: i32 = 8;
const GUIDE_ID: i32 = 10;
const CAP_ID: i32 = 31;

/// The codes of [`Refusal::MagicOption`] that the client finds itself.
const NO_ROOM: u16 = 6;
const NO_COSTUME: u16 = 8;

/// On the root of the window.
#[derive(Component, Default, PartialEq)]
pub struct GrantWindow {
    /// Where the costume in the slot lies in the bag.
    costume: Option<u8>,
    /// The code name of the picked option.
    picked: Option<String>,
}

/// What shows the costume, on the root of the window too, and the scale all of it has.
#[derive(Component)]
pub struct Shown {
    slot: Entity,
    room: Entity,
    list: Entity,
    s: f32,
}

/// Where a costume can be dropped.
#[derive(Component)]
pub struct DropPlace;

#[derive(Component)]
pub struct CostumeSlot;

/// On the row of the option with this code name.
#[derive(Component)]
struct OptionRow(String);

/// The row of the costume in `slot` of the bag and the options that it has. A flag is none, as
/// it can have none.
fn costume<'a>(
    bag: &'a Inventory,
    slot: u8,
    tables: &'a Tables,
) -> Option<(&'a ItemDataRow, &'a [MagicParam])> {
    let item = bag.get(slot)?;
    let row = tables.item_data.get(&(item.ref_id as i32))?;
    let is_one = matches!(row.type_ids(), Some((3, 1, 13, 1..=3)));
    match &item.data {
        ItemTypeData::Equipment(equipment) if is_one => Some((row, &equipment.mag_params)),
        _ => None,
    }
}

/// The options that the costume `row`, which `has` these, can have besides.
fn options<'a>(
    row: &ItemDataRow,
    has: &[MagicParam],
    tables: &'a Tables,
) -> Vec<&'a MagicOptionRow> {
    let kind = row
        .type_ids()
        .map_or((0, 0), |(_, _, kind, piece)| (kind, piece));
    let all = tables.magic_option_assign.allowed(kind.0, kind.1);
    let all = all.unwrap_or_default().iter();
    all.filter_map(|name| tables.magic_options.named(name))
        .filter(|option| has.iter().all(|own| own.kind != option.id))
        .collect()
}

/// For how many options the costume `row` has room besides those that it `has`.
fn room(row: &ItemDataRow, has: &[MagicParam]) -> usize {
    usize::from(row.most_magic_options).saturating_sub(has.len())
}

fn room_line(row: &ItemDataRow, room: usize, ui: &ClientUiStrings) -> String {
    let (key, fallback) = match row.type_ids() {
        Some((_, _, _, 1)) => ("UIIT_STT_SILKMALL_HAT", "Hat"),
        Some((_, _, _, 2)) => ("UIIT_STT_SILKMALL_DRESS", "Dress"),
        _ => ("UIIT_STT_SILKMALL_ATTACH", "Attachment"),
    };
    let label = ui.get_or(
        "UIIT_STT_AVATAR_MAGICOPTION_ADD_COUNT",
        "No. of additional options",
    );
    format!("{} - {label}: {room}", ui.get_or(key, fallback))
}

pub fn request_layout(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, WINDOW_FILE);
}

/// Whether the file has this control for the list.
fn is_of_the_list(control: &Element) -> bool {
    let id = control.entries.get("ID");
    matches!(id, Some(Value::Integer(32 | 40..=44)))
}

/// A smith agreed to it. The bag opens too.
pub fn open_grant(
    mut asked: MessageReader<OpenGrant>,
    ids: Query<&NetworkId>,
    open: Query<(), With<GrantWindow>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    cameras: Query<Entity, With<Camera2d>>,
    mut bag: ResMut<InventoryState>,
    mut commands: Commands,
) {
    let smith = asked
        .read()
        .last()
        .and_then(|asked| ids.get(asked.npc).ok());
    let tree = layouts.get(WINDOW_FILE, &files);
    let (Some(smith), Some(tree), Ok(camera), true) =
        (smith, tree, cameras.single(), open.is_empty())
    else {
        return;
    };
    bag.open = true;
    let s = hud_scale();
    let strings = &tables.ui_strings;
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        strings.get_or(TITLE.0, TITLE.1),
        WindowGeometry {
            outer: SIZE,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        s,
        GameWindowStyle::default(),
    );
    let root = window.root;
    let close = move |_: On<Activate>, mut commands: Commands| {
        commands.entity(root).despawn();
    };
    let closing = window.expect_close_button();
    commands.entity(closing).observe(close);

    // Each section of the file lies over the one before it.
    let mut controls: HashMap<i32, Entity> = HashMap::new();
    let mut texts: HashMap<i32, Entity> = HashMap::new();
    for section in tree.0.iter() {
        let own = section.structs.iter();
        let parts = spawn_tree(
            &mut commands,
            &asset_server,
            strings,
            &TextFont::from(fonts.two.clone()),
            own.filter(|control| !is_of_the_list(control)),
            window.content,
            s,
        );
        controls.extend(parts.by_id);
        texts.extend(parts.text_by_id);
    }
    let control = |id: i32| controls.get(&id).copied();
    let (Some(plate), Some(slot), Some(confirm), Some(cancel)) = (
        control(PLATE_ID),
        control(SLOT_ID),
        control(CONFIRM_ID),
        control(CANCEL_ID),
    ) else {
        error!("{WINDOW_FILE} lacks a control of the window");
        commands.entity(root).despawn();
        return;
    };
    let touched = || (Hovered::default(), Pickable::default());
    commands.entity(plate).insert((DropPlace, touched()));
    commands
        .entity(slot)
        .insert((CostumeSlot, DropPlace, touched()))
        .observe(on_slot);
    commands
        .entity(confirm)
        .insert((Button, touched()))
        .observe(on_confirm);
    commands
        .entity(cancel)
        .insert((Button, touched()))
        .observe(close);
    // Its `Text` is the key of nothing, and the original draws nothing for it.
    if let Some(text) = texts.get(&CAP_ID) {
        commands.entity(*text).despawn();
    }
    if let Some(text) = texts.get(&GUIDE_ID) {
        let guide = strings.get_plain_or(GUIDE.0, GUIDE.1);
        commands.entity(*text).insert(Text::new(guide));
    }
    let room = commands.spawn((
        ChildOf(window.content),
        Text::default(),
        text_font(&fonts, s),
        TextColor(ROOM_COLOR),
        abs_node(ROOM, s),
        Pickable::IGNORE,
    ));
    let room = room.id();
    let mut list = Entity::PLACEHOLDER;
    commands.entity(window.content).with_children(|content| {
        let (list_at, bar) = (OPTIONS, OPTIONS_BAR);
        list = spawn_scroll_list(content, &asset_server, list_at, bar, ROW_PITCH, s).id();
    });
    commands.entity(root).insert((
        GrantWindow::default(),
        Shown {
            slot,
            room,
            list,
            s,
        },
        AtNpc(smith.0),
        DespawnOnExit(SceneState::GameWorld),
        Stand::Middle,
    ));
}

/// What is dropped on the window comes into its slot if it is a costume, and stays where it
/// lies in the bag.
pub fn place_costume(
    buttons: Res<ButtonInput<MouseButton>>,
    places: Query<&Hovered, With<DropPlace>>,
    ghosts: Query<Entity, With<DragGhost>>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    mut windows: Query<&mut GrantWindow>,
    mut bag: ResMut<InventoryState>,
    mut refusals: MessageWriter<Refusal>,
    mut commands: Commands,
) {
    let left = MouseButton::Left;
    let drops = buttons.just_released(left) || buttons.just_pressed(left);
    if !drops || !places.iter().any(Hovered::get) {
        return;
    }
    let (Some(source), Ok(mut window)) = (bag.drag, windows.single_mut()) else {
        return;
    };
    bag.drag = None;
    for ghost in &ghosts {
        commands.entity(ghost).despawn();
    }
    let carried = inventories.single();
    if carried.is_ok_and(|bag| costume(bag, source, &tables).is_some()) {
        *window = GrantWindow {
            costume: Some(source),
            picked: None,
        };
    } else {
        refusals.write(Refusal::MagicOption(NO_COSTUME));
    }
}

/// Shows the costume in the slot, for how many options it has room, and those to pick from.
pub fn show_costume(
    mut windows: Query<(&mut GrantWindow, &Shown)>,
    inventories: Query<Ref<Inventory>, With<Player>>,
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let (Ok((mut window, shown)), Ok(bag)) = (windows.single_mut(), inventories.single()) else {
        return;
    };
    if !window.is_changed() && !bag.is_changed() {
        return;
    }
    let costume = window.costume.and_then(|slot| costume(&bag, slot, &tables));
    if costume.is_none() {
        window.set_if_neq(GrantWindow::default());
    }
    let (row, has) = costume.unzip();
    let (s, has) = (shown.s, has.unwrap_or_default());

    let line = row.map(|row| room_line(row, room(row, has), &tables.ui_strings));
    let line = Text::new(line.unwrap_or_default());
    commands.entity(shown.room).insert(line);
    let mut slot = commands.entity(shown.slot);
    slot.despawn_related::<Children>();
    if let Some(icon) = row.and_then(ItemDataRow::icon_path) {
        slot.with_child((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            ImageNode {
                image: asset_server.load(icon),
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Pickable::IGNORE,
        ));
    }

    let font = text_font(&fonts, s);
    let options = row.map_or(Vec::new(), |row| options(row, has, &tables));
    commands.entity(shown.list).despawn_related::<Children>();
    for row in 0..options.len().max(ROWS) {
        let option = options.get(row);
        let picked = option.is_some_and(|option| window.picked.as_ref() == Some(&option.codename));
        let list = (shown.list, OPTIONS.2);
        let mut plate = spawn_row(&mut commands, &asset_server, list, row, picked, s);
        if let Some(option) = option {
            let line = option.format(option.of_a_costume().into());
            plate
                .insert((
                    OptionRow(option.codename.clone()),
                    Button,
                    Hovered::default(),
                ))
                .observe(on_option)
                .with_child(caption(&line, &font, Color::WHITE, s));
        }
    }
}

/// The costume in the slot has a tooltip as in the bag.
pub fn track_costume_hover(
    slots: Query<&Hovered, With<CostumeSlot>>,
    windows: Query<&GrantWindow>,
    inventories: Query<&Inventory, With<Player>>,
    mut tooltip: HoverTeller,
) {
    let pointed = slots.iter().any(Hovered::get);
    let window = windows.single().ok().filter(|_| pointed);
    let slot = window.and_then(|window| window.costume);
    let bag = inventories.single().ok();
    tooltip.tell(bag.zip(slot).and_then(|(bag, slot)| bag.get(slot)));
}

/// 0x34AA: the costume has the option now, or a line says why not.
pub fn read_answer(
    mut answers: MessageReader<MagicOptionGrantResponse>,
    tables: Res<Tables>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    mut windows: Query<&mut GrantWindow>,
    mut refusals: MessageWriter<Refusal>,
    mut log: ResMut<SystemMessageLog>,
) {
    for answer in answers.read() {
        if let MagicOptionGrantResponse::Refused { code } = *answer {
            refusals.write(Refusal::MagicOption(code));
            continue;
        }
        let costume = answer.costume(&tables.item_data);
        let (Some(costume), Ok(mut bag)) = (costume, inventories.single_mut()) else {
            warn!("the costume of an answer (0x34AA) did not parse");
            continue;
        };
        bag.gain_item(costume);
        for mut window in &mut windows {
            window.picked = None;
        }
        log.tell(tables.ui_strings.get_or(
            "UIIT_MSG_AVATAR_MAGICOPTION_ADD",
            "Magic option has been added.",
        ));
    }
}

fn on_confirm(
    _: On<Activate>,
    windows: Query<&GrantWindow>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    out: NetOut,
    mut refusals: MessageWriter<Refusal>,
) {
    let (Ok(window), Ok(bag)) = (windows.single(), inventories.single()) else {
        return;
    };
    let (Some(slot), Some(option)) = (window.costume, &window.picked) else {
        return;
    };
    match costume(bag, slot, &tables) {
        None => {}
        Some((row, has)) if room(row, has) == 0 => {
            refusals.write(Refusal::MagicOption(NO_ROOM));
        }
        Some(_) => {
            let option = option.clone();
            out.send(MagicOptionGrantRequest { slot, option });
        }
    }
}

/// A press on the slot empties it, but not the one that drops a costume there.
fn on_slot(_: On<PointerPress>, bag: Res<InventoryState>, mut windows: Query<&mut GrantWindow>) {
    if let (None, Ok(mut window)) = (bag.drag, windows.single_mut()) {
        window.set_if_neq(GrantWindow::default());
    }
}

fn on_option(press: On<Activate>, rows: Query<&OptionRow>, mut windows: Query<&mut GrantWindow>) {
    if let (Ok(OptionRow(option)), Ok(mut window)) = (rows.get(press.entity), windows.single_mut())
    {
        window.picked = Some(option.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::character_data::{EquipmentData, InventoryItem, RentInfo};
    use sro_textdata::itemdata::ItemData;
    use sro_textdata::magicoptionassign::MagicOptionAssign;

    use super::*;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::npc_dialog::model::{DialogPage, NpcDialogState, MAGIC_OPTION};
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree, reached};
    use crate::plugins::textdata::{ClientItemData, ClientMagicOptionAssign, ClientMagicOptions};

    const STR: &str = "MATTR_AVATAR_STR";
    const STR_2: &str = "MATTR_AVATAR_STR_2";
    const HP: &str = "MATTR_AVATAR_HP";

    /// The ids of a dress and of a blade.
    const DRESS: u32 = 1;
    const BLADE: u32 = 2;

    /// A row of the itemdata with these last two type ids and room for two options.
    fn row(tid3: &str, tid4: &str) -> ItemDataRow {
        let mut columns = vec![String::from("0"); 161];
        for (at, value) in [(9, "3"), (10, "1"), (11, tid3), (12, tid4), (158, "2")] {
            columns[at] = value.to_owned();
        }
        test_row(columns)
    }

    fn equipment(slot: u8, ref_id: u32, options: &[u32]) -> Option<InventoryItem> {
        let options = options.iter().map(|&kind| MagicParam { kind, value: 1 });
        let equipment = EquipmentData {
            opt_level: 0,
            variance: 0,
            durability: 0,
            mag_params: options.collect(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        };
        Some(InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::Equipment(equipment),
        })
    }

    /// The window that a smith opened for who has a dress with an option for STR in slot 13
    /// of the bag and a blade in slot 14, and the other end of the connection.
    fn window() -> (App, TcpStream) {
        let mut app = hud_app();
        let controls = [
            ("PLATE", PLATE_ID),
            ("SLOT", SLOT_ID),
            ("CONFIRM", CONFIRM_ID),
            ("CANCEL", CANCEL_ID),
        ];
        plant_tree(&mut app, WINDOW_FILE, &controls);
        let world = app.world_mut();
        let mut tables = world.resource_mut::<Tables>();
        let items = [
            (DRESS as i32, row("13", "2")),
            (BLADE as i32, row("6", "2")),
        ];
        tables.item_data = ClientItemData::from_data(ItemData(items.into()));
        tables.magic_options = ClientMagicOptions::of(&[
            (246, STR, *b"stra"),
            (364, STR_2, *b"stra"),
            (250, HP, *b"\0hpa"),
        ]);
        let mut assigned = vec!["xxx"; 30];
        assigned[..7].copy_from_slice(&["1", "3", "13", "2", STR, STR_2, HP]);
        let assigned = MagicOptionAssign::parse(&assigned.join("\t")).unwrap();
        tables.magic_option_assign = ClientMagicOptionAssign::from_table(assigned);

        let (connection, peer) = SilkroadConnection::loopback();
        world.spawn((connection, AgentConnection));
        let mut slots = vec![None; 45];
        slots[13] = equipment(13, DRESS, &[246]);
        slots[14] = equipment(14, BLADE, &[]);
        world.spawn((Player, Inventory { slots, ..default() }));
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![MAGIC_OPTION],
        });
        world.write_message(OpenGrant { npc });
        app.update();
        (app, peer)
    }

    fn named(app: &mut App, name: &str) -> Entity {
        let world = app.world_mut();
        let mut all = world.query::<(Entity, &Name)>();
        let mut all = all.iter(world);
        let control = all.find(|(_, own)| own.as_str() == name);
        control.expect("a control of the window").0
    }

    fn press(app: &mut App, entity: Entity) {
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    /// The code names of the options to pick from, with their rows, from the top.
    fn rows(app: &mut App) -> Vec<(String, Entity)> {
        let world = app.world_mut();
        let mut shown = world.query::<&Shown>();
        let list = shown.single(world).expect("the window").list;
        let rows = world.get::<Children>(list).expect("its rows").to_vec();
        let named = |row| Some((world.get::<OptionRow>(row)?.0.clone(), row));
        rows.into_iter().filter_map(named).collect()
    }

    /// The dress can have what it has not. The option that the player picks is asked for,
    /// and the answer brings the dress with it. Then it has no room, and nothing is asked.
    #[test]
    fn a_dress_gets_the_picked_option() {
        let (mut app, mut server) = window();
        assert!(app.world().resource::<InventoryState>().open);
        let world = app.world_mut();
        let mut windows = world.query::<&mut GrantWindow>();
        windows.single_mut(world).expect("the window").costume = Some(13);
        app.update();
        let options = rows(&mut app);
        let [(second, _), (health, row)] = &options[..] else {
            panic!("{options:?}")
        };
        assert_eq!([&second[..], &health[..]], [STR_2, HP]);
        press(&mut app, *row);
        let confirm = named(&mut app, "CONFIRM");
        press(&mut app, confirm);
        let asked = b"\x0D\x0F\0MATTR_AVATAR_HP".to_vec();
        assert_eq!(reached(&mut server, 0x34A9), [asked]);

        let dress = equipment(13, DRESS, &[246, 250]).unwrap();
        let world = app.world_mut();
        let items = &world.resource::<Tables>().item_data;
        let answer = MagicOptionGrantResponse::granted(&dress, items).unwrap();
        world.write_message(answer);
        app.update();
        let world = app.world_mut();
        let mut bags = world.query_filtered::<&Inventory, With<Player>>();
        assert_eq!(bags.single(world).unwrap().get(13), Some(&dress));

        let options = rows(&mut app);
        let [(second, row)] = &options[..] else {
            panic!("{options:?}")
        };
        assert_eq!(second, STR_2);
        press(&mut app, *row);
        press(&mut app, confirm);
        assert_eq!(refusals_told(&mut app), [Refusal::MagicOption(NO_ROOM)]);
        assert!(reached(&mut server, 0x34A9).is_empty());
    }

    #[test]
    fn only_a_costume_comes_into_the_slot() {
        let (mut app, _peer) = window();
        let plate = named(&mut app, "PLATE");
        let no_costume = vec![Refusal::MagicOption(NO_COSTUME)];
        for (dropped, lies, told) in [(14, None, no_costume), (13, Some(13), vec![])] {
            let world = app.world_mut();
            world.entity_mut(plate).insert(Hovered(true));
            let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
            buttons.press(MouseButton::Left);
            world.resource_mut::<InventoryState>().drag = Some(dropped);
            world.run_system_once(place_costume).unwrap();
            let mut windows = world.query::<&GrantWindow>();
            assert_eq!(windows.single(world).unwrap().costume, lies);
            assert_eq!(refusals_told(&mut app), told);
        }
    }
}
