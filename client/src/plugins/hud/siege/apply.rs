//! The window of the official of a fortress, where the master of a guild applies for the war for
//! a fortress and takes the application back.
//!
//! Idea: what the official said is [`FortressApplication`], and the window draws it from the
//! player's own `iffortresswarapplywnd.txt`: two lines of times, and a row for each fortress that
//! the official looks after, which `iffortresswarapplywndslot.txt` lays out. The button of a row
//! is one of four, by the application of the guild and the holder of the fortress
//! [F OpenVSRO, e404152d5]. A press asks first, and a yes sends the request
//! ([`Question::Fortress`]). The window goes with the talk to the official.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use packets::agent::inventory::LastByte;
use packets::agent::siege_request::{OwnApplication, PlanTime, SiegeAsk, SiegeRequest};

use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::{control_by_id, control_rect, spawn_controls, HudLayouts};
use crate::plugins::hud::layout_window::{open_layout_window, LayoutWindow};
use crate::plugins::hud::npc_dialog::model::NpcDialogState;
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::{CharacterRef, NetworkId};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::{FortressApplication, FortressHolders};
use crate::plugins::textdata::{ClientUiStrings, Tables};

const WINDOW_FILE: &str = "iffortresswarapplywnd.txt";
const ROW_FILE: &str = "iffortresswarapplywndslot.txt";

/// `GDR_FORTRESS_WAR_APPLY_WND` in `ginterface.txt`.
const SIZE: (f32, f32) = (451.0, 474.0);

/// The lines of times and the list in the window, and the cells of a row, by their `ID`.
const APPLICATION_TIMES: i32 = 504;
const WAR_TIMES: i32 = 505;
const LIST: i32 = 515;
const FORTRESS: i32 = 600;
const HOLDER: i32 = 601;
const BUTTON: i32 = 602;

/// The list shows eight rows, the unused ones as plates, each 33 high and 32 below the one before,
/// on the picture of a bar that is not picked [F OpenVSRO, e404152d5].
const ROWS: usize = 8;
const ROW_HEIGHT: i32 = 33;
const ROW_STEP: i32 = 32;
const ROW_ART: &str = "interface\\guild\\gil_bar02_deselect.ddj";

/// The key of a row of `textuisystem.txt`, and the English text of it for where none is loaded.
type UiText = (&'static str, &'static str);

const TITLE: UiText = (
    "UIIT_PAG_FORT_OFFICIAL_WARAPPLY",
    "Fortress clerk – Fortress war",
);
const APPLICATION_LABEL: UiText = (
    "UIIT_STT_FORT_OFFICAL_TEXT2",
    "Application period for Fortress War",
);
const WAR_LABEL: UiText = (
    "UIIT_STT_FORT_OFFICAL_TEXT1",
    "Date and hour of Fortress War",
);
/// The month, the day, the hour and the minute of a time, and of the time that ends the period.
const PERIOD: UiText = (
    "UIIT_STT_SCHEDULE_PERIOD",
    "%02d-%02d %02d:%02d ~ %02d-%02d  %02d:%02d",
);

/// What the button says, by whether it takes the application back and by the side: 0 attacks the
/// fortress and 1 defends it.
const CAPTIONS: [[UiText; 2]; 2] = [
    [
        ("UIIT_CTL_FORT_OFFICAL_OCCUPYAPPLY", "Application for siege"),
        (
            "UIIT_CTL_FORT_OFFICAL_UNIONAPPLY",
            "Application for defending",
        ),
    ],
    [
        (
            "UIIT_CTL_FORT_OFFICAL_OCCUPYAPPLY_CANCEL",
            "Cancellation of siege",
        ),
        (
            "UIIT_CTL_FORT_OFFICAL_UNIONAPPLY_CANCEL",
            "Cancellation of defending",
        ),
    ],
];

