//! The costumes of the avatar view: which cell shows which, putting one on and taking it off
//! (0x7034 ops 36 and 35).
//!
//! Idea: an avatar slot of the wire says nothing of what lies in it. The original's client
//! names the first free one, but has a cell of the window for each kind of costume
//! [F OpenVSRO, e404152d5]. So a cell here shows the costume of its kind ([`worn`]),
//! whatever slot that lies in.
//!
//! A right-click on a costume in the bag puts it on, as in the original, and one on its cell
//! takes it off. A costume that is carried and dropped on any of the cells is put on too,
//! which is ours. Nothing changes here before the server's answer (0xB034,
//! [`Inventory::apply_avatar_move`]).

use bevy::prelude::*;

use packets::agent::character_data::InventoryItem;
use packets::agent::inventory::{CostumeOffRequest, CostumeOnRequest};
use packets::agent::prelude::InventoryOperationRequest;

use crate::net::out::NetOut;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::split::first_free_bag_slot;
use crate::plugins::hud::inventory::ui::{AvatarSlotCell, DragGhost};
use crate::plugins::hud::inventory::use_on_item::{refuse_armed_click, PendingItemUse};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::inventory::{Inventory, AVATAR_SLOT_COUNT};
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, Tables};

/// What a costume is. Nobody wears two of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostumeKind {
    Hat,
    Dress,
    /// Wings and the like, which hang on a dress.
    Attachment,
    Flag,
    DevilSpirit,
}

impl CostumeKind {
    pub fn of(type_ids: Option<(u32, u32, u32, u32)>) -> Option<Self> {
        match type_ids? {
            (3, 1, 13, 1) => Some(Self::Hat),
            (3, 1, 13, 2) => Some(Self::Dress),
            (3, 1, 13, 3) => Some(Self::Attachment),
            (3, 1, 13, 4) => Some(Self::Flag),
            (3, 1, 14, 1) => Some(Self::DevilSpirit),
            _ => None,
        }
    }

    /// What the item `ref_id` is.
    fn of_item(ref_id: u32, item_data: &ClientItemData) -> Option<Self> {
        Self::of(item_data.get(&(ref_id as i32))?.type_ids())
    }
}

/// The costume of this `kind` that the character wears.
pub fn worn<'a>(
    inventory: &'a Inventory,
    item_data: &ClientItemData,
    kind: CostumeKind,
) -> Option<&'a InventoryItem> {
    let mut costumes = inventory.avatar_slots.iter().flatten();
    costumes.find(|item| CostumeKind::of_item(item.ref_id, item_data) == Some(kind))
}

/// Asks to put on what lies in slot `source` of the bag. A devil's spirit has the last avatar
/// slot, anything else the first free one [F OpenVSRO, e404152d5].
pub fn put_on(
    source: u8,
    kind: Option<CostumeKind>,
    inventory: &Inventory,
) -> InventoryOperationRequest {
    let is_free = |slot: &u8| inventory.get_avatar(*slot).is_none();
    let target = match kind {
        Some(CostumeKind::DevilSpirit) => AVATAR_SLOT_COUNT - 1,
        _ => (0..AVATAR_SLOT_COUNT).find(is_free).unwrap_or(0),
    };
    InventoryOperationRequest::InventoryToAvatar(CostumeOnRequest { source, target })
}

/// What a press on a cell comes to.
#[derive(Debug, PartialEq)]
enum AvatarClick {
    Ask(InventoryOperationRequest),
    /// As on any other slot, a right-click puts back what is carried.
    CancelCarry,
    Nothing,
}

/// `worn` is the avatar slot of what the cell shows, `carried` the bag slot of what is on
/// the cursor and the kind of costume that is.
fn avatar_click(
    primary: bool,
    worn: Option<u8>,
    carried: Option<(u8, Option<CostumeKind>)>,
    inventory: &Inventory,
) -> AvatarClick {
    match (primary, carried, worn) {
        (true, Some((bag, kind)), _) => AvatarClick::Ask(put_on(bag, kind, inventory)),
        (false, Some(_), _) => AvatarClick::CancelCarry,
        (false, None, Some(source)) => {
            let off = |target| {
                let request = CostumeOffRequest { source, target };
                AvatarClick::Ask(InventoryOperationRequest::AvatarToInventory(request))
            };
            first_free_bag_slot(inventory).map_or(AvatarClick::Nothing, off)
        }
        _ => AvatarClick::Nothing,
    }
}

/// The tooltip shows the costume under the pointer (`super::tooltip`).
pub fn on_avatar_over(
    over: On<PointerOver>,
    cells: Query<&AvatarSlotCell>,
    mut state: ResMut<InventoryState>,
) {
    if let Ok(cell) = cells.get(over.entity) {
        state.hovered_costume = Some(cell.kind);
    }
}

