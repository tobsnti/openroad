//! The third page of the alchemy box: it takes equipment apart, or makes a stone of a
//! [`Tablet`] and its elements.
//!
//! Idea: the rondo that this takes comes out of the bag by itself, whichever stack it is in,
//! as in the newer window of the original. So only the equipment is laid on the page, wherever
//! it is dropped, and the page tells how much rondo it takes and how much there is. The server
//! does it at once and tells of each thing that comes of it before it answers: there is
//! nothing to wait for and nothing to cancel [F OpenVSRO, e404152d5].
//!
//! The places are those of `resinfo/ifalchemyprocess.txt`, page-local like those of the other
//! pages. Its arrows and its second button are not drawn: one piece at a time can be taken
//! apart, so there is no number to choose, and both buttons would do the same.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::Activate;

use packets::agent::alchemy::{
    Alchemy7155Response, AlchemyDismantleRequest, AlchemyDismantleResponse,
};
use packets::agent::character_data::{InventoryItem, ItemTypeData};
use sro_textdata::itemdata::RONDO;

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::alchemy::model::{AlchemyState, EQUIP_SLOT};
use crate::plugins::hud::alchemy::outcome::{fill, Row, MSG_NOT_FUSED};
use crate::plugins::hud::alchemy::tablet::{is_tablet, Tablet, NO_ELEMENTS};
use crate::plugins::hud::alchemy::ui::{
    spawn_button, spawn_slot, LayoutRect, BUTTON_RECT, EQUIP_RECT, PAGE_RECT, PAGE_TEXT_COLOR,
    SLOT, SLOT_DDJ, TEXT_FONT_SIZE,
};
use crate::plugins::hud::game_window::{abs_node, art_piece};
use crate::plugins::hud::modal_dialog::{Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::scale::text_px;
use crate::plugins::hud::slot::StackCount;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, plain_text, ClientItemData, ClientUiStrings, Tables};

/// The page slot of the equipment or the tablet. In that of the others the rondo is shown.
pub const PIECE: usize = 1;

/// `_SLOT_01..08`: two rows of four. The first is for the equipment, and the first four are
/// for the elements of a tablet. The others take nothing.
const XS: [f32; 4] = [164.0, 212.0, 260.0, 308.0];
const YS: [f32; 2] = [PAGE_RECT.1 + 51.0, PAGE_RECT.1 + 98.0];
/// `_EDIT_COUNT` `156,183,65,20`, for one line of text in its middle.
const COUNT: LayoutRect = (156.0, PAGE_RECT.1 + 187.0, 65.0, 12.0);
/// `_BUTTON_PROCESS` `253,179,0,0`, on the same art as the button of the other pages.
const BUTTON: LayoutRect = (253.0, PAGE_RECT.1 + 179.0, BUTTON_RECT.2, BUTTON_RECT.3);
/// Ours: two lines in the band between the slots and the button.
const NOTE: LayoutRect = (20.0, PAGE_RECT.1 + 140.0, 336.0, 28.0);
/// Ours: how much one sees of an element that the bag has too few of.
const MISSING: f32 = 0.35;

const BUY_RONDO: Row = (
    "UIIT_STT_ALCHEMYBOX_TIP_DISMANTLING_MAIN_SLOT",
    "Place Destroyer Rondo. Destroyer Rondo can be purchase at the Grocery shop.",
);
const NO_EQUIPMENT: Row = (
    "UIIT_MSG_ENCHANT_LOAD_EQUIP_FIRST",
    "You have to put equipment first.",
);
const HAS_AND_TAKES: Row = (
    "UIIT_STT_ALCHEMYBOX_HELP_DISMANTLING_1",
    "Number of Destroyer Rondo in inventory : %d<br>Number of Destroyer Rondo require : %d",
);
const TOO_LITTLE_RONDO: Row = (
    "UIIT_MSG_ENCHANTERR_RONDO2_INSUFFICIENCY",
    "Insufficient amount of destroyer rondo.",
);

const MAKES_A_STONE: Row = (
    "UIIT_STT_ALCHEMYBOX_TIP_MANUFACTURING_BUTTON",
    "You can make an attribute stone by fusing tablet and elements.",
);
const DISMANTLE: Row = ("UIIT_CTL_ALCHEMYBOX_BUTTON_DISMANTLING", "Dismantle");
const MANUFACTURE: Row = ("UIIT_CTL_ALCHEMYBOX_BUTTON_MANUFACTURING", "Manufacture");

