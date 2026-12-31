//! The window of the manager of a fortress, where the master of the guild that holds it sets the
//! tax of its towns and takes the gold that came in.
//!
//! Idea: what the manager said is [`FortressTax`], and the window draws it from the player's own
//! `iftaxmanagement.txt`. The arrows and the thumb of the slider are not in that file: the
//! original puts them on it itself [F OpenVSRO, e404152d5]. Where the slider stands is only asked
//! for with "Change", and the gold goes through the box that all who move gold share. The window
//! goes with the talk to the manager.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::ui::{Checked, InteractionDisabled};
use bevy::ui_widgets::Activate;
use sro_ui::screen::UiScreen;

use packets::agent::siege_request::{SiegeAsk, SiegeRequest};

use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::layout::{spawn_controls, HudLayouts};
use crate::plugins::hud::layout_window::{open_layout_window, LayoutWindow};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::storage::gold::{GoldModal, GoldMove};
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::net::siege::FortressTax;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

use super::{fortress_name, UiText};

const WINDOW_FILE: &str = "iftaxmanagement.txt";

/// `GDR_TAX_MANAGEMENT` in `ginterface.txt`.
const SIZE: (f32, f32) = (358.0, 481.0);

/// The controls of the window, by their `ID`: the name of the fortress, the boxes of the seven
/// kinds of shops from the first on, the rate and its sign, the five marks below the slider from
/// the first on, the gold, and what the player presses.
const FORTRESS: i32 = 27;
const SHOPS: i32 = 30;
const RATE: i32 = 52;
const SIGN: i32 = 53;
const MARKS: i32 = 54;
const CHEST: i32 = 67;
const CHANGE: i32 = 70;
const TAKE: i32 = 71;
const SLIDER: i32 = 80;

/// The slider goes from -20 to 20 percent, with an arrow at each end. The thumb starts beside the
/// left one and ends beside the right one [F OpenVSRO, e404152d5].
const MOST: i16 = 20;
const ARROW: i32 = 20;
const NEXT_X: i32 = 270;
const THUMB: i32 = 16;
const THUMB_AT: (i32, i32) = (20, 2);
const TRAVEL: f32 = 234.0;
const PREVIOUS_ART: &str = "interface\\ifcommon\\com_qst_lefttarrow_button.ddj";
const NEXT_ART: &str = "interface\\ifcommon\\com_qst_rightarrow_button.ddj";
const THUMB_ART: &str = "interface\\ifcommon\\com_scroll_button.ddj";

const TITLE: UiText = (
    "UIIT_PAG_FORT_MANAGER_TAX",
    "Fortress Administrator - Taxes",
);

/// What the box asks before the new rate goes out: the fortress, the rate there is, the new one.
const QUESTION: [UiText; 3] = [
    (
        "UIIT_MSG_FORT_MANAGER_TAXCHANGE_WINDOW1",
        "Do you want to adjust tax rate of [%s]?",
    ),
    (
        "UIIT_MSG_FORT_MANAGER_TAXCHANGE_WINDOW2",
        "Current tax rate [%d]%%",
    ),
    (
        "UIIT_MSG_FORT_MANAGER_TAXCHANGE_WINDOW3",
        "Changed tax rate [%d]%%",
    ),
];

const SAME_RATE: Row = Row(
    Shown::Line,
    "UIIT_MSG_FORT_MANAGER_TAX_ERROR_03",
    "You are not allowed to change the tax rate to an identical rate.",
);

/// On the root of the window: the NPC that it is for, and the rate that the slider stands at.
#[derive(Component)]
pub struct TaxWindow {
    npc: Entity,
    percent: i16,
}

/// On the thumb of the slider: the rate at which the player took hold of it.
#[derive(Component)]
pub struct Thumb {
    from: i16,
}

/// On a line that changes while the window is open.
#[derive(Component)]
pub enum Line {
    Rate,
    Chest,
}

/// A part of the slider, as a control of it.
fn part(name: &str, (x, y): (i32, i32), side: i32, art: &str) -> Element {
    let rect = Value::Rect {
        x,
        y,
        width: side,
        height: side,
    };
    let art = Value::Str(art.to_owned());
    Element {
        name: name.to_owned(),
        typ: "CIFButton".to_owned(),
        entries: HashMap::from([("Rect".to_owned(), rect), ("DDJ".to_owned(), art)]),
    }
}

/// The left edge of the thumb in the slider.
fn thumb_left(percent: i16) -> f32 {
    THUMB_AT.0 as f32 + TRAVEL * f32::from(percent + MOST) / f32::from(2 * MOST)
}

