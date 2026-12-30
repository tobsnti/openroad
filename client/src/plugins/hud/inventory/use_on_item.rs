//! Using one inventory item **on another** — the arm → click → confirm flow.
//!
//! Idea: a few item classes do not act on the user or on a world entity but on
//! a second *inventory item*, and their `0x704C` body carries that item's slot
//! (`ItemUseRequest::WithSlot`). A dead pet has no entity to click, so "revive
//! the pet" means "use the Grass of life on the pet's summon scroll". The rent of
//! a grab pet gets longer the same way, and a growth pet gets its potion of growth so.
//!
//! Vanilla's interaction for this is a cursor mode — right-click the item, the
//! cursor changes, the next click picks the target. This repo already has that
//! shape working once, in `hud::store`'s `RepairMode`, whose own comment admits
//! it is "vanilla's hammer-cursor mode, minus the cursor art for now". This
//! module is the same pattern with the cursor half added, and the two live
//! side by side in `on_slot_press`.
//!
//! Everything here is arranged so that a mis-click cannot reach the wire: each of
//! these items takes only the scroll of a pet it is for, and the confirm is a second
//! gate.

use bevy::prelude::*;

use packets::agent::character_data::{InventoryItem, ItemTypeData, COS_STATE_DEAD};
use packets::agent::pet::CosKind;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::features::devil_spirit::{is_spirit, MORE_TIME};
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::text_px;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::cast::UseItemRequest;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// An item is armed and waiting for its target slot.
///
/// Deliberately not folded into `InventoryState`: this outlives a single
/// window interaction (the cursor stays armed until the player clicks or
/// cancels) and the cursor plugin reads it, so it is its own resource.
#[derive(Resource, Default)]
pub struct PendingItemUse(pub Option<ArmedItem>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmedItem {
    /// Where the item being *used* lives.
    pub source_slot: u8,
    pub ref_id: u32,
}

impl PendingItemUse {
    pub fn is_armed(&self) -> bool {
        self.0.is_some()
    }
}

/// A target has been picked and the player is being asked to confirm.
#[derive(Resource, Default)]
pub struct UseOnItemConfirm {
    pub prompt: Option<UseOnItemPrompt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UseOnItemPrompt {
    pub armed: ArmedItem,
    /// The slot the item will be used on.
    pub target_slot: u8,
    pub message: String,
}

// Why a target is refused, as a row of textuisystem and its English text.
const WRONG_OBJECT: (&str, &str) = (
    "UIIT_MSG_COSPETERR_CANT_USE_WRONGOBJECT",
    "The item cannot be used on wrong object.",
);
const NOT_NOW: (&str, &str) = (
    "UIIT_MSG_COSPETERR_CANT_USEITEM",
    "The item cannot be used at the moment.",
);
const NOT_WHILE_WORN: (&str, &str) = (
    "UIIT_MSG_NASRUN_WEAR_EXTENSION_ITEM_NOT_USE",
    "You cannot use this while you are wearing it.",
);

/// Why the armed item is not for what lies in `target_slot`, if it is not: one is for a devil's
/// spirit, and each of the others for the summon scroll of a pet of its kind
/// [F OpenVSRO, e404152d5: CGInterface::SendUseItemPacket].
fn refusal(
    armed: &ArmedItem,
    target_slot: u8,
    inventory: &Inventory,
    tables: &Tables,
) -> Option<(&'static str, &'static str)> {
    let target = inventory.get(target_slot);
    let row = tables.item_data.get(&(armed.ref_id as i32));
    if row.and_then(|row| row.type_ids()) == Some(MORE_TIME) {
        let is_for_it = target.is_some_and(|item| is_spirit(item.ref_id, tables));
        return (!is_for_it).then_some(WRONG_OBJECT);
    }
    let Some(ItemTypeData::CosPet {
        state, cos_ref_id, ..
    }) = target.map(|item| &item.data)
    else {
        return Some(WRONG_OBJECT);
    };
    let pet = cos_ref_id.and_then(|id| tables.character_data.get(&(id as i32)));
    let pet = pet.and_then(|row| row.cos_kind());
    // Which pets what works for a time is for: bit 1 growth pets, bit 2 grab pets.
    let takes = |bit| {
        let kinds = row.and_then(|row| row.param(6));
        kinds.is_some_and(|kinds| kinds & bit != 0)
    };
    let is_for_it = match (row.and_then(|row| row.type_ids()), pet) {
        // Grass of life.
        (Some((3, 3, 1, 6)), Some(CosKind::GrowthPet)) => {
            return (*state != COS_STATE_DEAD).then_some(NOT_NOW);
        }
        // What makes the rent longer.
        (Some((3, 3, 13, 12)), Some(CosKind::GrabPet)) => true,
        (Some((3, 3, 13, 15)), Some(CosKind::GrowthPet)) => takes(1),
        (Some((3, 3, 13, 15)), Some(CosKind::GrabPet)) => takes(2),
        // The scroll has called no pet yet, which the server refuses.
        (Some((3, 3, 13, 15)), None) => true,
        // The other `needs_target_slot` classes (reinforce, …) are not built yet.
        _ => false,
    };
    (!is_for_it).then_some(WRONG_OBJECT)
}

/// Consume a click on `target_slot` while an item is armed.
///
/// Returns `true` when the click was consumed — the caller must then not treat
/// it as the start of a drag. Always disarms: an armed cursor that survives a
/// bad click is worse than one that makes you right-click again.
pub fn take_armed_click(
    target_slot: u8,
    pending: &mut PendingItemUse,
    confirm: &mut UseOnItemConfirm,
    inventories: &Query<&Inventory, With<Player>>,
    tables: &Tables,
    log: &mut SystemMessageLog,
) -> bool {
    let Some(armed) = pending.0.take() else {
        return false;
    };
    let Ok(inventory) = inventories.single() else {
        return true;
    };
    let name_of = |slot: u8| -> String {
        inventory
            .get(slot)
            .and_then(|item| tables.item_data.get(&(item.ref_id as i32)))
            .and_then(|row| row.name_key())
            .and_then(|key| tables.text_names.name(key))
            .unwrap_or("that item")
            .to_string()
    };
    if let Some((key, english)) = refusal(&armed, target_slot, inventory, tables) {
        log.tell(tables.ui_strings.get_or(key, english));
        return true;
    }
    confirm.prompt = Some(UseOnItemPrompt {
        armed,
        target_slot,
        message: format!(
            "Use {} on {}?",
            name_of(armed.source_slot),
            name_of(target_slot)
        ),
    });
    true
}

/// The same for a click on a slot of the avatar, on which lies `worn`: nothing is used on that.
pub fn refuse_armed_click(
    worn: Option<&InventoryItem>,
    pending: &mut PendingItemUse,
    tables: &Tables,
    log: &mut SystemMessageLog,
) -> bool {
    let Some(armed) = pending.0.take() else {
        return false;
    };
    let row = tables.item_data.get(&(armed.ref_id as i32));
    let gives_time = row.and_then(|row| row.type_ids()) == Some(MORE_TIME);
    let on_spirit = worn.is_some_and(|item| is_spirit(item.ref_id, tables));
    let (key, english) = if gives_time && on_spirit {
        NOT_WHILE_WORN
    } else {
        WRONG_OBJECT
    };
    log.tell(tables.ui_strings.get_or(key, english));
    true
}

/// Root of the confirmation modal, so a prompt change can tear it down.
#[derive(Component)]
pub struct UseOnItemConfirmRoot;

#[derive(Component, Clone, Copy)]
enum UseOnItemButton {
    Ok,
    Cancel,
}

/// Rebuild the confirmation on prompt changes — the same scrim + panel chrome
/// the repair confirm uses (`hud::store::ui::sync_repair_confirm`), so the two
/// modals do not drift apart visually.
pub fn sync_use_on_item_confirm(
    confirm: Res<UseOnItemConfirm>,
    existing: Query<Entity, With<UseOnItemConfirmRoot>>,
    tables: Res<Tables>,
    fonts: Res<crate::assets::FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    if !confirm.is_changed() {
        return;
    }
    for entity in existing.iter() {
        commands.entity(entity).despawn();
    }
    let Some(prompt) = &confirm.prompt else {
        return;
    };
    let Ok(camera) = cam_query.single() else {
        return;
    };
    let s = crate::plugins::hud::scale::hud_scale();
    let text_font = |size: f32| TextFont {
        font: fonts.two.clone().into(),
        font_size: bevy::text::FontSize::Px(text_px(size, s)),
        ..default()
    };
    let button_style = crate::plugins::ui_v2::style::ImageButtonStyle {
        normal: asset_server.load("media://interface/ifcommon/com_button.ddj"),
        hover: asset_server.load("media://interface/ifcommon/com_button_focus.ddj"),
        press: asset_server.load("media://interface/ifcommon/com_button_press.ddj"),
        ..Default::default()
    };
    commands
        .spawn((
            UseOnItemConfirmRoot,
            Name::from("Use-on-item Confirm"),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            layer::QUESTION,
            bevy::ui::UiTargetCamera(camera),
        ))
        .with_children(|scrim| {
            scrim
                .spawn((
                    Node {
                        width: Val::Px(240.0 * s),
                        height: Val::Px(96.0 * s),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.09, 0.08, 0.06)),
                    Outline {
                        width: Val::Px(1.0),
                        color: Color::srgb(0.55, 0.45, 0.25),
                        ..default()
                    },
                ))
                .with_children(|panel| {
                    panel.spawn((
                        Text::new(prompt.message.clone()),
                        text_font(font_index_px(0)),
                        TextColor(Color::srgb(1.0, 0.85, 0.32)),
                        TextLayout::justify(Justify::Center),
                        crate::plugins::hud::game_window::abs_node((10.0, 12.0, 220.0, 34.0), s),
                        Pickable::IGNORE,
                    ));
                    for (button, key, fallback, x) in [
                        (UseOnItemButton::Ok, "UIIT_CTL_CONFIRM", "Confirm", 35.0),
                        (UseOnItemButton::Cancel, "UIIT_CTL_CANCEL", "Cancel", 125.0),
                    ] {
                        panel
                            .spawn((
                                button,
                                bevy::ui_widgets::Button,
                                bevy::picking::hover::Hovered::default(),
                                crate::plugins::hud::game_window::abs_node(
                                    (x, 54.0, 80.0, 24.0),
                                    s,
                                ),
                                ImageNode {
                                    image: button_style.normal.clone(),
                                    image_mode: NodeImageMode::Stretch,
                                    ..default()
                                },
                                button_style.clone(),
                            ))
                            .observe(on_use_on_item_button)
                            .with_children(|b| {
                                b.spawn((
                                    Text::new(ui_strings.get_or(key, fallback).to_string()),
                                    text_font(font_index_px(0)),
                                    TextColor(Color::WHITE),
                                    TextLayout::justify(Justify::Center),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        top: Val::Px(5.0 * s),
                                        width: Val::Percent(100.0),
                                        ..default()
                                    },
                                    Pickable::IGNORE,
                                ));
                            });
                    }
                });
        });
}

