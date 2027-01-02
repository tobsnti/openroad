//! The bag page of the COS window (`CIFCOSInventory`): what a grab pet or a transport
//! carries, 28 slots at a time. It is drawn from the player's own copy of
//! `resinfo/ifcosinventory.txt`; for a transport the section `TradeInfo` comes to that, with
//! the total price of the goods, the stars they have and the button that sells all of them
//! [F OpenVSRO, e404152d5].
//!
//! **Capacity is not 28.** The grid is one of [`PAGE_COUNT`] pages, which every bag has; how
//! many slots there are says `0x30C8`'s `inventory_size` byte. The cells past them are blocked:
//! they show a picture of that and nothing happens there.

use bevy::ecs::system::SystemParam;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::character_data::InventoryItem;
use packets::agent::pet::{CosKind, COS_INVENTORY_PAGE_SLOTS};

use super::carry::on_cos_slot_press;
use super::model::CosPage;
use super::state::{Cos, ShownCos};
use super::ui::CosPageRoot;
use crate::assets::resinfo::interface_text::layout::{MissingRect, WindowResinfo};
use crate::assets::resinfo::interface_text::{Element, InterfaceText, Value};
use crate::assets::FontAssets;
use crate::plugins::hud::game_window::{abs_node, text_line};
use crate::plugins::hud::layout::{control_rect, spawn_controls, LayoutEntities};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::slot::{over_slot, SlotEdge, SlotPlus, StackCount};
use crate::plugins::net::inventory::stack_count;
use crate::plugins::net::job::OwnTrade;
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
/// The first of the stars, which follow each other.
const FIRST_STAR: i32 = 26;
/// The line of the total with its frame and its ground, and the one of the stars.
const TRADE_LINES: std::ops::RangeInclusive<i32> = 20..=30;
const SELL_ALL: i32 = 35;

/// What colour the stars have, by how many there are.
const STAR_COLORS: [Color; 5] = [
    Color::srgb_u8(60, 155, 232),
    Color::srgb_u8(52, 201, 124),
    Color::WHITE,
    Color::srgb_u8(255, 126, 0),
    Color::srgb_u8(250, 72, 72),
];

const GRID_COLS: u8 = 7;
const GRID_ROWS: u8 = 4;
const _: () = assert!(GRID_COLS * GRID_ROWS == COS_INVENTORY_PAGE_SLOTS);
/// Shared with the player's inventory — and the reason 252×144 divides evenly.
pub(super) const CELL: f32 = 36.0;
/// The arrows of the pages, and the number between them (`resinfo/ifspincontrol.txt`).
const ARROW: f32 = 16.0;
const NUMBER: (f32, f32, f32) = (4.0, 18.0, 12.0);

const LATTICE_DIR: &str = "media://interface/ifcommon/lattice_window/com_lattice_";

/// How many pages every bag has, whatever fits into it
/// `[F OpenVSRO, e404152d5: CIFCOSInventory::SetSlotCount]`.
const PAGE_COUNT: u8 = 7;

/// What a cell past the end of the bag shows
/// `[F OpenVSRO, e404152d5: CIFCOSInventory::UpdatePageLayout]`.
const BLOCKED: &str = "media://interface/pet/pt_block.ddj";

/// One cell of the pet bag, indexed within the current page.
#[derive(Component, Clone, Copy)]
pub struct CosGridCell {
    pub index: u8,
}

/// The icon inside a [`CosGridCell`].
#[derive(Component, Clone, Copy)]
pub struct CosSlotIcon;

/// The picture over a cell past the end of the bag.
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

/// One of the stars for the goods of a trader, by how many are in front of it.
#[derive(Component)]
pub struct Star(usize);

/// The button that sells all of the goods. What it does is up to the store.
#[derive(Component)]
pub struct SellAll;

#[derive(Component, Clone, Copy)]
enum PageArrow {
    Back,
    On,
}

/// Which page of the bag is shown, from 0.
#[derive(Resource, Default)]
pub struct CosBagPage(pub u8);

impl CosBagPage {
    /// The absolute bag slot a cell on this page stands for.
    pub fn slot_of(&self, index: u8) -> u8 {
        self.0 * COS_INVENTORY_PAGE_SLOTS + index
    }
}

/// Whose bag is shown: that of the COS that the command bar acts on, or of the oldest that
/// has one.
#[derive(SystemParam)]
pub struct ShownBag<'w> {
    shown: ShownCos<'w>,
}