/// The rate of a thumb that was at `from` and is pulled `by` to the right.
fn dragged(from: i16, by: f32) -> i16 {
    let steps = by / TRAVEL * f32::from(2 * MOST);
    (from + steps.round() as i16).clamp(-MOST, MOST)
}

pub fn request_layout(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, WINDOW_FILE);
}

/// What a manager said is not kept for the next game.
pub fn close(mut tax: ResMut<FortressTax>) {
    tax.0 = None;
}

fn press_close(_: On<Activate>, mut tax: ResMut<FortressTax>) {
    tax.0 = None;
}

/// Opens the window for what a manager said, and shuts it when that is dropped. It is for the NPC
/// that the player talks to, and ends with that talk.
pub fn show_window(
    mut tax: ResMut<FortressTax>,
    state: Res<NpcDialogState>,
    windows: Query<(Entity, &TaxWindow)>,
    cameras: Query<Entity, With<Camera2d>>,
    (roster, players): (Res<GuildRoster>, Query<&CharacterInfo, With<Player>>),
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let npc = state.npc();
    let open = windows.iter().next();
    let talking = open.map_or(npc.is_some(), |(_, window)| Some(window.npc) == npc);
    if !talking {
        tax.set_if_neq(FortressTax(None));
    }
    let Some(now) = tax.0 else {
        for (window, _) in &windows {
            commands.entity(window).despawn();
        }
        return;
    };
    let (None, Some(npc), Ok(camera)) = (open, npc, cameras.single()) else {
        return;
    };
    let Some(tree) = layouts.get(WINDOW_FILE, &files) else {
        return;
    };

    let window = TaxWindow {
        npc,
        percent: now.percent,
    };
    let LayoutWindow { content, scale } = open_layout_window(
        &mut commands,
        (&asset_server, &fonts, &tables),
        camera,
        window,
        SIZE,
        TITLE,
        press_close,
    );
    let controls = tree.0.iter().rev().flat_map(|section| &section.structs);
    let font = TextFont::from(fonts.two.clone());
    let ui = &tables.ui_strings;
    let mut spawn = |controls: Vec<&Element>, parent| {
        spawn_controls(
            &mut commands,
            &asset_server,
            ui,
            &font,
            controls.into_iter(),
            parent,
            scale,
        )
    };
    let parts = spawn(controls.collect(), content);
    let slider = parts.by_id.get(&SLIDER).map(|slider| {
        let knobs = [
            part("PREVIOUS", (0, 0), ARROW, PREVIOUS_ART),
            part("NEXT", (NEXT_X, 0), ARROW, NEXT_ART),
            part("THUMB", THUMB_AT, THUMB, THUMB_ART),
        ];
        spawn(knobs.iter().collect(), *slider).by_name
    });

    let name = fortress_name(&tables, now.fortress_id).unwrap_or_default();
    let marks = (0..5).map(|mark| (MARKS + mark, format!("{}%", 10 * mark - i32::from(MOST))));
    let fixed = [(FORTRESS, name.to_owned()), (SIGN, "%".to_owned())];
    for (id, text) in fixed.into_iter().chain(marks) {
        if let Some(line) = parts.text_by_id.get(&id) {
            commands.entity(*line).insert(Text::new(text));
        }
    }
    for (id, line) in [(RATE, Line::Rate), (CHEST, Line::Chest)] {
        if let Some(text) = parts.text_by_id.get(&id) {
            commands.entity(*text).insert(line);
        }
    }
    // The player sees which shops pay, and cannot change it.
    let fortress = tables.fortresses.get(now.fortress_id);
    let taxed = fortress.map_or(0, |fortress| fortress.taxes);
    for shop in 0..7 {
        let Some(tick) = parts.by_id.get(&(SHOPS + shop)) else {
            continue;
        };
        let mut tick = commands.entity(*tick);
        tick.insert(Pickable::IGNORE);
        if taxed & (1 << shop) != 0 {
            tick.insert(Checked);
        }
    }

    let is_master = players
        .single()
        .ok()
        .and_then(|info| roster.member(info.name.as_deref()?))
        .is_some_and(|member| member.is_master());
    for id in [CHANGE, TAKE] {
        let Some(button) = parts.by_id.get(&id) else {
            continue;
        };
        let mut button = commands.entity(*button);
        match id {
            CHANGE => button.observe(press_change),
            _ => button.observe(press_take),
        };
        if !is_master {
            button.insert(InteractionDisabled);
        }
    }
    let Some(knobs) = slider else {
        return;
    };
    for (name, step) in [("PREVIOUS", -1), ("NEXT", 1)] {
        let arrow = move |_: On<Activate>, mut windows: Query<&mut TaxWindow>| {
            for mut window in &mut windows {
                window.percent = (window.percent + step).clamp(-MOST, MOST);
            }
        };
        commands.entity(knobs[name]).observe(arrow);
    }
    commands
        .entity(knobs["THUMB"])
        .insert(Thumb { from: now.percent })
        .observe(take_hold)
        .observe(pull);
}

