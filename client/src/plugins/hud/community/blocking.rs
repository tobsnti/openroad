//! The Blocking page, page 15 of the Community window: the player's two block lists.
//!
//! `ifblocking.txt` says where a list stands on the page, `ifchattingblocking.txt` what is
//! around it and `ifchattingblockingslot.txt` what a row has. All three are read from the
//! player's own files. The list on the server has a tree of its own there, which differs in
//! the caption of its head alone, so both lists are drawn from one.
//!
//! Where the two tabs stand is in no file: their place, their art and their captions are
//! [F OpenVSRO, e404152d5: CIFBlocking::OnCreate]. A press on a row picks the name that
//! "Remove Block" is about.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::ScrollPosition;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::chat::{WhisperBlockAction, MOST_BLOCKED_WHISPERS};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::chat::blocked::{BlockList, BlockOrder, WhisperBlocks};
use crate::plugins::hud::community::model::{CommunityPage, CommunityState};
use crate::plugins::hud::community::name_box::{open_name_box, NameBox};
use crate::plugins::hud::community::page::{
    count_text, image, label_static, pressed_row, spawn_row, spawn_tree, spawn_tree_list,
    text_font, tip, VALUE_COLOR,
};
use crate::plugins::hud::layout::{control, section_with, HudLayouts};
use crate::plugins::hud::modal_dialog::BoxBuilder;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

pub(super) const PAGE_FILE: &str = "ifblocking.txt";
pub(super) const LIST_FILE: &str = "ifchattingblocking.txt";
pub(super) const ROW_FILE: &str = "ifchattingblockingslot.txt";

/// The ground of the page, and the place of a list on it.
const GROUND: &str = "GDR_GUILD_DETAIL_TILE";
const PLACE: &str = "GDR_COMMUNITY_CHATTING_BLOCKING";
/// A control of each section of the list's tree.
const FRAME: &str = "GDR_CHATTING_BLOCKING_FRAME";
const LIST: &str = "GDR_CHATTING_BLOCK_LIST_SCROLLMGR";
const COMMAND: &str = "GDR_CHATTING_BLOCKING_BTN_1";
/// What the plates of the rows are called. The rows bring their own.
const ROW_PLATE: &str = "_SLOT_BAR_";

/// What a live value goes into and what there is to press, by its `ID`.
const COUNT: i32 = 12;
const HEAD: i32 = 22;
const HELP: i32 = 24;
const ADD: i32 = 41;
const REMOVE: i32 = 42;
const ROW_RACE: i32 = 11;
const ROW_NAME: i32 = 12;

/// A tab: 76 by 28, one beside the other from 12 on, the caption 8 below the top.
const TAB_SIZE: (f32, f32) = (76.0, 28.0);
const TAB_CORNER: (f32, f32) = (12.0, 7.0);
const TAB_TEXT_TOP: f32 = 8.0;
const TABS: [(BlockList, &str, &str); 2] = [
    (BlockList::Whispers, "UIIT_STT_GET_WHISPER", "Whisper"),
    (BlockList::Chat, "UIIT_CTL_WARENETWORK_DETAIL_TOTAL", "All"),
];

/// The head of the page while it shows a list, and the tooltip of its tab.
fn about(list: BlockList) -> (&'static str, &'static str) {
    match list {
        BlockList::Whispers => (
            "UIIT_STT_CHATING_SHUT_SAVE_SERVER",
            "No whispers (kept on the server)",
        ),
        BlockList::Chat => (
            "UIIT_STT_CHATING_SHUT_SAVE_PC",
            "No chat at all (kept on this PC)",
        ),
    }
}

/// Which list the page shows, and the name in it whose row was pressed.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct BlockingView {
    list: BlockList,
    picked: Option<String>,
}

