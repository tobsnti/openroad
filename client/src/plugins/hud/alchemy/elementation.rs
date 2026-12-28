//! The third page of the alchemy box: it takes equipment apart.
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

use packets::agent::alchemy::{AlchemyDismantleRequest, AlchemyDismantleResponse};
use packets::agent::character_data::{InventoryItem, ItemTypeData};
use sro_textdata::itemdata::RONDO;

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::alchemy::model::{AlchemyState, EQUIP_SLOT};
use crate::plugins::hud::alchemy::outcome::{fill, Row, MSG_NOT_FUSED};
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

/// The page slot of the equipment. In that of the others the rondo is shown.
pub const PIECE: usize = 1;

/// `_SLOT_01..08`: two rows of four. The first is for the equipment, the others take nothing.
const XS: [f32; 4] = [164.0, 212.0, 260.0, 308.0];
const YS: [f32; 2] = [PAGE_RECT.1 + 51.0, PAGE_RECT.1 + 98.0];
/// `_EDIT_COUNT` `156,183,65,20`, for one line of text in its middle.
const COUNT: LayoutRect = (156.0, PAGE_RECT.1 + 187.0, 65.0, 12.0);
/// `_BUTTON_PROCESS` `253,179,0,0`, on the same art as the button of the other pages.
const BUTTON: LayoutRect = (253.0, PAGE_RECT.1 + 179.0, BUTTON_RECT.2, BUTTON_RECT.3);
/// Ours: two lines in the band between the slots and the button.
const NOTE: LayoutRect = (20.0, PAGE_RECT.1 + 140.0, 336.0, 28.0);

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

/// The question before it, whose words the newer window of the original has too.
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
        let equipment = state.slot(PIECE).and_then(|slot| {
            let item = bag.get(slot)?;
            Some((slot, item, row_of(item)?))
        });
        Self {
            rondo,
            pieces,
            equipment,
        }
    }

    /// Whether there is equipment, and rondo enough for it.
    fn can_go(&self) -> bool {
        let takes = self.equipment.map(|(_, _, row)| row.rondo());
        takes.is_some_and(|takes| takes <= self.pieces)
    }

    /// What the page says: how much rondo there is and is needed, or what is missing.
    fn note(&self, ui_strings: &ClientUiStrings) -> String {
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

    let rondo = laid.rondo.and_then(|row| row.icon_path());
    spawn_slot(
        content,
        asset_server,
        (EQUIP_SLOT, EQUIP_RECT),
        true,
        rondo,
        s,
    )
    .with_child(StackCount(
        u16::try_from(laid.pieces).ok().filter(|pieces| *pieces > 0),
    ));
    let places = YS.into_iter().flat_map(|y| XS.map(|x| (x, y, SLOT, SLOT)));
    for (nth, rect) in places.enumerate() {
        if nth == 0 {
            let icon = laid.equipment.and_then(|(_, _, row)| row.icon_path());
            spawn_slot(content, asset_server, (PIECE, rect), true, icon, s);
        } else {
            let lid = asset_server.load(SLOT_DDJ);
            content.spawn(art_piece(lid, NodeImageMode::Stretch, rect, s));
        }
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

    let word = ui_strings.get_or("UIIT_CTL_ALCHEMYBOX_BUTTON_DISMANTLING", "Dismantle");
    spawn_button(content, asset_server, fonts, BUTTON, word, s).observe(on_button);
}

/// On the question whether to take the equipment in this slot of the bag apart.
#[derive(Component)]
struct Asked(u8);

/// Asks before anything is sent, for the equipment is gone after it: that is ours on this page.
fn on_button(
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

/// 0xB157. What came of it is told before it, so only a refusal has a line.
pub fn tell_refusal(
    mut answers: MessageReader<AlchemyDismantleResponse>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    for code in answers.read().filter_map(|answer| answer.error_code) {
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

    /// A blade that takes two rondos lies on the page, out of a bag with one.
    fn page() -> App {
        let mut app = hud_app();
        let world = app.world_mut();
        let rows = [
            row(BLADE, "ITEM_CH_BLADE_01_A", 39_999),
            row(RONDO_ID, RONDO, 400),
        ];
        world.resource_mut::<Tables>().item_data = ClientItemData::from_data(ItemData(rows.into()));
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
        let mut slots = vec![None; 45];
        slots[20] = Some(blade);
        slots[30] = Some(stack(RONDO_ID, 1));
        world.spawn((Player, Inventory { slots, ..default() }));
        let mut state = world.resource_mut::<AlchemyState>();
        state.open = true;
        state.page = AlchemyPage::Elementation;
        state.place(PIECE, 20);
        app.update();
        app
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
        let mut last_line = |result, error_code| {
            let answer = AlchemyDismantleResponse { result, error_code };
            app.world_mut().write_message(answer);
            app.update();
            let log = app.world().resource::<SystemMessageLog>();
            log.iter().last().map(|line| line.text.clone())
        };
        assert_eq!(last_line(1, None), None);
        let refused = last_line(2, Some(0x5813)).expect("a line");
        assert_eq!(refused, "Repair invalid items cannot be disjointed.");
    }
}