fn take_hold(
    drag: On<PointerDragStart>,
    windows: Query<&TaxWindow>,
    mut thumbs: Query<&mut Thumb>,
) {
    if let (Ok(window), Ok(mut thumb)) = (windows.single(), thumbs.get_mut(drag.entity)) {
        thumb.from = window.percent;
    }
}

fn pull(
    drag: On<PointerDrag>,
    thumbs: Query<&Thumb>,
    mut windows: Query<(&mut TaxWindow, &LayoutWindow)>,
    screen: UiScreen,
) {
    if let (Ok((mut window, layout)), Ok(thumb)) = (windows.single_mut(), thumbs.get(drag.entity)) {
        window.percent = dragged(thumb.from, screen.ui(drag.distance).x / layout.scale);
    }
}

/// Writes the rate that the slider stands at and the gold that came in, and moves the thumb.
pub fn show_contents(
    tax: Res<FortressTax>,
    windows: Query<(Ref<TaxWindow>, &LayoutWindow)>,
    mut lines: Query<(&Line, &mut Text)>,
    mut thumbs: Query<&mut Node, With<Thumb>>,
) {
    let (Some(now), Ok((window, layout))) = (&tax.0, windows.single()) else {
        return;
    };
    if !tax.is_changed() && !window.is_changed() {
        return;
    }
    for (line, mut text) in &mut lines {
        text.0 = match line {
            Line::Rate => window.percent.to_string(),
            Line::Chest => now.chest.to_string(),
        };
    }
    for mut thumb in &mut thumbs {
        thumb.left = abs_node((thumb_left(window.percent), 0.0, 0.0, 0.0), layout.scale).left;
    }
}

/// The rate of the slider goes out once the player agrees. The one there is goes nowhere.
fn press_change(
    _: On<Activate>,
    tax: Res<FortressTax>,
    (windows, npcs): (Query<&TaxWindow>, Query<&NetworkId>),
    tables: Res<Tables>,
    mut pending: ResMut<PendingPetition>,
    mut news: NewsTeller,
) {
    let (Some(now), Ok(window)) = (tax.0, windows.single()) else {
        return;
    };
    let Ok(uid) = npcs.get(window.npc) else {
        return;
    };
    if window.percent == now.percent {
        news.tell(News(SAME_RATE, Vec::new()));
        return;
    }
    let name = fortress_name(&tables, now.fortress_id).unwrap_or_default();
    let rates = [now.percent, window.percent].map(|percent| percent.to_string());
    let said = [name, rates[0].as_str(), rates[1].as_str()];
    let lines = QUESTION.iter().zip(said);
    let lines = lines.map(|((key, english), word)| {
        format_template(tables.ui_strings.get_or(key, english), &[word])
    });
    let ask = SiegeAsk::SetTax {
        fortress_id: now.fortress_id,
        percent: window.percent,
    };
    let request = SiegeRequest { target: uid.0, ask };
    let lines = lines.collect();
    pending.0 = Some(Question::Fortress { request, lines });
}