impl BlockingView {
    fn names<'a>(&self, whispers: &'a WhisperBlocks, options: &'a GameOptions) -> &'a [String] {
        match self.list {
            BlockList::Whispers => &whispers.0,
            BlockList::Chat => &options.blocked_names,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum BlockingButton {
    Show(BlockList),
    Add,
    Remove,
}

/// What the page is made in.
#[derive(Component)]
pub struct BlockingHost;

/// What scrolls; its children are the rows.
#[derive(Component)]
pub struct BlockedNames;

#[derive(Component)]
struct BlockedRow(String);

/// Make the page anew when what it shows has changed, and first when the trees have loaded.
/// The list stays where it was scrolled to.
pub fn update_blocking_page(
    (state, view): (Res<CommunityState>, Res<BlockingView>),
    (options, whispers): (Res<GameOptions>, Res<WhisperBlocks>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    hosts: Query<(Entity, Has<Children>), With<BlockingHost>>,
    lists: Query<&ScrollPosition, With<BlockedNames>>,
    mut commands: Commands,
) {
    let Ok((host, drawn)) = hosts.single() else {
        return;
    };
    let changed =
        state.is_changed() || view.is_changed() || options.is_changed() || whispers.is_changed();
    if !state.shows(CommunityPage::Blocking) || (drawn && !changed) {
        return;
    }
    let [Some(page_tree), Some(list_tree), Some(row_tree)] =
        [PAGE_FILE, LIST_FILE, ROW_FILE].map(|file| layouts.get(file, &files))
    else {
        return;
    };
    let Some(page) = section_with(page_tree, PLACE) else {
        return;
    };

    let s = hud_scale();
    let ui_strings = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    let scrolled = lists.iter().next().cloned().unwrap_or_default();
    commands.entity(host).despawn_related::<Children>();
    let parts = [PLACE, GROUND]
        .into_iter()
        .filter_map(|name| control(page, name));
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        parts,
        host,
        s,
    );
    let Some(body) = parts.by_name.get(PLACE).copied() else {
        return;
    };
    for (index, (list, key, fallback)) in TABS.into_iter().enumerate() {
        let state = if list == view.list { "on" } else { "off" };
        let art = format!("media://interface/guild/gil_subj_tab_{state}.ddj");
        let (w, h) = TAB_SIZE;
        let place = (TAB_CORNER.0 + index as f32 * w, TAB_CORNER.1, w, h);
        let text = ui_strings.get_or(key, fallback).to_string();
        let line = (0.0, TAB_TEXT_TOP, w, h - TAB_TEXT_TOP);
        let big = text_font(&fonts, s);
        let tab = commands
            .spawn(image(&asset_server, place, s, art))
            .insert((
                BlockingButton::Show(list),
                Button,
                tip(ui_strings, about(list)),
                Pickable::default(),
            ))
            .with_child(label_static(
                line,
                text,
                VALUE_COLOR,
                Justify::Center,
                &big,
                s,
            ))
            .observe(on_blocking_button)
            .id();
        // Over the ground, and with its foot under the list.
        commands.entity(host).insert_child(1, tab);
    }

    // In each section the first control lies on top, and the list over the frame.
    let sections = [COMMAND, LIST, FRAME].map(|name| section_with(list_tree, name));
    let controls = sections
        .iter()
        .flatten()
        .flat_map(|section| &section.structs);
    let (plates, controls): (Vec<_>, Vec<_>) =
        controls.partition(|control| control.name.contains(ROW_PLATE));
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        ui_strings,
        &font,
        controls,
        body,
        s,
    );

    let names = view.names(&whispers, &options);
    let (help, count) = match view.list {
        BlockList::Whispers => (
            (
                "UIIT_STT_CHATING_SHUT_SAVE_SERVER_HELP",
                "The server keeps this list for you.",
            ),
            count_text(names.len(), MOST_BLOCKED_WHISPERS),
        ),
        BlockList::Chat => (
            (
                "UIIT_STT_CHATING_SHUT_SAVE_PC_HELP",
                "This computer keeps this list, and another one does not know it.",
            ),
            format!(": {}", names.len()),
        ),
    };
    if let Some(mark) = parts.by_id.get(&HELP) {
        let help = (tip(ui_strings, help), Pickable::default());
        commands.entity(*mark).insert(help);
    }
    let (head, english) = about(view.list);
    let head = ui_strings.get_or(head, english).to_string();
    for (id, text) in [(HEAD, head), (COUNT, count)] {
        if let Some(part) = parts.text_by_id.get(&id) {
            commands.entity(*part).insert(Text::new(text));
        }
    }
    for (id, button) in [(ADD, BlockingButton::Add), (REMOVE, BlockingButton::Remove)] {
        if let Some(part) = parts.by_id.get(&id) {
            commands
                .entity(*part)
                .insert((button, Button, Hovered::default(), Pickable::default()))
                .observe(on_blocking_button);
        }
    }

    let Some((list, width)) =
        spawn_tree_list(&mut commands, &asset_server, (list_tree, LIST), body, s)
    else {
        return;
    };
    commands.entity(list).insert((BlockedNames, scrolled));
    for row in 0..names.len().max(plates.len()) {
        let name = names.get(row);
        let picked = name.is_some() && name == view.picked.as_ref();
        let mut plate = spawn_row(&mut commands, &asset_server, (list, width), row, picked, s);
        let Some(name) = name else {
            continue;
        };
        let plate = plate
            .insert(BlockedRow(name.clone()))
            .observe(on_blocked_row)
            .id();
        let cells = row_tree.0.iter().flat_map(|section| &section.structs);
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            ui_strings,
            &font,
            cells,
            plate,
            s,
        );
        // A blocked name does not tell of which race its character is.
        if let Some(race) = cells.by_id.get(&ROW_RACE) {
            commands.entity(*race).despawn();
        }
        if let Some(cell) = cells.text_by_id.get(&ROW_NAME) {
            commands.entity(*cell).insert(Text::new(name.clone()));
        }
    }
}

fn on_blocked_row(
    mut press: On<PointerPress>,
    rows: Query<&BlockedRow>,
    mut view: ResMut<BlockingView>,
) {
    if let Some(row) = pressed_row(&mut press, &rows) {
        view.picked = Some(row.0.clone());
    }
}

fn on_blocking_button(
    press: On<Activate>,
    buttons: Query<&BlockingButton>,
    (options, whispers): (Res<GameOptions>, Res<WhisperBlocks>),
    (mut view, mut pending): (ResMut<BlockingView>, ResMut<PendingPetition>),
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(press.entity) else {
        return;
    };
    match button {
        BlockingButton::Show(list) => {
            *view = BlockingView {
                list: *list,
                picked: None,
            };
        }
        BlockingButton::Add => {
            open_name_box(NameBox::Blocked(view.list), "", &boxes, &mut commands);
        }
        BlockingButton::Remove => {
            let names = view.names(&whispers, &options);
            let picked = view.picked.clone().filter(|name| names.contains(name));
            if let Some(name) = picked {
                pending.0 = Some(Question::Unblock(BlockOrder {
                    list: view.list,
                    action: WhisperBlockAction::Unblock,
                    name,
                }));
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::window_smoke::{click, hud_app, plant_tree};

    /// The page with Wolf on the server's list, and Bear and Crow on this computer's.
    fn blocking_page() -> App {
        let mut app = hud_app();
        plant_tree(&mut app, PAGE_FILE, &[(PLACE, 21)]);
        let list = [(COMMAND, ADD), ("REMOVE", REMOVE), (LIST, 30)];
        plant_tree(&mut app, LIST_FILE, &list);
        plant_tree(&mut app, ROW_FILE, &[("NAME", ROW_NAME)]);
        let world = app.world_mut();
        world.resource_mut::<WhisperBlocks>().0 = vec!["Wolf".into()];
        world.resource_mut::<GameOptions>().blocked_names = vec!["Bear".into(), "Crow".into()];
        let mut state = world.resource_mut::<CommunityState>();
        state.open = true;
        state.page = CommunityPage::Blocking;
        app.update();
        app
    }

    fn press(app: &mut App, which: BlockingButton) {
        let mut buttons = app.world_mut().query::<(Entity, &BlockingButton)>();
        let mut buttons = buttons.iter(app.world());
        let (entity, _) = buttons.find(|(_, button)| **button == which).unwrap();
        app.world_mut().trigger(Activate { entity });
        app.world_mut().flush();
    }

    fn rows(app: &mut App) -> Vec<(Entity, String)> {
        let world = app.world_mut();
        let mut lists = world.query_filtered::<&Children, With<BlockedNames>>();
        let rows = lists.single(world).unwrap();
        let row = |row| Some((row, world.get::<BlockedRow>(row)?.0.clone()));
        rows.iter().filter_map(row).collect()
    }

    /// A tab turns to its list, and "Add Block" asks for a name for that list.
    #[test]
    fn a_tab_turns_to_its_list() {
        let mut app = blocking_page();
        for (list, names) in [
            (BlockList::Chat, vec!["Bear", "Crow"]),
            (BlockList::Whispers, vec!["Wolf"]),
        ] {
            press(&mut app, BlockingButton::Show(list));
            app.update();
            let shown: Vec<_> = rows(&mut app).into_iter().map(|(_, name)| name).collect();
            assert_eq!(shown, names);

            press(&mut app, BlockingButton::Add);
            let world = app.world_mut();
            let mut boxes = world.query::<(Entity, &NameBox)>();
            let (entity, asks_for) = boxes.single(world).expect("the box for the name");
            assert_eq!(*asks_for, NameBox::Blocked(list));
            world.despawn(entity);
        }
    }

    #[test]
    fn remove_block_asks_about_the_picked_name() {
        let mut app = blocking_page();
        press(&mut app, BlockingButton::Remove);
        assert!(app.world().resource::<PendingPetition>().0.is_none());

        let (wolf, _) = rows(&mut app)[0];
        click(&mut app, wolf);
        press(&mut app, BlockingButton::Remove);
        let asked = &app.world().resource::<PendingPetition>().0;
        let Some(Question::Unblock(order)) = asked else {
            panic!("{asked:?}");
        };
        let asked = (order.list, order.action, order.name.as_str());
        let expected = (BlockList::Whispers, WhisperBlockAction::Unblock, "Wolf");
        assert_eq!(asked, expected);
    }
}