/// What the box asks before the request goes out, in the same order. `\n` is the data's own, two
/// characters, between two lines. Only an application to attack names the gold.
const QUESTIONS: [[UiText; 2]; 2] = [
    [
        (
            "UIIT_MSG_FORT_OFFICIAL_WARAPPLY_WINDOW_IMPROVE",
            "[%s] Do you want to apply for occupation?\\n[%s]gold is demanded for application.",
        ),
        (
            "UIIT_MSG_FORT_OFFICIAL_UNIONAPPLY_WINDOW",
            "[%s] Do you want to apply for defending?",
        ),
    ],
    [
        (
            "UIIT_MSG_FORT_OFFICIAL_WARAPPLY_CANCEL_WINDOW",
            "[%s] Do you want to cancel the application for occupation?\\nThe application charge is not reimbursed.",
        ),
        (
            "UIIT_MSG_FORT_OFFICIAL_UNIONAPPLY_CANCEL_WINDOW",
            "[%s] Do you want to cancel the application for defending?",
        ),
    ],
];

/// On the root of the window: the NPC that it is for.
#[derive(Component)]
pub struct ApplyWindow(Entity);

/// On the list that the rows stand in: how wide they are.
#[derive(Component)]
pub struct ApplyList {
    width: i32,
}

/// On the button of a row that can be pressed: what a press asks, and the request that a yes sends.
#[derive(Component)]
pub struct Ask {
    request: SiegeRequest,
    lines: Vec<String>,
}

/// What the button of a row does. A guild that holds a fortress cannot apply, and one that applied
/// can only take that back, in the row of its fortress. The guilds of the union of the holder
/// defend the fortress, and any other attacks it [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Action {
    side: u8,
    withdraw: bool,
    enabled: bool,
}

fn action(
    own: Option<&OwnApplication>,
    fortress_id: u32,
    holds_one: bool,
    is_ally: bool,
) -> Action {
    let here = own.filter(|own| own.fortress_id == fortress_id);
    Action {
        side: here.map_or(u8::from(is_ally), |own| own.side),
        withdraw: here.is_some(),
        enabled: !holds_one && (own.is_none() || here.is_some()),
    }
}

/// `Label : 01-07 20:00 ~ 01-07  21:00`, and the label alone where there is no plan
/// [F OpenVSRO, e404152d5].
fn times_line(ui: &ClientUiStrings, label: UiText, span: Option<&[PlanTime; 2]>) -> String {
    let label = ui.get_or(label.0, label.1);
    let Some([from, to]) = span else {
        return label.to_owned();
    };
    let numbers = [from, to]
        .into_iter()
        .flat_map(|time| [time.month, time.day, time.hour, time.minute]);
    let row = ui.get_or(PERIOD.0, PERIOD.1).to_owned();
    let period = numbers.fold(row, |row, number| {
        row.replacen("%02d", &format!("{number:02}"), 1)
    });
    format!("{label} : {period}")
}

/// What the box asks, one line for each row of the text.
fn question_lines(ui: &ClientUiStrings, text: UiText, fortress: &str, fee: u64) -> Vec<String> {
    let gold = format_thousands(fee);
    let text = format_template(ui.get_or(text.0, text.1), &[fortress, gold.as_str()]);
    text.split("\\n").map(str::to_owned).collect()
}

/// The plate of the row `at`, as a control of the list: as wide as it, on the picture of a bar.
fn plate(at: usize, width: i32) -> Element {
    let rect = Value::Rect {
        x: 0,
        y: at as i32 * ROW_STEP,
        width,
        height: ROW_HEIGHT,
    };
    let art = Value::Str(ROW_ART.to_owned());
    Element {
        name: format!("ROW{at}"),
        typ: "CIFStatic".to_owned(),
        entries: HashMap::from([("Rect".to_owned(), rect), ("DDJ".to_owned(), art)]),
    }
}