/// The question before equipment is taken apart, whose words the newer window of the original has too.
const QUESTION: BoxPlan = BoxPlan {
    size: (360.0, 130.0),
    title: (60.0, 12.0, 240.0, 14.0),
    title_text: (
        "UIIT_PAG_ALCHEMYBOX_TITLE_DISMANTLING",
        "Equipment disjoint alert window",
    ),
    confirm: (98.0, 88.0, 76.0, 24.0),
    cancel: Some((178.0, 88.0, 76.0, 24.0)),
};
const WHAT: Area = (30.0, 46.0, 300.0, 14.0);
const WHETHER: Area = (30.0, 64.0, 300.0, 14.0);

/// The original's line for a code that this is refused with [F OpenVSRO, e404152d5].
fn refusal(code: u16) -> Row {
    match code {
        0x5807 => (
            "UIIT_MSG_ENCHANT_NOT_ENOUGH_ITEM",
            "Not enough items to fuse.",
        ),
        0x5808 => (
            "UIIT_MSG_ALCHEMY_NOT_ENOUGH_INVENTORY",
            "Alchemy has been cancelled due to insufficient space in inventory.",
        ),
        0x5811 => (
            "UIIT_STRGERR_CANNOT_BE_USED_TO_TARGET",
            "The type does not suit the corresponding item.",
        ),
        0x5813 => (
            "UIIT_MSG_ENCHANTERR_RONDO2_UNREPAIRABLE_ITEM",
            "Repair invalid items cannot be disjointed.",
        ),
        0x5815 => (
            "UIIT_MSG_TC_ERROR_NOT_RONDO_HONOR_ITEM",
            "It is impossible to disjoint an honor item.",
        ),
        0x5816 => (
            "UIIT_MSG_ENCHANT_SLOT_MISMATCH_REINFORCE",
            "Item is not for equipment enhancing.",
        ),
        0x5817 => (
            "UIIT_STT_NASRUN_NOT_BREAK",
            "Devil\u{2019}s Spirit is indestructible",
        ),
        _ => MSG_NOT_FUSED,
    }
}

/// What the page works with.
struct Laid<'a> {
    /// The rondo in the bag, by its row, and how much of it there is.
    rondo: Option<&'a ItemDataRow>,
    pieces: u64,
    /// The equipment on the page, with its slot of the bag.
    equipment: Option<(u8, &'a InventoryItem, &'a ItemDataRow)>,
    tablet: Option<Tablet<'a>>,
}

impl<'a> Laid<'a> {
    fn new(state: &AlchemyState, bag: &'a Inventory, items: &'a ClientItemData) -> Self {
        let row_of = |item: &InventoryItem| items.get(&(item.ref_id as i32));
        let (mut rondo, mut pieces) = (None, 0);
        for item in bag.slots.iter().flatten() {
            if let Some(row) = row_of(item).filter(|row| row.code_name() == RONDO) {
                rondo = Some(row);
                pieces += u64::from(stack_count(item).unwrap_or(1));
            }
        }
        let laid = state.slot(PIECE).and_then(|slot| {
            let item = bag.get(slot)?;
            Some((slot, item, row_of(item)?))
        });
        let tablet = laid.filter(|(_, _, row)| is_tablet(row));
        Self {
            rondo,
            pieces,
            equipment: laid.filter(|(_, _, row)| !is_tablet(row)),
            tablet: tablet.and_then(|(slot, _, row)| Tablet::new(slot, row, bag, items)),
        }
    }

    /// Whether there is equipment, and rondo enough for it, or a tablet and its elements.
    fn can_go(&self) -> bool {
        if let Some(tablet) = &self.tablet {
            return tablet.request().is_some();
        }
        let takes = self.equipment.map(|(_, _, row)| row.rondo());
        takes.is_some_and(|takes| takes <= self.pieces)
    }

    /// What the page says: how much rondo there is and is needed, or what is missing.
    fn note(&self, ui_strings: &ClientUiStrings) -> String {
        if self.tablet.is_some() {
            let line = if self.can_go() {
                MAKES_A_STONE
            } else {
                NO_ELEMENTS
            };
            return fill(ui_strings, line, &[]);
        }
        match self.equipment {
            Some((_, _, row)) => {
                let numbers = fill(ui_strings, HAS_AND_TAKES, &[&self.pieces, &row.rondo()]);
                plain_text(&numbers)
            }
            None if self.pieces == 0 => fill(ui_strings, BUY_RONDO, &[]),
            None => fill(ui_strings, NO_EQUIPMENT, &[]),
        }
    }
}