pub fn on_avatar_out(
    out: On<PointerOut>,
    cells: Query<&AvatarSlotCell>,
    mut state: ResMut<InventoryState>,
) {
    let left = cells.get(out.entity).ok().map(|cell| cell.kind);
    if state.hovered_costume == left {
        state.hovered_costume = None;
    }
}

/// Press on one of the five avatar cells.
#[allow(clippy::too_many_arguments)]
pub fn on_avatar_press(
    mut press: On<PointerPress>,
    cells: Query<&AvatarSlotCell>,
    mut state: ResMut<InventoryState>,
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    out: NetOut,
    ghosts: Query<Entity, With<DragGhost>>,
    mut armed: ResMut<PendingItemUse>,
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    press.propagate(false);
    let (Ok(cell), Ok(inventory)) = (cells.get(press.entity), inventories.single()) else {
        return;
    };
    let item_data = &tables.item_data;
    let costume = worn(inventory, item_data, cell.kind);
    let primary = press.button == PointerButton::Primary;
    if primary && refuse_armed_click(costume, &mut armed, &tables, &mut log) {
        return;
    }
    let carried = state.drag.map(|slot| {
        let item = inventory.get(slot);
        let kind = item.and_then(|item| CostumeKind::of_item(item.ref_id, item_data));
        (slot, kind)
    });
    let shown = costume.map(|item| item.slot);
    let action = avatar_click(primary, shown, carried, inventory);
    if action == AvatarClick::Nothing {
        return;
    }
    state.drag = None;
    for ghost in ghosts.iter() {
        commands.entity(ghost).despawn();
    }
    if let AvatarClick::Ask(request) = action {
        out.send(request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packets::agent::character_data::{ItemTypeData, RentInfo};

    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::net::inventory::BAG_FIRST_SLOT as BAG;

    fn item(slot: u8, ref_id: u32) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::Unknown,
        }
    }

    /// Something lies in these slots of the bag, which has four, and of the avatar.
    fn inventory(bag: &[u8], avatar: &[u8]) -> Inventory {
        let filled = |size: u8, taken: &[u8]| {
            let slots = (0..size).map(|slot| taken.contains(&slot).then(|| item(slot, 7)));
            slots.collect()
        };
        Inventory {
            slots: filled(BAG + 4, bag),
            avatar_slots: filled(AVATAR_SLOT_COUNT, avatar),
            gold: 0,
        }
    }

    /// Whatever cell is pressed: the first free avatar slot, and for a devil's spirit the
    /// last one. A right-click puts it back.
    #[test]
    fn what_is_carried_is_put_on_in_the_first_free_slot() {
        let inventory = inventory(&[BAG], &[0, 2]);
        let press = |primary, shown, kind| {
            let carried = Some((BAG, Some(kind)));
            avatar_click(primary, shown, carried, &inventory)
        };
        let on = |target| {
            let request = CostumeOnRequest {
                source: BAG,
                target,
            };
            AvatarClick::Ask(InventoryOperationRequest::InventoryToAvatar(request))
        };
        assert_eq!(press(true, None, CostumeKind::Hat), on(1));
        assert_eq!(press(true, Some(2), CostumeKind::Hat), on(1));
        assert_eq!(press(true, None, CostumeKind::DevilSpirit), on(4));
        let put_back = press(false, Some(0), CostumeKind::Hat);
        assert_eq!(put_back, AvatarClick::CancelCarry);
    }

    #[test]
    fn a_right_click_takes_off_what_the_cell_shows() {
        let with_room = inventory(&[BAG, BAG + 1], &[0]);
        let full = inventory(&[BAG, BAG + 1, BAG + 2, BAG + 3], &[0]);
        let request = CostumeOffRequest {
            source: 0,
            target: BAG + 2,
        };
        let off = AvatarClick::Ask(InventoryOperationRequest::AvatarToInventory(request));
        assert_eq!(avatar_click(false, Some(0), None, &with_room), off);
        for (primary, shown, inventory) in [
            (false, None, &with_room),
            (true, Some(0), &with_room),
            (false, Some(0), &full),
        ] {
            let click = avatar_click(primary, shown, None, inventory);
            assert_eq!(click, AvatarClick::Nothing);
        }
    }

    /// The captured character wore a flag, 3-1-13-4, in avatar slot 0 (vSRO, 0x3013). It is
    /// shown in the cell of the flags and not in that of the hats.
    #[test]
    fn a_cell_shows_its_kind_and_not_its_slot() {
        let mut fields = vec![String::from("0"); 161];
        for (column, value) in [(9, 3), (10, 1), (11, 13), (12, 4)] {
            fields[column] = value.to_string();
        }
        let item_data = ClientItemData::from_data(ItemData([(7, test_row(fields))].into()));
        let inventory = inventory(&[], &[0]);
        let shown = |kind| worn(&inventory, &item_data, kind).map(|item| item.slot);
        assert_eq!(shown(CostumeKind::Flag), Some(0));
        assert_eq!(shown(CostumeKind::Hat), None);
    }
}
