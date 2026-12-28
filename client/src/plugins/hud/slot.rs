//! What lies on a slot `[F OpenVSRO, e404152d5: CIFInventory::CreateSlot]`.

use bevy::prelude::*;
use bevy::ui::UiSystems;

use packets::agent::character_data::InventoryItem;

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::hud::flipbook::Flipbook;
use crate::plugins::hud::game_window::art_piece;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::inventory::stack_count;
use crate::plugins::textdata::ClientItemData;

/// The side of a slot. In a grid they are 36 apart, the rest is the lattice's.
pub const SLOT_SIZE: f32 = 32.0;

/// Where the icon of a slot is, as a child of the slot: over the whole of it.
pub fn over_slot() -> Node {
    let side = Val::Px(SLOT_SIZE * hud_scale());
    Node {
        position_type: PositionType::Absolute,
        left: Val::ZERO,
        top: Val::ZERO,
        width: side,
        height: side,
        ..default()
    }
}

/// How many pieces lie on a slot, as a child of the slot: white digits on black in its upper left
/// corner `[F OpenVSRO, e404152d5: CIFSlotWithHelp::RenderOverlapCount]`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(Node = over_slot(), Pickable = Pickable::IGNORE)]
pub struct StackCount(pub Option<u16>);

impl StackCount {
    pub fn of(item: Option<&InventoryItem>, items: &ClientItemData) -> Self {
        let row = item.and_then(|item| items.get(&(item.ref_id as i32)));
        Self::pieces(row, item.and_then(stack_count))
    }

    /// Where more than one piece may lie, a single one has its number too
    /// `[F OpenVSRO, e404152d5: CIFSlotWithHelp::CanRenderOverlapCount]`.
    pub fn pieces(row: Option<&ItemDataRow>, pieces: Option<u16>) -> Self {
        let most = row.and_then(|row| row.max_stack());
        Self(pieces.filter(|_| most.is_some_and(|most| most > 1)))
    }
}

/// What a cell shows of an item: the picture as `ItemDataRow::icon_path` spells it, and the number
/// of its pieces. The one place that works out the two, so the views of the storage, the trade and
/// the like never spell them twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownItem {
    pub icon: String,
    pub count: Option<u32>,
}

impl ShownItem {
    /// `None` where the tables have no row or no picture for the item: its cell shows empty.
    pub fn of(item: &InventoryItem, items: &ClientItemData) -> Option<Self> {
        let icon = items.get(&(item.ref_id as i32))?.icon_path()?;
        let count = StackCount::of(Some(item), items).0.map(u32::from);
        Some(Self { icon, count })
    }
}

/// Writes the numbers that are new or have changed.
fn write_stack_counts(
    counts: Query<(Entity, &StackCount), Changed<StackCount>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (entity, count) in &counts {
        let number = count.0.map(|pieces| pieces.to_string());
        let number = number.unwrap_or_default();
        let first = 3.0 - number.len() as f32;
        let mut corner = commands.entity(entity);
        corner.despawn_children().with_children(|corner| {
            for (place, digit) in number.chars().enumerate() {
                let path = format!("media://interface/item_number/item_number_{digit}.ddj");
                let rect = (first + 5.0 * place as f32, 2.0, 8.0, 8.0);
                let art = asset_server.load(path);
                corner.spawn(art_piece(art, NodeImageMode::Stretch, rect, hud_scale()));
            }
        });
    }
}

/// What lies over the picture of a piece of equipment that is no use to the character, or soon
/// will be none, as a child of the slot
/// `[F OpenVSRO, e404152d5: CIFSlotWithHelp::RenderItemOverlays]`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(
    Node = over_slot(),
    ImageNode = stretched(),
    Visibility = Visibility::Hidden,
    Pickable = Pickable::IGNORE
)]
pub enum SlotMark {
    #[default]
    None,
    /// The character cannot wear it.
    Unusable,
    /// Nothing is left of its durability.
    Broken,
    /// Little is left of its durability. This one blinks.
    WornOut,
}

impl SlotMark {
    /// Lays it over the slot with these `children`.
    pub fn put(self, children: &Children, marks: &mut Query<&mut SlotMark>) {
        for child in children {
            if let Ok(mut shown) = marks.get_mut(*child) {
                shown.set_if_neq(self);
            }
        }
    }
}

/// The original shows the 16 pictures in 17 steps of 80 ms.
const WORN_OUT: Flipbook = Flipbook {
    frame_count: 16,
    cols: 8,
    rows: 4,
    frame_ms: 85.0,
    sheet: (128.0, 64.0),
};

fn stretched() -> ImageNode {
    ImageNode {
        image_mode: NodeImageMode::Stretch,
        ..default()
    }
}

/// Draws the marks that are new or have changed.
fn draw_slot_marks(
    mut marks: Query<(&SlotMark, &mut ImageNode, &mut Visibility), Changed<SlotMark>>,
    asset_server: Res<AssetServer>,
) {
    for (mark, mut image, mut visibility) in &mut marks {
        let art = match mark {
            SlotMark::None => {
                *visibility = Visibility::Hidden;
                continue;
            }
            SlotMark::Unusable => "disable",
            SlotMark::Broken => "item_broken",
            SlotMark::WornOut => "item_warning",
        };
        image.image = asset_server.load(format!("media://icon/icon_{art}.ddj"));
        image.rect = None;
        *visibility = Visibility::Inherited;
    }
}