/// Draws what the page has on its art.
pub(super) fn spawn_page(
    content: &mut ChildSpawnerCommands,
    state: &AlchemyState,
    bag: &Inventory,
    tables: &Tables,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    s: f32,
) {
    let ui_strings = &tables.ui_strings;
    let laid = Laid::new(state, bag, &tables.item_data);
    let mut places = YS.into_iter().flat_map(|y| XS.map(|x| (x, y, SLOT, SLOT)));

    if let Some(tablet) = &laid.tablet {
        let icon = tablet.row.icon_path();
        spawn_slot(content, asset_server, (PIECE, EQUIP_RECT), true, icon, s);
        for (element, rect) in tablet.elements.iter().zip(&mut places) {
            let icon = element.row.icon_path().map(|path| asset_server.load(path));
            let picture = art_piece(icon.unwrap_or_default(), NodeImageMode::Stretch, rect, s);
            let mut place = content.spawn(picture);
            place.with_child(StackCount(Some(element.takes)));
            if element.stack.is_none() {
                let mut picture = place.entry::<ImageNode>();
                picture.and_modify(|mut picture| picture.color.set_alpha(MISSING));
            }
        }
    } else {
        let rondo = laid.rondo.and_then(|row| row.icon_path());
        let pieces = u16::try_from(laid.pieces).ok().filter(|pieces| *pieces > 0);
        let place = (EQUIP_SLOT, EQUIP_RECT);
        spawn_slot(content, asset_server, place, true, rondo, s).with_child(StackCount(pieces));
        if let Some(rect) = places.next() {
            let icon = laid.equipment.and_then(|(_, _, row)| row.icon_path());
            spawn_slot(content, asset_server, (PIECE, rect), true, icon, s);
        }
    }
    for rect in places {
        let lid = asset_server.load(SLOT_DDJ);
        content.spawn(art_piece(lid, NodeImageMode::Stretch, rect, s));
    }

    let count = if laid.can_go() { "1/1" } else { "0/0" };
    for (rect, text) in [(NOTE, laid.note(ui_strings)), (COUNT, count.to_owned())] {
        content.spawn((
            Text::new(text),
            TextFont {
                font: fonts.two.clone().into(),
                font_size: FontSize::Px(text_px(TEXT_FONT_SIZE, s)),
                ..default()
            },
            LineHeight::Px(text_px(TEXT_FONT_SIZE, s)),
            TextColor(PAGE_TEXT_COLOR),
            TextLayout::new(Justify::Center, LineBreak::WordBoundary),
            abs_node(rect, s),
            Pickable::IGNORE,
        ));
    }

    let makes = laid.tablet.is_some();
    let (key, fallback) = if makes { MANUFACTURE } else { DISMANTLE };
    let word = ui_strings.get_or(key, fallback);
    let mut button = spawn_button(content, asset_server, fonts, BUTTON, word, s);
    if makes {
        button.observe(on_manufacture);
    } else {
        button.observe(on_dismantle);
    }
}

/// On the question whether to take the equipment in this slot of the bag apart.
#[derive(Component)]
struct Asked(u8);

fn on_manufacture(
    press: On<PointerPress>,
    state: Res<AlchemyState>,
    bags: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    out: NetOut,
    mut log: ResMut<SystemMessageLog>,
) {
    let Ok(bag) = bags.single() else {
        return;
    };
    let laid = Laid::new(&state, bag, &tables.item_data);
    let (PointerButton::Primary, Some(tablet)) = (press.button, laid.tablet) else {
        return;
    };
    match tablet.request() {
        Some(request) => {
            out.send(request);
        }
        None => log.tell(fill(&tables.ui_strings, NO_ELEMENTS, &[])),
    }
}