/// A control of a row, with `caption` where it is the button.
fn captioned(control: &Element, caption: &str) -> Element {
    let mut control = control.clone();
    if matches!(control.entries.get("ID"), Some(Value::Integer(BUTTON))) {
        let text = Value::Str(caption.to_owned());
        control.entries.insert("Text".to_owned(), text);
    }
    control
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// What an official said is not kept for the next game.
pub fn close(mut application: ResMut<FortressApplication>) {
    application.0 = None;
}

fn press_close(_: On<Activate>, mut application: ResMut<FortressApplication>) {
    application.0 = None;
}

/// Opens the window for what an official said, and shuts it when that is dropped. It is for the
/// NPC that the player talks to, and ends with that talk.
pub fn show_window(
    mut application: ResMut<FortressApplication>,
    state: Res<NpcDialogState>,
    windows: Query<(Entity, &ApplyWindow)>,
    cameras: Query<Entity, With<Camera2d>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let npc = state.npc();
    let open = windows.iter().next();
    let talking = open.map_or(npc.is_some(), |(_, ApplyWindow(of))| Some(*of) == npc);
    if !talking {
        application.set_if_neq(FortressApplication(None));
    }
    let Some(info) = &application.0 else {
        for (window, _) in &windows {
            commands.entity(window).despawn();
        }
        return;
    };
    let (None, Some(npc), Ok(camera)) = (open, npc, cameras.single()) else {
        return;
    };
    let trees = [WINDOW_FILE, ROW_FILE].map(|file| layouts.get(file, &files));
    let [Some(tree), Some(_)] = trees else {
        return;
    };

    let LayoutWindow { content, scale } = open_layout_window(
        &mut commands,
        (&asset_server, &fonts, &tables),
        camera,
        ApplyWindow(npc),
        SIZE,
        TITLE,
        press_close,
    );
    let controls = tree.0.iter().rev().flat_map(|section| &section.structs);
    let font = TextFont::from(fonts.two.clone());
    let ui = &tables.ui_strings;
    let parts = spawn_controls(
        &mut commands,
        &asset_server,
        ui,
        &font,
        controls,
        content,
        scale,
    );
    for (id, label, span) in [
        (
            APPLICATION_TIMES,
            APPLICATION_LABEL,
            info.applications.as_ref(),
        ),
        (WAR_TIMES, WAR_LABEL, info.war.as_ref()),
    ] {
        if let Some(line) = parts.text_by_id.get(&id) {
            let text = Text::new(times_line(ui, label, span));
            commands.entity(*line).insert(text);
        }
    }
    let element = tree
        .0
        .iter()
        .find_map(|section| control_by_id(section, LIST));
    if let (Some(list), Some(element)) = (parts.by_id.get(&LIST), element) {
        let (.., width, _) = control_rect(element);
        let width = width as i32;
        commands.entity(*list).insert(ApplyList { width });
    }
}

/// Writes a row for each fortress of the official, when what they show has changed and when the
/// window is new.
pub fn show_contents(
    application: Res<FortressApplication>,
    (holders, roster): (Res<FortressHolders>, Res<GuildRoster>),
    (windows, lists, npcs): (
        Query<(&ApplyWindow, &LayoutWindow)>,
        Query<(Entity, &ApplyList)>,
        Query<(&NetworkId, &CharacterRef)>,
    ),
    added: Query<(), Added<ApplyList>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let changed = application.is_changed() || holders.is_changed() || roster.is_changed();
    let Some(info) = &application.0 else {
        return;
    };
    if !changed && added.is_empty() {
        return;
    }
    let (Ok((ApplyWindow(npc), LayoutWindow { scale, .. })), Ok((list, ApplyList { width }))) =
        (windows.single(), lists.single())
    else {
        return;
    };
    let (Ok((uid, CharacterRef(model))), Some(tree)) =
        (npcs.get(*npc), layouts.get(ROW_FILE, &files))
    else {
        return;
    };
    let character = tables.character_data.get(&(*model as i32));
    let codename = character.map(|row| row.code_name().as_str());

    let own = roster.data.as_ref().map_or("", |data| data.name.as_str());
    let allies = roster.allies();
    let is_ally = |guild: &str| {
        !guild.is_empty() && (guild == own || allies.iter().any(|ally| ally.name == guild))
    };
    let holder_of = |id: u32| holders.of(id).map_or("", |holder| holder.guild.as_str());
    let all = tables.fortresses.rows().iter();
    let holds_one = !own.is_empty() && all.clone().any(|row| holder_of(row.id) == own);
    let mut fortresses = all.filter(|row| Some(row.official_codename.as_str()) == codename);

    let ui = &tables.ui_strings;
    let font = TextFont::from(fonts.two.clone());
    commands.entity(list).despawn_related::<Children>();
    let plates: Vec<Element> = (0..ROWS).map(|at| plate(at, *width)).collect();
    let rows = spawn_controls(
        &mut commands,
        &asset_server,
        ui,
        &font,
        plates.iter(),
        list,
        *scale,
    );
    for (control, fortress) in plates.iter().zip(&mut fortresses) {
        let plate = rows.by_name[&control.name];
        let name = super::fortress_name(&tables, fortress.id).unwrap_or(fortress.codename.as_str());
        let holder = holder_of(fortress.id);
        let does = action(info.own.as_ref(), fortress.id, holds_one, is_ally(holder));
        let (row, column) = (usize::from(does.withdraw), usize::from(does.side != 0));
        let caption = CAPTIONS[row][column];
        let caption = ui.get_or(caption.0, caption.1);
        let controls: Vec<Element> = tree
            .0
            .iter()
            .flat_map(|section| &section.structs)
            .map(|control| captioned(control, caption))
            .collect();
        let cells = spawn_controls(
            &mut commands,
            &asset_server,
            ui,
            &font,
            controls.iter(),
            plate,
            *scale,
        );
        for (id, value) in [(FORTRESS, name), (HOLDER, holder)] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                commands.entity(*cell).insert(Text::new(value));
            }
        }
        let Some(button) = cells.by_id.get(&BUTTON) else {
            continue;
        };
        if !does.enabled {
            commands.entity(*button).insert(InteractionDisabled);
            continue;
        }
        let (fortress_id, side) = (fortress.id, does.side);
        let ask = match does.withdraw {
            false => SiegeAsk::Apply { fortress_id, side },
            true => SiegeAsk::Withdraw {
                fortress_id,
                side: LastByte(Some(side)),
            },
        };
        let request = SiegeRequest { target: uid.0, ask };
        let lines = question_lines(ui, QUESTIONS[row][column], name, fortress.fee);
        let press = Ask { request, lines };
        commands.entity(*button).insert(press).observe(on_press);
    }
}