impl ShownBag<'_> {
    pub fn owner(&self) -> Option<&Cos> {
        let has_bag = |cos: &&Cos| CosPage::Inventory.is_for(cos.kind);
        let about = self.shown.get().filter(has_bag);
        about.or_else(|| self.shown.state.cos.iter().find(has_bag))
    }

    fn capacity(&self) -> u8 {
        self.owner().map_or(0, |cos| cos.body.inventory_size)
    }

    fn is_changed(&self) -> bool {
        self.shown.is_changed()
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
    let font = TextFont::from(fonts.nine.clone());
    let mut draw = |controls: &[Element], wanted: &dyn Fn(i32) -> bool| -> LayoutEntities {
        let wanted = controls.iter().filter(|control| wanted(id_of(control)));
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
    let trade = draw(&goods, &|id| TRADE_LINES.contains(&id) || id == SELL_ALL);

    commands.entity(page).insert(BagDrawn);
    if let Some(&title) = drawn.text_by_id.get(&TITLE) {
        commands.entity(title).insert(BagText::Title);
    }
    if let Some(&amount) = trade.text_by_id.get(&TOTAL) {
        commands.entity(amount).insert(BagText::Total);
    }
    for (id, &control) in &trade.by_id {
        let mut control = commands.entity(control);
        control.insert(Visibility::Hidden);
        match *id {
            SELL_ALL => control.insert((ForGoods, SellAll)),
            star @ FIRST_STAR.. => control.insert(Star((star - FIRST_STAR) as usize)),
            _ => control.insert(ForGoods),
        };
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
        text_line(
            &fonts,
            0,
            Justify::Center,
            (x + ARROW, y + down, number_width, height),
        ),
        ChildOf(page),
    ));
}

fn sections(file: &InterfaceText) -> Result<[Vec<Element>; 2], MissingRect> {
    let [bag, goods] = SECTIONS.map(|name| section(file, name));
    Ok([bag?, goods?])
}

/// The controls of one section of a layout file.
pub(super) fn section(file: &InterfaceText, name: &str) -> Result<Vec<Element>, MissingRect> {
    let found = file.0.iter().find(|section| section.name == name);
    let found = found.map(|section| section.structs.clone());
    found.ok_or_else(|| MissingRect::Section(name.into()))
}

fn id_of(control: &Element) -> i32 {
    match control.entries.get("ID") {
        Some(Value::Integer(id)) => *id,
        _ => 0,
    }
}

fn on_page_arrow(activate: On<Activate>, arrows: Query<&PageArrow>, mut page: ResMut<CosBagPage>) {
    let Ok(arrow) = arrows.get(activate.entity) else {
        return;
    };
    page.0 = match arrow {
        PageArrow::Back => page.0.saturating_sub(1),
        PageArrow::On => (page.0 + 1).min(PAGE_COUNT - 1),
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
                Pickable::default(),
                Hovered::default(),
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
            .observe(on_cos_slot_press)
            .with_children(|cell| {
                cell.spawn((CosSlotIcon, picture(Handle::default())));
                cell.spawn(SlotEdge::default());
                cell.spawn(StackCount::default());
                cell.spawn(SlotPlus::default());
                cell.spawn((CosSlotBlocked, picture(asset_server.load(BLOCKED))));
            });
        }
    });
}