/// Confirm sends the 0x704C `WithSlot` body; Cancel just closes.
///
/// This is the only place the `[U]` tail reaches the wire, which is why the
/// target was already validated when the prompt was built — by the time the
/// player sees this box, the only remaining question is whether they meant it.
fn on_use_on_item_button(
    activate: On<bevy::ui_widgets::Activate>,
    buttons: Query<&UseOnItemButton>,
    mut confirm: ResMut<UseOnItemConfirm>,
    mut uses: MessageWriter<UseItemRequest>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(prompt) = confirm.prompt.take() else {
        return;
    };
    if matches!(button, UseOnItemButton::Cancel) {
        return;
    }
    uses.write(UseItemRequest {
        ref_id: prompt.armed.ref_id,
        slot: Some(prompt.armed.source_slot),
        target_slot: Some(prompt.target_slot),
    });
}

/// Cancel an armed item (Escape, or closing the window).
///
/// Claims the press when it actually cancelled something, so the same Escape
/// does not also close a window and open the Esc menu behind it — see
/// [`EscConsumed`](crate::plugins::hud::focus::EscConsumed).
pub fn cancel_armed_item(
    keys: crate::plugins::hud::focus::FocusKeys,
    mut pending: ResMut<PendingItemUse>,
    mut confirm: ResMut<UseOnItemConfirm>,
    mut consumed: ResMut<crate::plugins::hud::focus::EscConsumed>,
) {
    if !keys.esc() {
        return;
    }
    // Nothing armed and no prompt open: this press is not ours.
    if pending.0.is_none() && confirm.prompt.is_none() {
        return;
    }
    if !consumed.claim() {
        return;
    }
    pending.0 = None;
    confirm.prompt = None;
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCharacterData, ClientItemData};
    use packets::agent::character_data::{
        InventoryItem, RentInfo, COS_STATE_NEVER_SUMMONED, COS_STATE_SUMMONED,
    };
    use sro_textdata::characterdata::CharacterData;

    const GRASS: u32 = 7552;
    /// ITEM_COS_P_EXTENSION.
    const EXTENSION: u32 = 8985;
    /// ITEM_MALL_PET_GROWTH_POTION.
    const GROWTH_POTION: u32 = 22712;
    /// ITEM_MALL_NASRUN_EXTENSION.
    const LONGER_AWAKE: u32 = 24415;
    const SPIRIT: u32 = 24406;
    const WOLF: u32 = 6106;
    const PIG: u32 = 2137;

    /// A row of `columns` fields with its type ids from field 9 on.
    fn fields(columns: usize, type_ids: [&str; 4]) -> Vec<String> {
        let mut fields = vec![String::from("0"); columns];
        fields[9..13].clone_from_slice(&type_ids.map(String::from));
        fields
    }

    fn tables() -> Tables {
        let mut potion = fields(161, ["3", "3", "13", "15"]);
        potion[128] = String::from("1"); // Param6: for growth pets
        let items = [
            (GRASS, fields(161, ["3", "3", "1", "6"])),
            (EXTENSION, fields(161, ["3", "3", "13", "12"])),
            (GROWTH_POTION, potion),
            (LONGER_AWAKE, fields(161, ["3", "3", "13", "16"])),
            (SPIRIT, fields(161, ["3", "1", "14", "1"])),
        ];
        let items = items.map(|(id, row)| (id as i32, test_row(row)));
        let pets = [(WOLF, "3"), (PIG, "4")];
        let pets = pets.map(|(id, kind)| (id as i32, test_row(fields(105, ["1", "2", "3", kind]))));
        Tables {
            item_data: ClientItemData::from_data(ItemData(items.into())),
            character_data: ClientCharacterData::from_table(CharacterData(pets.into())),
            ..default()
        }
    }

    /// Each item is for the scroll of a pet of its kind, and grass of life only wakes one that
    /// is dead. What is on no pet yet, the server refuses.
    #[test]
    fn each_item_takes_the_scroll_of_its_pets() {
        let tables = tables();
        let refused = |ref_id, target: Option<(Option<u32>, u8)>| {
            let mut inventory = Inventory {
                slots: vec![None; 45],
                ..default()
            };
            inventory.slots[14] = target.map(|(cos_ref_id, state)| InventoryItem {
                slot: 14,
                rent: RentInfo::default(),
                ref_id: 100,
                data: ItemTypeData::CosPet {
                    state,
                    cos_ref_id,
                    name: None,
                    rent_seconds: None,
                    extras: None,
                },
            });
            let armed = ArmedItem {
                source_slot: 13,
                ref_id,
            };
            refusal(&armed, 14, &inventory, &tables)
        };
        let wolf = Some((Some(WOLF), COS_STATE_SUMMONED));
        let dead_wolf = Some((Some(WOLF), COS_STATE_DEAD));
        let pig = Some((Some(PIG), COS_STATE_SUMMONED));
        let unused = Some((None, COS_STATE_NEVER_SUMMONED));

        assert_eq!(refused(GRASS, dead_wolf), None);
        assert_eq!(refused(GRASS, wolf), Some(NOT_NOW));
        assert_eq!(refused(GRASS, pig), Some(WRONG_OBJECT));
        assert_eq!(refused(EXTENSION, pig), None);
        assert_eq!(refused(EXTENSION, wolf), Some(WRONG_OBJECT));
        assert_eq!(refused(GROWTH_POTION, wolf), None);
        assert_eq!(refused(GROWTH_POTION, unused), None);
        assert_eq!(refused(GROWTH_POTION, pig), Some(WRONG_OBJECT));
        assert_eq!(refused(GROWTH_POTION, None), Some(WRONG_OBJECT));
        assert_eq!(refused(LONGER_AWAKE, wolf), Some(WRONG_OBJECT));
    }

    /// What makes the time of a devil's spirit longer is for one in the bag.
    #[test]
    fn a_spirit_gets_more_time_in_the_bag_only() {
        let tables = tables();
        let lying = |ref_id| InventoryItem {
            slot: 14,
            rent: RentInfo::default(),
            ref_id,
            data: ItemTypeData::Unknown,
        };
        let armed = |ref_id| ArmedItem {
            source_slot: 13,
            ref_id,
        };
        let mut inventory = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        inventory.slots[14] = Some(lying(SPIRIT));
        let in_bag = |ref_id| refusal(&armed(ref_id), 14, &inventory, &tables);
        assert_eq!(in_bag(LONGER_AWAKE), None);
        assert_eq!(in_bag(EXTENSION), Some(WRONG_OBJECT));

        for (ref_id, worn, (_, says)) in [
            (LONGER_AWAKE, Some(SPIRIT), NOT_WHILE_WORN),
            (LONGER_AWAKE, None, WRONG_OBJECT),
            (EXTENSION, Some(SPIRIT), WRONG_OBJECT),
        ] {
            let mut pending = PendingItemUse(Some(armed(ref_id)));
            let mut log = SystemMessageLog::default();
            let worn = worn.map(lying);
            let mut click = || refuse_armed_click(worn.as_ref(), &mut pending, &tables, &mut log);
            assert!(click());
            assert!(!click(), "nothing is armed any more");
            let said = log.iter().map(|line| line.text.as_str());
            assert_eq!(said.collect::<Vec<_>>(), [says]);
        }
    }
}