fn press_take(
    _: On<Activate>,
    (windows, npcs): (Query<&TaxWindow>, Query<&NetworkId>),
    mut modal: ResMut<GoldModal>,
) {
    let window = windows.single().ok();
    if let Some(uid) = window.and_then(|window| npcs.get(window.npc).ok()) {
        modal.0 = Some(GoldMove::Tax { npc: uid.0 });
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::siege_request::SiegeDone;

    use super::*;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::siege::test::{hear, jangan, NPC};
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::entities::CharacterRef;

    const UID: u32 = 7;

    /// The player `name` is of the guild "Roadmen" and talks to the manager of Jangan, who says 5
    /// percent and 700 gold.
    fn talk(name: &str) -> App {
        let mut app = hud_app();
        let controls = [
            ("RATE", RATE),
            ("CHEST", CHEST),
            ("CHANGE", CHANGE),
            ("TAKE", TAKE),
            ("SLIDER", SLIDER),
            ("FIRST_SHOP", SHOPS),
            ("LAST_SHOP", SHOPS + 6),
        ];
        plant_tree(&mut app, WINDOW_FILE, &controls);
        app.insert_resource(jangan());
        app.world_mut().resource_mut::<GuildRoster>().data = Some(record());
        let info = CharacterInfo {
            name: Some(name.to_owned()),
            ..default()
        };
        app.world_mut().spawn((Player, info));
        let npc = (NetworkId(UID), CharacterRef(NPC));
        let npc = app.world_mut().spawn(npc).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        let said = SiegeDone::TaxChest {
            fortress_id: 1,
            percent: 5,
            chest: 700,
        };
        hear(&mut app, said);
        app
    }

    fn press(app: &mut App, name: &str) {
        let world = app.world_mut();
        let mut controls = world.query::<(Entity, &Name)>();
        let mut controls = controls.iter(world);
        let control = controls.find(|(_, control)| control.as_str() == name);
        let entity = control.expect("a control of that name").0;
        world.trigger(Activate { entity });
        app.update();
    }

    /// The rate and the gold that the window names.
    fn shown(app: &mut App) -> [String; 2] {
        let world = app.world_mut();
        let mut lines = world.query::<(&Line, &Text)>();
        let mut shown = [String::new(), String::new()];
        for (line, text) in lines.iter(world) {
            let at = match line {
                Line::Rate => 0,
                Line::Chest => 1,
            };
            shown[at].clone_from(&text.0);
        }
        shown
    }

    /// A new rate is asked about before it goes out, and the one there is goes nowhere. The gold
    /// goes through the box of all gold. The window ends with the talk.
    #[test]
    fn the_master_sets_the_rate_and_takes_the_gold() {
        let mut app = talk("Master");
        assert_eq!(shown(&mut app), ["5", "700"]);
        let world = app.world_mut();
        let mut ticks = world.query_filtered::<&Name, With<Checked>>();
        let ticks = ticks.iter(world).map(Name::as_str);
        let ticks: Vec<_> = ticks.filter(|name| name.ends_with("_SHOP")).collect();
        assert_eq!(ticks, ["FIRST_SHOP"], "the last kind pays nothing");

        for arrow in ["NEXT", "NEXT", "PREVIOUS"] {
            press(&mut app, arrow);
        }
        assert_eq!(shown(&mut app), ["6", "700"]);
        press(&mut app, "CHANGE");
        let asked = app.world_mut().resource_mut::<PendingPetition>().0.take();
        let Some(Question::Fortress { request, lines }) = asked else {
            panic!("a new rate is asked about");
        };
        let ask = SiegeAsk::SetTax {
            fortress_id: 1,
            percent: 6,
        };
        assert_eq!(request, SiegeRequest { target: UID, ask });
        let want = [
            "Do you want to adjust tax rate of [Jangan Fortress]?",
            "Current tax rate [5]%",
            "Changed tax rate [6]%",
        ];
        assert_eq!(lines, want);

        hear(&mut app, SiegeDone::TaxSet { percent: 6 });
        press(&mut app, "CHANGE");
        assert!(app.world().resource::<PendingPetition>().0.is_none());
        press(&mut app, "TAKE");
        let goes = app.world().resource::<GoldModal>().0;
        assert_eq!(goes, Some(GoldMove::Tax { npc: UID }));
        hear(&mut app, SiegeDone::TaxTaken { gold: 200 });
        assert_eq!(shown(&mut app), ["6", "500"]);

        app.insert_resource(NpcDialogState::Closed);
        app.update();
        assert_eq!(app.world().resource::<FortressTax>().0, None);
        let world = app.world_mut();
        assert_eq!(world.query::<&TaxWindow>().iter(world).count(), 0);
    }

    /// The others of the guild only read what the manager says.
    #[test]
    fn only_the_master_can_press_the_buttons() {
        for (name, shut) in [("Master", 0), ("Grunt", 2)] {
            let mut app = talk(name);
            let world = app.world_mut();
            let mut buttons = world.query_filtered::<&Name, With<InteractionDisabled>>();
            let buttons = buttons.iter(world).map(Name::as_str);
            let buttons = buttons.filter(|name| ["CHANGE", "TAKE"].contains(name));
            assert_eq!(buttons.count(), shut, "{name}");
        }
    }

    /// The thumb goes from the one arrow to the other, and a pull beyond them ends there.
    #[test]
    fn the_thumb_stays_between_the_arrows() {
        assert_eq!(thumb_left(-MOST), ARROW as f32);
        assert_eq!(thumb_left(MOST), (NEXT_X - THUMB) as f32);
        let pulls = [
            (0, 0.0, 0),
            (5, 60.0, 15),
            (5, -60.0, -5),
            (15, 60.0, MOST),
            (-15, -500.0, -MOST),
        ];
        for (from, by, to) in pulls {
            assert_eq!(dragged(from, by), to, "{by} from {from}");
        }
    }
}