/// Asks before anything is sent, for the equipment is gone after it: that is ours on this page.
fn on_dismantle(
    press: On<PointerPress>,
    state: Res<AlchemyState>,
    bags: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    boxes: BoxBuilder,
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    let Ok(bag) = bags.single() else {
        return;
    };
    if press.button != PointerButton::Primary {
        return;
    }
    let laid = Laid::new(&state, bag, &tables.item_data);
    let Some((slot, item, _)) = laid.equipment else {
        log.tell(fill(&tables.ui_strings, NO_EQUIPMENT, &[]));
        return;
    };
    if !laid.can_go() {
        log.tell(fill(&tables.ui_strings, TOO_LITTLE_RONDO, &[]));
        return;
    }
    let mut name = item_name(&tables.item_data, &tables.text_names, item.ref_id);
    if let ItemTypeData::Equipment(equipment) = &item.data {
        if equipment.opt_level > 0 {
            name = format!("{name} (+{})", equipment.opt_level);
        }
    }
    let question = boxes.text(
        "UIIT_STT_ALCHEMYBOX_NOTICE_DISMANTLING",
        "Do you want to dismantle selceted item?",
    );
    boxes.open(&mut commands, Asked(slot), &QUESTION, on_answer, |plate| {
        for (area, line) in [(WHAT, name), (WHETHER, question)] {
            plate.spawn(boxes.label(area, line, Color::WHITE, Justify::Center));
        }
    });
}

fn on_answer(
    activate: On<Activate>,
    buttons: Query<&BoxButton>,
    questions: Query<&Asked>,
    out: NetOut,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if let (true, Ok(Asked(slot))) = (button.confirms, questions.get(button.root)) {
        out.send(AlchemyDismantleRequest::new(vec![*slot]));
    }
    commands.entity(button.root).despawn();
}

