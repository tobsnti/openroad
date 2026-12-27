//! The bag page of the COS window (`CIFCOSInventory`): what a grab pet or a transport
//! carries, 28 slots at a time. It is drawn from the player's own copy of
//! `resinfo/ifcosinventory.txt`; for a transport the section `TradeInfo` comes to that, of
//! which the total price of the goods is drawn here [F OpenVSRO, e404152d5].
//!
//! **Capacity is not 28.** The grid is one *page*; how many slots actually
//! exist is `0x30C8`'s `inventory_size` byte (growth pets 0, ability pets up
//! to 140), so cells past the pet's capacity render dimmed and refuse drops.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::character_data::InventoryItem;
use packets::agent::inventory::{
    InventoryOperationRequest, PetBagMoveRequest, PetBagPutRequest, PetBagTakeRequest,
};
use packets::agent::pet::{CosKind, COS_INVENTORY_PAGE_SLOTS};

use super::model::CosPage;
use super::state::{Cos, CosState};
use super::ui::CosPageRoot;
use crate::assets::resinfo::interface_text::layout::{MissingRect, WindowResinfo};
use crate::assets::resinfo::interface_text::{font_index_px, Element, InterfaceText, Value};
use crate::assets::FontAssets;
use crate::plugins::cos::{ActiveCosList, RiderState};
use crate::plugins::hud::cos_command::{bar_subject, CosBarSubject};
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::layout::{control_rect, spawn_controls, LayoutEntities};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::slot::{over_slot, StackCount};
use crate::plugins::net::inventory::stack_count;
use crate::plugins::textdata::{ClientItemData, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;

const FILE: &str = "media://resinfo/ifcosinventory.txt";
/// The sections of the file: what every bag has, and what the goods of a trader add.
const SECTIONS: [&str; 2] = ["Create", "TradeInfo"];

// The controls the code works with, by their `ID`.
const TITLE: i32 = 6;
const LATTICE: i32 = 15;
const PAGES: i32 = 17;
const TOTAL: i32 = 23;
/// The line of the total: its frame, its ground, the words and the amount. The rest of the
/// section is about the trade.
const TOTAL_LINE: std::ops::RangeInclusive<i32> = 20..=24;

const GRID_COLS: u8 = 7;
const GRID_ROWS: u8 = 4;
const _: () = assert!(GRID_COLS * GRID_ROWS == COS_INVENTORY_PAGE_SLOTS);
/// Shared with the player's inventory — and the reason 252×144 divides evenly.
const CELL: f32 = 36.0;
/// The arrows of the pages, and the number between them (`resinfo/ifspincontrol.txt`).
const ARROW: f32 = 16.0;
const NUMBER: (f32, f32, f32) = (4.0, 18.0, 12.0);

const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";

/// Colour of a cell past the pet's `inventory_size` — the slot exists on the
/// page but not in the bag.
const BEYOND_CAPACITY_TINT: Color = Color::srgba(0.0, 0.0, 0.0, 0.45);

/// One cell of the pet bag, indexed within the current page.
#[derive(Component, Clone, Copy)]
pub struct CosGridCell {
    pub index: u8,
}

/// The icon inside a [`CosGridCell`].
#[derive(Component, Clone, Copy)]
pub struct CosSlotIcon;

/// The dimming overlay for cells past capacity.
#[derive(Component, Clone, Copy)]
pub struct CosSlotBlocked;

/// The page is drawn.
#[derive(Component)]
pub struct BagDrawn;

/// What stands on the page and changes with the bag.
#[derive(Component, Clone, Copy)]
pub enum BagText {
    /// Whose bag it is and which page of how many.
    Title,
    Page,
    /// What the goods cost, all together.
    Total,
}

/// A control for the goods of a trader, which a grab pet has none of.
#[derive(Component)]
pub struct ForGoods;

#[derive(Component, Clone, Copy)]
enum PageArrow {
    Back,
    On,
}

/// Which page of the bag is shown; `inventory_size` decides how many exist.
#[derive(Resource, Default)]
pub struct CosBagPage(pub u8);

impl CosBagPage {
    /// How many pages a bag of `capacity` slots needs (at least one, so an
    /// empty growth-pet bag still draws its frame).
    pub fn page_count(capacity: u8) -> u8 {
        capacity.div_ceil(COS_INVENTORY_PAGE_SLOTS).max(1)
    }

    /// The absolute bag slot a cell on this page stands for.
    pub fn slot_of(&self, index: u8) -> u8 {
        self.0 * COS_INVENTORY_PAGE_SLOTS + index
    }
}

/// Whose bag is shown: that of the COS that the command bar acts on, or of the oldest that
/// has one.
#[derive(SystemParam)]
pub struct ShownBag<'w> {
    state: Res<'w, CosState>,
    subject: Res<'w, CosBarSubject>,
    summons: Res<'w, ActiveCosList>,
    rider: Res<'w, RiderState>,
}