fn blink(time: Res<Time>, mut marks: Query<(&SlotMark, &mut ImageNode)>) {
    let frame = Some(WORN_OUT.rect_at(time.elapsed_secs()));
    for (mark, mut image) in &mut marks {
        if *mark == SlotMark::WornOut && image.rect != frame {
            image.rect = frame;
        }
    }
}

/// The light over a slot whose item was repaired, as a child of the slot
/// `[F OpenVSRO, e404152d5: CIFSlotWithHelp::StartFlash1]`. It goes out by itself.
#[derive(Component)]
pub struct RepairFlash(Timer);

const REPAIRED: Flipbook = Flipbook {
    frame_count: 20,
    cols: 8,
    rows: 4,
    frame_ms: 50.0,
    sheet: (256.0, 128.0),
};

pub fn repair_flash(asset_server: &AssetServer) -> impl Bundle {
    let all = REPAIRED.frame_count as f32 * REPAIRED.frame_ms / 1000.0;
    let art = asset_server.load("media://icon/icon_mall_repair.ddj");
    let around = (-20.0, -20.0, 72.0, 72.0);
    (
        RepairFlash(Timer::from_seconds(all, TimerMode::Once)),
        art_piece(art, NodeImageMode::Stretch, around, hud_scale()),
    )
}

fn run_repair_flashes(
    time: Res<Time>,
    mut flashes: Query<(Entity, &mut RepairFlash, &mut ImageNode)>,
    mut commands: Commands,
) {
    for (entity, mut flash, mut image) in &mut flashes {
        image.rect = Some(REPAIRED.rect_at(flash.0.elapsed_secs()));
        if flash.0.tick(time.delta()).is_finished() {
            commands.entity(entity).despawn();
        }
    }
}

pub struct SlotPlugin;

impl Plugin for SlotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                write_stack_counts,
                (draw_slot_marks, blink).chain(),
                run_repair_flashes,
            )
                .before(UiSystems::Prepare),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::{itemdata::ItemData, test_row};
    use crate::plugins::hud::store::ui::testing::stack;

    /// Item 7 lies in stacks of up to 50, item 8 alone.
    #[test]
    fn what_lies_in_stacks_has_its_number() {
        let row = |most: &str| {
            let mut fields = vec![String::from("0"); 161];
            fields[57] = String::from(most);
            test_row(fields)
        };
        let items = ItemData([(7, row("50")), (8, row("1"))].into());
        let items = ClientItemData::from_data(items);
        let number = |item: Option<InventoryItem>| StackCount::of(item.as_ref(), &items).0;
        assert_eq!(number(Some(stack(7, 12))), Some(12));
        assert_eq!(number(Some(stack(7, 1))), Some(1));
        assert_eq!(number(Some(stack(8, 1))), None);
        assert_eq!(number(None), None);
    }

    /// Item 7 is a coin in stacks of up to 50, item 8 a key that lies alone, item 9 has no picture.
    #[test]
    fn a_cell_shows_the_picture_of_its_item_and_the_pieces_where_they_lie_together() {
        let row = |icon: &str, most: &str| {
            let mut fields = vec![String::from("0"); 161];
            fields[54] = String::from(icon);
            fields[57] = String::from(most);
            test_row(fields)
        };
        let items = ClientItemData::from_data(ItemData(
            [
                (7, row("item\\etc\\coin.ddj", "50")),
                (8, row("item\\etc\\key.ddj", "1")),
                (9, row("0", "1")),
            ]
            .into(),
        ));
        let shown = |ref_id, pieces| ShownItem::of(&stack(ref_id, pieces), &items);
        let at = |icon: &str, count| {
            Some(ShownItem {
                icon: icon.into(),
                count,
            })
        };
        assert_eq!(shown(7, 12), at("media://icon/item/etc/coin.ddj", Some(12)));
        assert_eq!(shown(8, 1), at("media://icon/item/etc/key.ddj", None));
        // no picture in the table, or no row at all
        assert_eq!(shown(9, 1), None);
        assert_eq!(shown(99, 1), None);
    }

    #[test]
    fn a_number_starts_the_further_left_the_longer_it_is() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), SlotPlugin))
            .init_asset::<Image>();
        let slot = app.world_mut().spawn(StackCount(Some(120))).id();
        let mut written = |pieces| {
            let mut corner = app.world_mut().entity_mut(slot);
            corner.insert(StackCount(pieces));
            app.update();
            let world = app.world();
            let digits = world.get::<Children>(slot).into_iter().flatten();
            let digit = |digit: &Entity| {
                let art = world
                    .get::<ImageNode>(*digit)
                    .unwrap()
                    .image
                    .path()
                    .unwrap();
                let left = world.get::<Node>(*digit).unwrap().left;
                let art = art.path().file_stem().unwrap().to_string_lossy();
                (art.into_owned(), left)
            };
            digits.map(digit).collect::<Vec<_>>()
        };
        let at = |digit: &str, left: f32| {
            let art = format!("item_number_{digit}");
            // on whole pixels, as every picture
            (art, Val::Px((left * hud_scale()).round()))
        };
        assert_eq!(
            written(Some(120)),
            [at("1", 0.0), at("2", 5.0), at("0", 10.0)]
        );
        assert_eq!(written(Some(7)), [at("7", 2.0)]);
        assert!(written(None).is_empty());
    }
}