/// 0xB157 and 0xB155. What came of it is told before it, so only a refusal has a line.
pub fn tell_refusal(
    mut apart: MessageReader<AlchemyDismantleResponse>,
    mut made: MessageReader<Alchemy7155Response>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    let apart = apart.read().filter_map(|answer| answer.error_code);
    let made = made.read().filter_map(|answer| match answer {
        Alchemy7155Response::Refused { code } => Some(*code),
        Alchemy7155Response::Accepted(_) => None,
    });
    for code in apart.chain(made) {
        log.tell(fill(&tables.ui_strings, refusal(code), &[]));
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use packets::agent::character_data::EquipmentData;

    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::hud::alchemy::model::AlchemyPage;
    use crate::plugins::hud::modal_dialog;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::hud::window_smoke::{click, hud_app};

    const BLADE: u32 = 107;
    const RONDO_ID: u32 = 7492;

    fn row(id: u32, code_name: &str, price: u32) -> (i32, ItemDataRow) {
        let mut fields = vec![String::from("0"); 161];
        fields[2] = code_name.to_owned();
        fields[26] = price.to_string();
        (id as i32, test_row(fields))
    }

    /// The page with what lies in slot 20 of this bag.
    fn page_of(rows: Vec<(i32, ItemDataRow)>, bag: Vec<(usize, InventoryItem)>) -> App {
        let mut app = hud_app();
        let world = app.world_mut();
        let rows = ItemData(rows.into_iter().collect());
        world.resource_mut::<Tables>().item_data = ClientItemData::from_data(rows);
        let mut slots = vec![None; 45];
        for (slot, item) in bag {
            slots[slot] = Some(item);
        }
        world.spawn((Player, Inventory { slots, ..default() }));
        let mut state = world.resource_mut::<AlchemyState>();
        state.open = true;
        state.page = AlchemyPage::Elementation;
        state.place(PIECE, 20);
        app.update();
        app
    }

    /// A blade that takes two rondos lies on the page, out of a bag with one.
    fn page() -> App {
        let rows = vec![
            row(BLADE, "ITEM_CH_BLADE_01_A", 39_999),
            row(RONDO_ID, RONDO, 400),
        ];
        let mut blade = stack(BLADE, 1);
        blade.data = ItemTypeData::Equipment(EquipmentData {
            opt_level: 3,
            variance: 0,
            durability: 0,
            mag_params: vec![],
            socket_tag: 1,
            sockets: vec![],
            elixir_tag: 2,
            adv_elixirs: vec![],
        });
        page_of(rows, vec![(20, blade), (30, stack(RONDO_ID, 1))])
    }

    fn last_line(app: &App) -> Option<String> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().last().map(|line| line.text.clone())
    }

    /// What has this text on it, if the player sees it.
    fn shown(app: &mut App, text: &str) -> Option<Entity> {
        let mut texts = app.world_mut().query::<(&Text, &ChildOf)>();
        let mut texts = texts.iter(app.world());
        let (_, on) = texts.find(|(shown, _)| shown.0 == text)?;
        Some(on.parent())
    }

    /// The page counts the rondo in the bag, and asks only when there is enough. A yes sends the
    /// slot of the equipment and nothing else.
    #[test]
    fn a_blade_is_taken_apart_after_a_question() {
        let mut app = page();
        let (connection, _peer) = SilkroadConnection::loopback();
        let server = app.world_mut().spawn((connection, AgentConnection)).id();
        let sent = |app: &App| {
            let connection = app.world().get::<SilkroadConnection>(server);
            connection.expect("connected").queued()
        };
        let numbers = |has| {
            format!(
                "Number of Destroyer Rondo in inventory : {has}\n\
                 Number of Destroyer Rondo require : 2"
            )
        };
        let question = "Do you want to dismantle selceted item?";
        let press_button = |app: &mut App| {
            let button = shown(app, "Dismantle").expect("a button");
            click(app, button);
        };

        assert!(shown(&mut app, &numbers(1)).is_some());
        press_button(&mut app);
        assert!(shown(&mut app, question).is_none());

        let mut bags = app.world_mut().query::<&mut Inventory>();
        let mut bag = bags.single_mut(app.world_mut()).expect("one bag");
        bag.slots[31] = Some(stack(RONDO_ID, 1));
        app.update();
        assert!(shown(&mut app, &numbers(2)).is_some());
        for (confirms, sends) in [(false, vec![]), (true, vec![(0x7157, vec![1, 20])])] {
            press_button(&mut app);
            assert!(shown(&mut app, question).is_some());
            assert!(shown(&mut app, "#107 (+3)").is_some());
            modal_dialog::press(app.world_mut(), confirms);
            assert!(shown(&mut app, question).is_none());
            assert_eq!(sent(&app), sends);
        }
    }

    /// What came of it is told before the answer, so only a refusal has a line.
    #[test]
    fn only_a_refusal_has_a_line() {
        let mut app = page();
        let mut line_after = |result, error_code| {
            let answer = AlchemyDismantleResponse { result, error_code };
            app.world_mut().write_message(answer);
            app.update();
            last_line(&app)
        };
        assert_eq!(line_after(1, None), None);
        let refused = line_after(2, Some(0x5813)).expect("a line");
        assert_eq!(refused, "Repair invalid items cannot be disjointed.");
    }

    /// A tablet has its elements out of the bag, each from one stack, and makes the stone
    /// without a question. While there are too few of one it says so and sends nothing.
    #[test]
    fn a_tablet_finds_its_elements_in_the_bag() {
        const TABLET: u32 = 6295;
        let mut tablet = vec![String::from("0"); 161];
        for (column, id) in [(9, "3"), (10, "3"), (11, "11"), (12, "3")] {
            tablet[column] = id.to_owned();
        }
        for nth in 1..=4 {
            tablet[116 + 2 * nth] = String::from("10");
            tablet[117 + 2 * nth] = format!("ELEMENT_{nth}");
        }
        let mut rows = vec![(TABLET as i32, test_row(tablet))];
        rows.extend((1..=4).map(|id| row(id, &format!("ELEMENT_{id}"), 0)));
        let elements = [
            (30, 1, 10),
            (31, 2, 10),
            (32, 3, 12),
            (33, 4, 9),
            (34, 4, 9),
        ];
        let mut bag = vec![(20, stack(TABLET, 1))];
        bag.extend(elements.map(|(slot, id, pieces)| (slot, stack(id, pieces))));
        let mut app = page_of(rows, bag);
        let (connection, _peer) = SilkroadConnection::loopback();
        app.world_mut().spawn((connection, AgentConnection));
        let press = |app: &mut App| {
            let button = shown(app, "Manufacture").expect("a button");
            click(app, button);
            queued::<AgentConnection>(app.world_mut())
        };

        assert_eq!(press(&mut app), vec![]);
        assert_eq!(last_line(&app).as_deref(), Some(NO_ELEMENTS.1));

        let mut bags = app.world_mut().query::<&mut Inventory>();
        let mut bag = bags.single_mut(app.world_mut()).expect("one bag");
        bag.slots[34] = Some(stack(4, 10));
        app.update();
        let request = (0x7155, vec![2, 2, 5, 20, 30, 31, 32, 34]);
        assert_eq!(press(&mut app), vec![request]);

        let refused = Alchemy7155Response::Refused { code: 0x5808 };
        app.world_mut().write_message(refused);
        app.update();
        assert_eq!(last_line(&app).as_deref(), Some(refusal(0x5808).1));
    }
}