impl ShownBag<'_> {
    fn owner(&self) -> Option<&Cos> {
        let has_bag = |cos: &&Cos| matches!(cos.kind, CosKind::GrabPet | CosKind::Transport);
        let about = bar_subject(&self.subject, &self.summons, &self.rider);
        let about = about.and_then(|cos| self.state.get(cos.unique_id));
        about
            .filter(has_bag)
            .or_else(|| self.state.cos.iter().find(has_bag))
    }

    fn capacity(&self) -> u8 {
        self.owner().map_or(0, |cos| cos.body.inventory_size)
    }

    fn is_changed(&self) -> bool {
        self.state.is_changed()
            || self.subject.is_changed()
            || self.summons.is_changed()
            || self.rider.is_changed()
    }
}

/// Draw the page once its layout file is there.
pub fn draw_bag_page(
    pages: Query<(Entity, &CosPageRoot), Without<BagDrawn>>,
    mut resinfo: WindowResinfo,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let mut pages = pages.iter();
    let Some((page, _)) = pages.find(|(_, root)| root.0 == CosPage::Inventory) else {
        return;
    };
    let Some([bag, goods]) = resinfo.read("cos bag", FILE, sections) else {
        return;
    };
    let s = hud_scale();
    let font = |size: f32| TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(size),
        ..default()
    };
    let mut draw = |controls: &[Element], wanted: &dyn Fn(i32) -> bool| -> LayoutEntities {
        let wanted = controls.iter().filter(|control| wanted(id_of(control)));
        let font = font(font_index_px(0));
        let strings = &tables.ui_strings;
        spawn_controls(
            &mut commands,
            &asset_server,
            strings,
            &font,
            wanted,
            page,
            s,
        )
    };
    let drawn = draw(&bag, &|id| ![LATTICE, PAGES].contains(&id));
    let total = draw(&goods, &|id| TOTAL_LINE.contains(&id));

    commands.entity(page).insert(BagDrawn);
    if let Some(&title) = drawn.text_by_id.get(&TITLE) {
        commands.entity(title).insert(BagText::Title);
    }
    if let Some(&amount) = total.text_by_id.get(&TOTAL) {
        commands.entity(amount).insert(BagText::Total);
    }
    for &control in total.by_id.values() {
        commands
            .entity(control)
            .insert((ForGoods, Visibility::Hidden));
    }
    let rect = |id: i32| {
        bag.iter()
            .find(|control| id_of(control) == id)
            .map(control_rect)
    };
    if let Some(rect) = rect(LATTICE) {
        spawn_cells(&mut commands, &asset_server, page, rect, s);
    }
    let Some((x, y, width, _)) = rect(PAGES) else {
        return;
    };
    for (arrow, name, x) in [
        (PageArrow::Back, "left", x),
        (PageArrow::On, "right", x + width - ARROW),
    ] {
        let face = |state: &str| {
            let art = format!("media://interface/ifcommon/com_{name}_arrow{state}.ddj");
            asset_server.load(art)
        };
        let faces = ImageButtonStyle {
            normal: face(""),
            hover: face("_focus"),
            press: face("_press"),
            ..default()
        };
        let image = ImageNode {
            image: faces.normal.clone(),
            image_mode: NodeImageMode::Stretch,
            ..default()
        };
        let node = abs_node((x, y, ARROW, ARROW), s);
        let mut button = commands.spawn((arrow, Button, Hovered::default(), node, image, faces));
        button.insert(ChildOf(page)).observe(on_page_arrow);
    }
    let (down, number_width, height) = NUMBER;
    commands.spawn((
        BagText::Page,
        Text::default(),
        font(text_px(font_index_px(0), s)),
        TextLayout::justify(Justify::Center),
        abs_node((x + ARROW, y + down, number_width, height), s),
        Pickable::IGNORE,
        ChildOf(page),
    ));
}

fn sections(file: &InterfaceText) -> Result<[Vec<Element>; 2], MissingRect> {
    let section = |name: &str| {
        let found = file.0.iter().find(|section| section.name == name);
        let found = found.map(|section| section.structs.clone());
        found.ok_or_else(|| MissingRect::Section(name.into()))
    };
    let [bag, goods] = SECTIONS.map(section);
    Ok([bag?, goods?])
}