/// Something that can lie over the slot of a cell.
fn picture(image: Handle<Image>) -> impl Bundle {
    let image = ImageNode {
        image,
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    (over_slot(), image, Visibility::Hidden, Pickable::IGNORE)
}

/// Mirror the bag onto the page.
#[allow(clippy::too_many_arguments)]
pub fn refresh_cos_inventory(
    bag: ShownBag,
    page: Res<CosBagPage>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    drawn: Query<(), Added<BagDrawn>>,
    mut cells: Query<(&CosGridCell, &Children, &mut Pickable)>,
    mut icons: Query<(&mut ImageNode, &mut Visibility), With<CosSlotIcon>>,
    (mut edges, mut counts, mut pluses): (
        Query<&mut SlotEdge>,
        Query<&mut StackCount>,
        Query<&mut SlotPlus>,
    ),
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
                format!("{title} ({number}/{PAGE_COUNT})")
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

    for (cell, children, mut pickable) in &mut cells {
        let slot = page.slot_of(cell.index);
        let item = owner.and_then(|cos| cos.bag_get(slot));
        let row = item.and_then(|item| item_data.get(&(item.ref_id as i32)));
        let is_blocked = slot >= capacity;
        pickable.set_if_neq(match is_blocked {
            true => Pickable::IGNORE,
            false => Pickable::default(),
        });
        for child in children.iter() {
            if let Ok((mut icon, mut visibility)) = icons.get_mut(child) {
                match row.and_then(|row| row.icon_path()) {
                    Some(path) => {
                        icon.image = asset_server.load(path);
                        *visibility = Visibility::Inherited;
                    }
                    None => *visibility = Visibility::Hidden,
                }
            }
            if let Ok(mut shown) = edges.get_mut(child) {
                shown.set_if_neq(SlotEdge::of(row, item));
            }
            if let Ok(mut shown) = counts.get_mut(child) {
                shown.set_if_neq(StackCount::of(item, item_data));
            }
            if let Ok(mut shown) = pluses.get_mut(child) {
                shown.set_if_neq(SlotPlus::of(item));
            }
            if let Ok(mut visibility) = blocked.get_mut(child) {
                *visibility = if is_blocked {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
            }
        }
    }
}

/// The goods of a trader show as many stars as the server says, all in one colour.
pub fn show_stars(
    bag: ShownBag,
    trade: Res<OwnTrade>,
    mut stars: Query<(&Star, &mut ImageNode, &mut Visibility)>,
) {
    let is_transport = |cos: &Cos| cos.kind == CosKind::Transport;
    let count = match bag.owner().is_some_and(is_transport) {
        true => usize::from(trade.stars).min(STAR_COLORS.len()),
        false => 0,
    };
    for (star, mut image, mut visibility) in &mut stars {
        if star.0 >= count {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);
        let color = STAR_COLORS[count - 1];
        if image.color != color {
            image.color = color;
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

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceTextAsset;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::cos::ActiveCosList;
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::cos::state::CosState;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::message_box::testing::box_app;
    use crate::plugins::hud::store::ui::testing::stack;

    /// The layout file has come: two sections with these controls, and nothing about them but
    /// their `ID`.
    fn file_comes(app: &mut App) {
        let mut file = Vec::new();
        for (section, ids) in [
            ("Create", vec![TITLE, LATTICE, PAGES]),
            ("TradeInfo", (TOTAL..=30).chain([SELL_ALL]).collect()),
        ] {
            file.push(format!("Section = {section},\"0,0,0,0\",\"0\""));
            file.push(String::from("{"));
            for id in ids {
                file.push(format!("CONTROL_{id}:CIFStatic"));
                file.push(String::from("{"));
                file.push(format!("ID=INTEGER,\"{id}\""));
                if id >= FIRST_STAR {
                    file.push(String::from("DDJ=STRING,\"star.ddj\""));
                }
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

    /// How many cells of the page show that they are blocked, and how many are passed by the
    /// pointer.
    fn blocked(app: &mut App) -> [usize; 2] {
        let world = app.world_mut();
        let mut pictures = world.query_filtered::<&Visibility, With<CosSlotBlocked>>();
        let pictures = pictures.iter(world);
        let shown = pictures.filter(|picture| **picture != Visibility::Hidden);
        let shown = shown.count();
        let mut cells = world.query_filtered::<&Pickable, With<CosGridCell>>();
        let passed = cells.iter(world).filter(|cell| **cell == Pickable::IGNORE);
        [shown, passed.count()]
    }

    fn has_button(app: &mut App) -> bool {
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<&Visibility, With<SellAll>>();
        *buttons.single(world).expect("the button") != Visibility::Hidden
    }

    /// The colours of the stars that are to be seen.
    fn stars(app: &mut App) -> Vec<Color> {
        let mut stars = app
            .world_mut()
            .query_filtered::<(&ImageNode, &Visibility), With<Star>>();
        let stars = stars.iter(app.world());
        let seen = stars.filter(|(_, visibility)| **visibility != Visibility::Hidden);
        seen.map(|(image, _)| image.color).collect()
    }

    /// 10 pieces in slot 0 and one in slot 29, the last there is, at 7 each. They have two
    /// stars, and then more than there are.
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
        .init_resource::<OwnTrade>()
        .add_systems(
            Update,
            (draw_bag_page, refresh_cos_inventory, show_stars).chain(),
        );
        app.world_mut()
            .spawn((CosPageRoot(CosPage::Inventory), Node::default()));
        app.update();
        file_comes(&mut app);
        app.update();
        app.update();
        let title = "Special Item Inventory";
        let told = |page: u8| [format!("{title} ({page}/7)"), page.to_string(), "77".into()];
        assert_eq!(written(&mut app), told(1));
        assert_eq!(blocked(&mut app), [0; 2]);

        let mut arrows = app.world_mut().query::<(Entity, &PageArrow)>();
        let mut arrows = arrows.iter(app.world());
        let (entity, _) = arrows
            .find(|(_, arrow)| matches!(arrow, PageArrow::On))
            .expect("the page has its arrows");
        for (presses, page, past_the_end) in [(1, 2, 26), (8, 7, 28)] {
            for _ in 0..presses {
                app.world_mut().trigger(Activate { entity });
            }
            app.update();
            assert_eq!(written(&mut app), told(page));
            assert_eq!(blocked(&mut app), [past_the_end; 2], "page {page}");
        }

        assert!(stars(&mut app).is_empty());
        for (told, seen) in [(2, 2), (9, 5)] {
            app.world_mut().resource_mut::<OwnTrade>().stars = told;
            app.update();
            assert_eq!(stars(&mut app), vec![STAR_COLORS[seen - 1]; seen]);
        }
        assert!(has_button(&mut app));
        app.world_mut().resource_mut::<CosState>().cos.clear();
        app.update();
        assert!(stars(&mut app).is_empty());
        assert!(!has_button(&mut app));
    }

    #[test]
    fn a_cell_stands_for_a_slot_of_its_page() {
        let page = CosBagPage(2);
        assert_eq!(page.slot_of(0), 56);
        assert_eq!(page.slot_of(27), 83);
    }
}
