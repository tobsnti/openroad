//! What lies on a slot `[F OpenVSRO, e404152d5: CIFInventory::CreateSlot]`.

use bevy::prelude::*;
use bevy::ui::UiSystems;

use packets::agent::character_data::InventoryItem;

use crate::assets::textdata::itemdata::ItemDataRow;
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

pub struct SlotPlugin;

impl Plugin for SlotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, write_stack_counts.before(UiSystems::Prepare));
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