fn id_of(control: &Element) -> i32 {
    match control.entries.get("ID") {
        Some(Value::Integer(id)) => *id,
        _ => 0,
    }
}

fn on_page_arrow(
    activate: On<Activate>,
    arrows: Query<&PageArrow>,
    bag: ShownBag,
    mut page: ResMut<CosBagPage>,
) {
    let Ok(arrow) = arrows.get(activate.entity) else {
        return;
    };
    page.0 = match arrow {
        PageArrow::Back => page.0.saturating_sub(1),
        PageArrow::On => (page.0 + 1).min(CosBagPage::page_count(bag.capacity()) - 1),
    };
}

/// The wells of the grid on the page, inside `rect`.
fn spawn_cells(
    commands: &mut Commands,
    asset_server: &AssetServer,
    page: Entity,
    rect: (f32, f32, f32, f32),
    s: f32,
) {
    let mut grid = commands.spawn((
        Node {
            display: Display::Grid,
            grid_template_columns: RepeatedGridTrack::px(GRID_COLS as u16, CELL * s),
            grid_template_rows: RepeatedGridTrack::px(GRID_ROWS as u16, CELL * s),
            ..abs_node(rect, s)
        },
        Pickable::IGNORE,
        ChildOf(page),
    ));
    grid.with_children(|grid| {
        for index in 0..COS_INVENTORY_PAGE_SLOTS {
            let (row, col) = (index / GRID_COLS, index % GRID_COLS);
            // The lattice art tiles as quarters: the left_up tile carries the
            // inter-cell separator on its right/bottom edges, and the
            // right_*/_down variants terminate the grid — the same rule the
            // player's inventory follows, only at a different extent.
            let quarter = match (row == GRID_ROWS - 1, col == GRID_COLS - 1) {
                (false, false) => "left_up",
                (false, true) => "right_up",
                (true, false) => "left_down",
                (true, true) => "right_down",
            };
            grid.spawn((
                CosGridCell { index },
                Node {
                    width: Val::Px(CELL * s),
                    height: Val::Px(CELL * s),
                    ..default()
                },
                ImageNode {
                    image: asset_server.load(format!("{LATTICE_DIR}{quarter}.ddj")),
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
            ))
            .with_children(|cell| {
                cell.spawn((
                    CosSlotIcon,
                    over_slot(),
                    ImageNode {
                        image: Handle::default(),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Visibility::Hidden,
                    Pickable::IGNORE,
                ));
                cell.spawn(StackCount::default());
                cell.spawn((
                    CosSlotBlocked,
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(0.0),
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(BEYOND_CAPACITY_TINT),
                    Visibility::Hidden,
                    Pickable::IGNORE,
                ));
            });
        }
    });
}

/// Mirror the bag onto the page.
///
/// Cells past `inventory_size` are dimmed rather than hidden: the lattice is a
/// fixed 7×4 page in the art, so a 12-slot bag still draws 28 wells and marks
/// the 16 that do not exist.
#[allow(clippy::too_many_arguments)]
pub fn refresh_cos_inventory(
    bag: ShownBag,
    mut page: ResMut<CosBagPage>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    drawn: Query<(), Added<BagDrawn>>,
    cells: Query<(&CosGridCell, &Children)>,
    mut icons: Query<(&mut ImageNode, &mut Visibility), With<CosSlotIcon>>,
    mut counts: Query<&mut StackCount>,
    mut blocked: Query<&mut Visibility, (With<CosSlotBlocked>, Without<CosSlotIcon>)>,
    mut texts: Query<(&BagText, &mut Text)>,
    mut for_goods: Query<
        &mut Visibility,
        (
            With<ForGoods>,
            Without<CosSlotIcon>,
            Without<CosSlotBlocked>,
        ),
    >,
) {
    if !bag.is_changed() && !page.is_changed() && drawn.is_empty() {
        return;
    }
    let item_data = &tables.item_data;
    let (owner, capacity) = (bag.owner(), bag.capacity());
    let pages = CosBagPage::page_count(capacity);
    if page.0 >= pages {
        page.0 = pages - 1;
    }
    let is_transport = owner.is_some_and(|cos| cos.kind == CosKind::Transport);
    let (key, english) = match is_transport {
        true => ("UIIT_STT_SPECIALTY_INVENTORY", "Special Item Inventory"),
        false => ("UIIT_STT_SILKMALL_PET", "Pet"),
    };
    let number = page.0 + 1;
    for (text, mut shown) in &mut texts {
        let now = match (text, owner) {
            (BagText::Page, _) => number.to_string(),
            (_, None) => String::new(),
            (BagText::Title, Some(_)) => {
                let title = tables.ui_strings.get_or(key, english);
                format!("{title} ({number}/{pages})")
            }
            (BagText::Total, Some(cos)) => cost(&cos.body.items, item_data).to_string(),
        };
        shown.set_if_neq(Text(now));
    }
    for mut visibility in &mut for_goods {
        *visibility = match is_transport {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        };
    }

    for (cell, children) in cells.iter() {
        let slot = page.slot_of(cell.index);
        let item = owner.and_then(|cos| cos.bag_get(slot));
        let beyond = slot >= capacity;
        for child in children.iter() {
            if let Ok((mut icon, mut visibility)) = icons.get_mut(child) {
                match item {
                    Some(item) => {
                        if let Some(path) = item_data
                            .get(&(item.ref_id as i32))
                            .and_then(|row| row.icon_path())
                        {
                            icon.image = asset_server.load(path);
                            *visibility = Visibility::Inherited;
                        } else {
                            *visibility = Visibility::Hidden;
                        }
                    }
                    None => *visibility = Visibility::Hidden,
                }
            }
            if let Ok(mut shown) = counts.get_mut(child) {
                shown.set_if_neq(StackCount::of(item, item_data));
            }
            if let Ok(mut visibility) = blocked.get_mut(child) {
                *visibility = if beyond {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
            }
        }
    }
}

/// What `items` cost all together, by the price that each has in its table.
fn cost(items: &[InventoryItem], item_data: &ClientItemData) -> u64 {
    let cost = |item: &InventoryItem| {
        let row = item_data.get(&(item.ref_id as i32));
        let pieces = stack_count(item).unwrap_or(1);
        u64::from(pieces) * row.map_or(0, |row| row.price())
    };
    items.iter().map(cost).sum()
}

/// Where a pet-bag transfer starts and ends. The three ops the pick pet
/// supports are exactly the three combinations of these two containers, minus
/// inventory→inventory (which is the ordinary 0x7034 move).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BagSide {
    Pet,
    Inventory,
}

/// Request a pet-bag transfer.
///
/// **Whole slots only**: ops 26/27 carry no quantity, so there is no split to
/// offer and none is sent. The move inside the bag names the whole stack, see
/// [`PetBagMoveRequest`].
pub fn pet_bag_transfer(
    cos_unique_id: u32,
    from: (BagSide, u8),
    to: (BagSide, u8),
    amount: u16,
) -> Option<InventoryOperationRequest> {
    match (from, to) {
        ((BagSide::Pet, source), (BagSide::Pet, target)) => {
            (source != target).then_some(InventoryOperationRequest::PetToPet(PetBagMoveRequest {
                cos_unique_id,
                source,
                target,
                amount,
            }))
        }
        ((BagSide::Pet, pet_slot), (BagSide::Inventory, inventory_slot)) => Some(
            InventoryOperationRequest::PetToInventory(PetBagTakeRequest {
                cos_unique_id,
                pet_slot,
                inventory_slot,
            }),
        ),
        ((BagSide::Inventory, inventory_slot), (BagSide::Pet, pet_slot)) => Some(
            InventoryOperationRequest::InventoryToPet(PetBagPutRequest {
                cos_unique_id,
                inventory_slot,
                pet_slot,
            }),
        ),
        // Inventory to inventory is not a pet op at all.
        ((BagSide::Inventory, _), (BagSide::Inventory, _)) => None,
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceTextAsset;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::message_box::testing::box_app;
    use crate::plugins::hud::store::ui::testing::stack;

    /// The layout file has come: two sections with these controls, and nothing about them but
    /// their `ID`.
    fn file_comes(app: &mut App) {
        let mut file = Vec::new();
        for (section, ids) in [
            ("Create", vec![TITLE, LATTICE, PAGES]),
            ("TradeInfo", vec![TOTAL]),
        ] {
            file.push(format!("Section = {section},\"0,0,0,0\",\"0\""));
            file.push(String::from("{"));
            for id in ids {
                file.push(format!("CONTROL_{id}:CIFStatic"));
                file.push(String::from("{"));
                file.push(format!("ID=INTEGER,\"{id}\""));
                file.push(String::from("}"));
            }
            file.push(String::from("}"));
        }
        let server = app.world().resource::<AssetServer>();
        let handle = server.get_handle::<InterfaceTextAsset>(FILE);
        let handle = handle.expect("the page asks for its file");
        let mut files = app.world_mut().resource_mut::<Assets<InterfaceTextAsset>>();
        let file = InterfaceTextAsset(file.into());
        files.insert(&handle, file).expect("the file is there");
    }

    fn written(app: &mut App) -> [String; 3] {
        let mut texts = app.world_mut().query::<(&BagText, &Text)>();
        let mut written = [const { String::new() }; 3];
        for (text, shown) in texts.iter(app.world()) {
            written[*text as usize] = shown.0.clone();
        }
        written
    }

    /// 10 pieces in slot 0 and one in slot 29, at 7 each.
    #[test]
    fn the_page_tells_what_a_transport_carries_and_what_that_costs() {
        let mut fields = vec![String::from("0"); 161];
        fields[26] = "7".into();
        let rows = ItemData([(2147, test_row(fields))].into());
        let mut cow = wolf(0, None, None);
        cow.kind = CosKind::Transport;
        cow.body.inventory_size = 30;
        cow.body.items = [(0, 10), (29, 1)]
            .map(|(slot, pieces)| InventoryItem {
                slot,
                ..stack(2147, pieces)
            })
            .to_vec();

        let mut app = box_app();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(rows),
            ..default()
        })
        .insert_resource(CosState { cos: vec![cow] })
        .init_resource::<CosBagPage>()
        .init_resource::<CosBarSubject>()
        .init_resource::<ActiveCosList>()
        .init_resource::<RiderState>()
        .add_systems(Update, (draw_bag_page, refresh_cos_inventory).chain());
        app.world_mut()
            .spawn((CosPageRoot(CosPage::Inventory), Node::default()));
        app.update();
        file_comes(&mut app);
        app.update();
        app.update();
        let title = "Special Item Inventory";
        let first = [format!("{title} (1/2)"), "1".into(), "77".into()];
        assert_eq!(written(&mut app), first);

        let mut arrows = app.world_mut().query::<(Entity, &PageArrow)>();
        let mut arrows = arrows.iter(app.world());
        let (entity, _) = arrows
            .find(|(_, arrow)| matches!(arrow, PageArrow::On))
            .expect("the page has its arrows");
        for _ in 0..2 {
            app.world_mut().trigger(Activate { entity });
        }
        app.update();
        let second = [format!("{title} (2/2)"), "2".into(), "77".into()];
        assert_eq!(written(&mut app), second);
    }

    /// Each container pair maps to exactly one op, and the two that cross the
    /// boundary carry no quantity — ops 26/27 have no such field.
    #[test]
    fn each_container_pair_maps_to_its_own_op() {
        use BagSide::{Inventory, Pet};

        assert_eq!(
            pet_bag_transfer(11, (Pet, 1), (Pet, 2), 5),
            Some(InventoryOperationRequest::PetToPet(PetBagMoveRequest {
                cos_unique_id: 11,
                source: 1,
                target: 2,
                amount: 5,
            }))
        );
        assert_eq!(
            pet_bag_transfer(11, (Pet, 1), (Inventory, 13), 5),
            Some(InventoryOperationRequest::PetToInventory(
                PetBagTakeRequest {
                    cos_unique_id: 11,
                    pet_slot: 1,
                    inventory_slot: 13,
                }
            ))
        );
        assert_eq!(
            pet_bag_transfer(11, (Inventory, 13), (Pet, 1), 5),
            Some(InventoryOperationRequest::InventoryToPet(
                PetBagPutRequest {
                    cos_unique_id: 11,
                    inventory_slot: 13,
                    pet_slot: 1,
                }
            ))
        );
        // Not pet ops: a plain inventory move, and a no-op onto itself.
        assert_eq!(
            pet_bag_transfer(11, (Inventory, 1), (Inventory, 2), 1),
            None
        );
        assert_eq!(pet_bag_transfer(11, (Pet, 1), (Pet, 1), 1), None);
    }

    /// Capacity is the wire's byte, not the page size: a 140-slot ability pet
    /// pages, a 0-slot growth pet still draws one empty page.
    #[test]
    fn pages_follow_capacity_not_the_grid() {
        assert_eq!(CosBagPage::page_count(0), 1);
        assert_eq!(CosBagPage::page_count(28), 1);
        assert_eq!(CosBagPage::page_count(29), 2);
        assert_eq!(CosBagPage::page_count(140), 5);

        let page = CosBagPage(2);
        assert_eq!(page.slot_of(0), 56);
        assert_eq!(page.slot_of(27), 83);
    }
}