/// A press asks first: the request goes out when the box is answered with yes.
fn on_press(press: On<Activate>, asks: Query<&Ask>, mut pending: ResMut<PendingPetition>) {
    if let Ok(Ask { request, lines }) = asks.get(press.entity) {
        let (request, lines) = (request.clone(), lines.clone());
        pending.0 = Some(Question::Fortress { request, lines });
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::guild_union::UnionData;
    use packets::agent::siege_request::{SiegeDone, SiegeResponse};
    use sro_textdata::names::TextdataNames;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::characterdata::{CharacterData, CharacterDataRow};
    use crate::assets::textdata::test_row;
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::guild::union::tests::guild;
    use crate::plugins::textdata::{ClientCharacterData, ClientTextNames};

    /// The rows of `siegefortress.txt` of the three fortresses: the official of Jangan looks after
    /// the first, and the official of Hotan after the others.
    const FORTRESSES: &str = "1\t1\tFORTRESS_JANGAN\t????\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL\t\n\
         1\t3\tFORTRESS_HOTAN\t????\tSN_FORTRESS_HOTAN\tGATE_KT\t0\t300\t30\t25\t63\t1000000\tetc\\fort_hotan.ddj\tNPC_KT_FORTRESS_OFFICIAL\t\n\
         1\t6\tFORTRESS_BIJEOKDAN\t?????\tSN_FORTRESS_BIJEOKDAN\tGATE_CH\t1\t200\t15\t20\t96\t500000\tetc\\fort_bijeokdan.ddj\tNPC_KT_FORTRESS_OFFICIAL\t";

    /// The official of Hotan: the row 2001 of `characterdata`, and the unique id 7.
    const OFFICIAL: u32 = 2001;
    const UID: u32 = 7;

    /// The player is the master of "Roadmen", in a union with "Wolves", who hold the fortress 3,
    /// and talks to the official of Hotan. Nobody holds the fortress 6.
    fn hud() -> App {
        let mut app = hud_app();
        let window = [
            ("TIMES", APPLICATION_TIMES),
            ("TIMES", WAR_TIMES),
            ("LIST", LIST),
        ];
        plant_tree(&mut app, WINDOW_FILE, &window);
        let row = [("NAME", FORTRESS), ("HOLDER", HOLDER), ("BUTTON", BUTTON)];
        plant_tree(&mut app, ROW_FILE, &row);

        let mut columns = vec![String::from("0"); 105];
        columns[1] = OFFICIAL.to_string();
        columns[2] = "NPC_KT_FORTRESS_OFFICIAL".to_owned();
        let official: CharacterDataRow = test_row(columns);
        let official = [(OFFICIAL as i32, official)];
        let names = [
            ("SN_FORTRESS_HOTAN", "Hotan Fortress"),
            ("SN_FORTRESS_BIJEOKDAN", "Bandit Fortress"),
        ];
        let names = names.map(|(key, name)| (key.to_owned(), name.to_owned()));
        let mut tables = app.world_mut().resource_mut::<Tables>();
        tables.fortresses = Table::parse(FORTRESSES).expect("rows of siegefortress.txt");
        tables.character_data = ClientCharacterData::from_table(CharacterData(official.into()));
        tables.text_names = ClientTextNames::from_table(TextdataNames(names.into()));
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        roster.data = Some(record());
        roster.union = Some(UnionData {
            union_id: 7,
            crest: 0,
            master_guild: 7,
            guilds: vec![guild(7, "Roadmen", 3), guild(8, "Wolves", 5)],
        });
        app.insert_resource(FortressHolders::with(3, "Wolves", "Wolf"));
        let npc = app
            .world_mut()
            .spawn((NetworkId(UID), CharacterRef(OFFICIAL)))
            .id();
        let page = DialogPage::Options;
        app.insert_resource(SelectedEntity(Some(npc)));
        app.insert_resource(NpcDialogState::Open {
            npc,
            page,
            offers: Vec::new(),
        });
        app
    }

    fn hear(app: &mut App, done: SiegeDone) {
        app.world_mut().write_message(SiegeResponse::Done(done));
        for _ in 0..3 {
            app.update();
        }
    }

    /// What the official says of a plan for January, and of the application of the guild.
    fn plan(own: Option<OwnApplication>) -> SiegeDone {
        let at = |day, hour| PlanTime {
            month: 1,
            day,
            hour,
            minute: 0,
        };
        SiegeDone::Application {
            war_begins: at(7, 19),
            war_ends: at(7, 21),
            applications_open: at(1, 0),
            applications_close: at(6, 20),
            own,
        }
    }

    /// The requests of the buttons that can be pressed, by their fortress.
    fn asks(app: &mut App) -> Vec<SiegeRequest> {
        let world = app.world_mut();
        let mut asks = world.query::<&Ask>();
        let mut asks: Vec<_> = asks.iter(world).map(|ask| ask.request.clone()).collect();
        asks.sort_by_key(|request| format!("{:?}", request.ask));
        asks
    }

    /// What a press on the button of `request` asks.
    fn press(app: &mut App, request: &SiegeRequest) -> Question {
        let world = app.world_mut();
        let mut asks = world.query::<(Entity, &Ask)>();
        let button = asks.iter(world).find(|(_, ask)| ask.request == *request);
        let entity = button.expect("a button for it").0;
        world.trigger(Activate { entity });
        app.update();
        let pending = app.world_mut().resource_mut::<PendingPetition>().0.take();
        pending.expect("a press asks")
    }

    fn apply(fortress_id: u32, side: u8) -> SiegeRequest {
        let ask = SiegeAsk::Apply { fortress_id, side };
        SiegeRequest { target: UID, ask }
    }

    /// The list is that of the official, and the union that holds a fortress defends it. A press
    /// asks, and the gold of an attack stands on a line of its own.
    #[test]
    fn the_official_lists_its_fortresses_and_a_press_asks_first() {
        let mut app = hud();
        hear(&mut app, plan(None));

        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        let texts: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
        let times = |label: UiText, period| format!("{} : {period}", label.1);
        assert!(texts.contains(&times(APPLICATION_LABEL, "01-01 00:00 ~ 01-06  20:00")));
        assert!(texts.contains(&times(WAR_LABEL, "01-07 19:00 ~ 01-07  21:00")));

        assert_eq!(asks(&mut app), [apply(3, 1), apply(6, 0)]);
        let Question::Fortress { request, lines } = press(&mut app, &apply(3, 1)) else {
            panic!("a fortress asks");
        };
        assert_eq!(request, apply(3, 1));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("[Hotan Fortress]"), "{lines:?}");
        let Question::Fortress { lines, .. } = press(&mut app, &apply(6, 0)) else {
            panic!("a fortress asks");
        };
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("500,000"), "{lines:?}");
    }

    /// A guild that applied can take that back and nothing else, until a yes changes it. The
    /// window ends with the talk.
    #[test]
    fn a_guild_that_applied_can_only_take_that_back() {
        let mut app = hud();
        let own = OwnApplication {
            fortress_id: 6,
            side: 0,
        };
        hear(&mut app, plan(Some(own)));
        let withdraw = |fortress_id, side| SiegeRequest {
            target: UID,
            ask: SiegeAsk::Withdraw {
                fortress_id,
                side: LastByte(Some(side)),
            },
        };
        assert_eq!(asks(&mut app), [withdraw(6, 0)]);
        let world = app.world_mut();
        let mut shut = world.query_filtered::<&Name, With<InteractionDisabled>>();
        assert_eq!(
            shut.iter(world)
                .filter(|name| name.as_str() == "BUTTON")
                .count(),
            1
        );

        hear(
            &mut app,
            SiegeDone::Withdrawn {
                fortress_id: 6,
                side: 0,
            },
        );
        assert_eq!(asks(&mut app), [apply(3, 1), apply(6, 0)]);
        hear(
            &mut app,
            SiegeDone::Applied {
                fortress_id: 3,
                side: 1,
            },
        );
        assert_eq!(asks(&mut app), [withdraw(3, 1)]);

        app.insert_resource(NpcDialogState::Closed);
        app.update();
        assert_eq!(app.world().resource::<FortressApplication>().0, None);
        let world = app.world_mut();
        assert_eq!(world.query::<&ApplyWindow>().iter(world).count(), 0);
    }

    /// A guild that holds a fortress cannot apply, an application is for the side that the holder
    /// says, and without a plan a line has its label only.
    #[test]
    fn the_button_follows_the_application_and_the_holder() {
        let own = |fortress_id, side| Some(OwnApplication { fortress_id, side });
        let does = |own: Option<OwnApplication>, holds_one, is_ally| {
            action(own.as_ref(), 6, holds_one, is_ally)
        };
        let to = |side, withdraw, enabled| Action {
            side,
            withdraw,
            enabled,
        };
        assert_eq!(does(None, false, false), to(0, false, true));
        assert_eq!(does(None, false, true), to(1, false, true));
        assert_eq!(does(None, true, false), to(0, false, false));
        assert_eq!(does(own(6, 1), false, false), to(1, true, true));
        assert_eq!(does(own(3, 0), false, false), to(0, false, false));

        let ui = ClientUiStrings::default();
        assert_eq!(times_line(&ui, WAR_LABEL, None), WAR_LABEL.1);
    }
}
