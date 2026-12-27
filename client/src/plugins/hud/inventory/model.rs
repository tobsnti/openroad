//! Inventory window state and its data feeds.
//!
//! Idea: the inventory itself lives as an [`Inventory`] component on the
//! player entity (one `Option<InventoryItem>` per wire slot), inserted by the
//! game scene when CHARACTER_DATA (0x3013) resolves. The systems here keep it
//! live — gold points updates (0x304E) and server-confirmed inventory moves
//! (0xB034) mutate the component (never optimistically, so the UI cannot
//! drift from the authoritative inventory) — and hold the pure window state
//! (open, page, hover, drag). Equip/unequip pushes (0x3038/0x3039) drive the
//! 3d model attachment only; slot bookkeeping always comes from the 0xB034
//! move that caused them.

use bevy::prelude::*;

use packets::agent::job::Job;
use packets::agent::prelude::{
    CharacterPointsUpdate, EntityEquip, EntityUnequip, InventoryCapacityUpdate,
    InventoryItemDurabilityUpdate, InventoryItemUpdate, InventoryOperationResponse,
    InventoryOperationResult, ItemUseResponse, CAPACITY_BAG_INVENTORY,
};

use crate::assets::bmt::sheen::ShineColor;
use crate::assets::bsr::resource::SroResource;
use crate::commands::outfit::Worn;
use crate::commands::SkeletonBinding;
use crate::plugins::dynamic_resource_loader::{
    AttachmentRareAura, AttachmentShine, PendingItemAttachment, PendingRareAura,
    PendingWeaponShine, PreferredAnimationGroup,
};
use crate::plugins::error_text::Refusal;
use crate::plugins::foes::WornSuit;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::inventory::avatar::CostumeKind;
use crate::plugins::hud::system_message::lines;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::entities::{NetworkId, RemoteEntity};
use crate::plugins::net::inventory::{came_in, Inventory, AMMO_SLOT};
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_INVENTORY;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::{item_name, Tables};
use crate::util::commands_ext::CommandsExt;

#[derive(Resource, Default)]
pub struct InventoryState {
    pub open: bool,
    /// 0-based bag page shown in the grid.
    pub active_page: u8,
    /// Wire slot currently hovered (tooltip anchor), equipment or bag.
    pub hovered_slot: Option<u8>,
    /// The cell of the avatar view that is hovered.
    pub hovered_costume: Option<CostumeKind>,
    /// Wire slot an in-progress drag started from (ghost icon in ui.rs).
    pub drag: Option<u8>,
    /// Equipment panel shows the avatar slots instead of the gear slots
    /// (vanilla's GDR_EQ_BTN_CHANGE_AVATAR/EQUIP_SLOT toggle).
    pub avatar_view: bool,
}

/// The `KeyInventory` shortcut toggles the window — unless the chat input is
/// capturing keystrokes. Rebindable via the Key Map tab; `I` by default.
pub fn toggle_inventory(
    keys: Res<ButtonInput<KeyCode>>,
    chat: Res<ChatState>,
    options: Res<GameOptions>,
    mut state: ResMut<InventoryState>,
) {
    let Some(key) = options.key_for(KEY_INVENTORY) else {
        return;
    };
    if keys.just_pressed(key) && !chat.input_open {
        state.open = !state.open;
    }
}

/// Apply the server's inventory delta pushes (0x3052 durability, 0x3040
/// slot update, 0x3092 bag capacity).
///
/// These are the server-initiated half of inventory bookkeeping: until now the
/// [`Inventory`] only ever moved on a 0xB034 ack, so wear, consumption, pet
/// state changes and bag purchases were dropped on the floor. Change detection
/// on the component drives the window/tooltip refresh, so applying them here is
/// all the UI needs.
///
/// Unknown `0x3040` update types are logged and skipped, matching the original
/// parser's `default`-less switch — the wire decode already tolerates them.
pub fn on_inventory_deltas(
    mut durability: MessageReader<InventoryItemDurabilityUpdate>,
    mut items: MessageReader<InventoryItemUpdate>,
    mut capacity: MessageReader<InventoryCapacityUpdate>,
    mut inventories: Query<&mut Inventory, With<Player>>,
) {
    let Ok(mut inventory) = inventories.single_mut() else {
        return;
    };
    for msg in durability.read() {
        debug!(
            "inventory: slot {} durability -> {}",
            msg.slot, msg.durability
        );
        inventory.set_durability(msg.slot, msg.durability);
    }
    for msg in items.read() {
        // Every block the mask announced is applied, not just the first one
        // that matches: the byte is a bitmask, so one push can carry quantity
        // *and* durability *and* a COS state (see `InventoryItemUpdate`).
        if let Some(quantity) = msg.quantity {
            debug!("inventory: slot {} quantity -> {}", msg.slot, quantity);
            inventory.set_stack_count(msg.slot, quantity);
        }
        if let Some(durability) = msg.durability {
            debug!("inventory: slot {} durability -> {}", msg.slot, durability);
            inventory.set_durability(msg.slot, durability);
        }
        if let Some(state) = msg.cos_state {
            debug!("inventory: slot {} cos state -> {}", msg.slot, state);
            inventory.set_cos_state(msg.slot, state);
        }
        if let Some(seconds) = msg.duration_seconds {
            debug!("inventory: slot {} rented for {} s", msg.slot, seconds);
            inventory.set_rent(msg.slot, seconds);
        }
        // The blocks the wire decodes but this component has nowhere to put:
        // `plus`, `variance`, `magic_options` and the u32 behind bit 0x01,
        // whose semantics are [U]. `warn!`, not `debug!`:
        // these are the bits no capture has shown us a use for, and ammunition
        // consumption is still suspected to ride one of them.
        let unapplied = msg.mask
            & !(InventoryItemUpdate::QUANTITY
                | InventoryItemUpdate::DURABILITY
                | InventoryItemUpdate::COS_STATE
                | InventoryItemUpdate::DURATION);
        if unapplied != 0 {
            warn!(
                "inventory: 0x3040 slot {} carries unapplied blocks {:#04x}                  (mask {:#04x})",
                msg.slot, unapplied, msg.mask
            );
        }
    }

    for msg in capacity.read() {
        if msg.bag == CAPACITY_BAG_INVENTORY {
            debug!("inventory: bag capacity -> {}", msg.new_capacity);
            inventory.set_capacity(msg.new_capacity);
        }
    }
}

/// A second goes by for the pets that are rented. The bag does not count as changed by it:
/// who shows the time asks for it again.
pub fn run_rents(mut inventories: Query<&mut Inventory, With<Player>>) {
    for mut inventory in &mut inventories {
        inventory.bypass_change_detection().run_rents(1);
    }
}

/// Predict ammunition spend: one arrow per basic bow/crossbow swing.
///
/// **`[S]`, and predicted rather than authoritative** — this server never
/// reports ammo consumption at all. Capture-verified across one session: 500
/// arrows at the 20:49 login and 402 at the 21:04 login, with no `0x3040`
/// whatsoever, no quantity in any `0xB034` move ack (the unequip ack carries
/// `0`, and the equip ack merely echoes what the client asked for), and no
/// `0x3052` naming the ammo slot. The true total arrives only in the next
/// `0x3013`, so with no prediction the count sits visibly stale for a whole
/// session — the reported defect.
///
/// A fresh `0x3013` snapshot overwrites this, which is the intended correction
/// path, and the error is bounded by one session's shooting. It can only ever
/// leave the count too HIGH: a swing we fail to observe under-counts, where
/// inventing spend would show arrows the character still has.
///
/// One arrow per damage instance, so a plain shot spends one while a 2- or
/// 3-arrow combo spends two or three — [`LocalAttackLanded`] carries the count
/// straight off the server's 0xB070.
pub fn predict_ammo_consumption(
    mut landed: MessageReader<crate::plugins::combat::LocalAttackLanded>,
    weapon: Res<crate::plugins::skills::EquippedWeapon>,
    mut inventories: Query<&mut Inventory, With<Player>>,
) {
    let Ok(mut inventory) = inventories.single_mut() else {
        landed.clear();
        return;
    };
    // Only a drawn bow or crossbow spends ammo (itemdata TID4 6 / 12); a blade
    // swings for free, which is why the count correctly never moved for one.
    if !matches!(weapon.class, Some(6) | Some(12)) {
        landed.clear();
        return;
    }
    let spent: u16 = landed.read().map(|hit| hit.0).sum();
    if spent == 0 {
        return;
    }
    let Some(item) = inventory.get(AMMO_SLOT) else {
        return;
    };
    // Only a stack is spendable. The shield shares this hole and decodes as
    // Equipment, so it must be left alone.
    let packets::agent::character_data::ItemTypeData::Expendable { stack_count, .. } = &item.data
    else {
        return;
    };
    let remaining = stack_count.saturating_sub(spent);
    debug!("inventory: predicted {spent} arrow(s) spent, {remaining} left in slot {AMMO_SLOT}");
    inventory.set_stack_count(AMMO_SLOT, remaining);
}

/// Apply 0x304E gold updates (pickups, spending, drops), and tell what came in when the server
/// asks for it.
pub fn on_gold_update(
    mut reader: MessageReader<CharacterPointsUpdate>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    let ui = &tables.ui_strings;
    for msg in reader.read() {
        if let CharacterPointsUpdate::Gold { amount, display } = msg {
            for mut inventory in inventories.iter_mut() {
                if *display != 0 && *amount > inventory.gold {
                    log.push(lines::gold_gained(*amount - inventory.gold, &ui));
                }
                if inventory.gold != *amount {
                    inventory.gold = *amount;
                }
            }
        }
    }
}

/// Apply the 0xB04C item-use ack's `remaining` to the consumed slot.
///
/// **The stack count is only on this packet.** The client used to assume the
/// decrement "rides the ack's own inventory update", i.e. a follow-up 0x3040 —
/// it does not. All 17 `0x3040` lines in the capture are COS-state pushes
/// (mask `0x40`); not one carries a quantity, and none follows an item use. So
/// a potion was consumed server-side while the bag kept showing the old count
/// until the next full 0x3013.
///
/// One HP-potion stack in slot `0x42`, straight from `packet_dump/0xb04c.log`:
///
/// ```text
/// 01 42 0600 ec08   remaining 6
/// 01 42 0500 ec08   remaining 5
/// 01 42 0400 ec08   remaining 4
/// ```
///
/// `remaining` is the server's own absolute count, so this is authoritative
/// rather than an optimistic guess. A separate reader from the two systems in
/// `hud::underbar::cast` that also watch this message — Bevy fans a message out
/// to every reader, so no ordering between them is needed, and inventory
/// mutation belongs here beside the other appliers.
pub fn on_item_consumed(
    mut reader: MessageReader<ItemUseResponse>,
    mut inventories: Query<&mut Inventory, With<Player>>,
) {
    for msg in reader.read() {
        let ItemUseResponse::Success {
            slot, remaining, ..
        } = msg
        else {
            continue;
        };
        for mut inventory in inventories.iter_mut() {
            if *remaining == 0 {
                debug!("inventory: slot {slot} emptied by use");
                inventory.take_slot(*slot);
            } else {
                debug!("inventory: slot {slot} -> {remaining} after use");
                inventory.set_stack_count(*slot, *remaining);
            }
        }
    }
}

/// Apply 0xB034: mirror a confirmed move into the player's [`Inventory`] and
/// end the drag either way (the ghost despawn keys off `drag` clearing). It also
/// tells what was picked up, and why something was refused, whichever window asked for it.
#[allow(clippy::too_many_arguments)]
pub fn on_inventory_operation_response(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
    mut state: ResMut<InventoryState>,
    mut refusals: MessageWriter<Refusal>,
    mut log: ResMut<SystemMessageLog>,
) {
    let ui = &tables.ui_strings;
    let item_data = &tables.item_data;
    let names = &tables.text_names;
    for msg in reader.read() {
        match (&msg.operation, msg.error) {
            (
                Some(InventoryOperationResult::Move {
                    source,
                    target,
                    amount,
                    chained,
                }),
                _,
            ) => {
                debug!("inventory: move {} -> {} (x{})", source, target, amount);
                for mut inventory in inventories.iter_mut() {
                    inventory.apply_move(*source, *target, *amount, &item_data);
                    // The server's own follow-up moves ride in the same body:
                    // equipping a two-handed weapon takes the shield out of
                    // slot 7, and a one-handed weapon puts it back. Ignoring
                    // these left the shield drawn in a slot the server had
                    // already emptied, and every later move of it answered
                    // `0x1809` "item gone".
                    for record in chained {
                        if record.op != 0 {
                            warn!(
                                "inventory: 0xB034 chained record has op {:#04x}, not a move — \
                                 capture for decode",
                                record.op
                            );
                            continue;
                        }
                        info!(
                            "inventory: server also moved {} -> {} (chained)",
                            record.source, record.target
                        );
                        inventory.apply_move(
                            record.source,
                            record.target,
                            record.amount,
                            &item_data,
                        );
                    }
                }
            }
            (Some(InventoryOperationResult::InventoryToAvatar { source, target, .. }), _) => {
                for mut inventory in inventories.iter_mut() {
                    inventory.apply_avatar_move(*source, *target, true);
                }
            }
            // A dress takes along what is attached to it.
            (
                Some(InventoryOperationResult::AvatarToInventory {
                    source,
                    target,
                    chained,
                    ..
                }),
                _,
            ) => {
                for mut inventory in inventories.iter_mut() {
                    inventory.apply_avatar_move(*source, *target, false);
                    for along in chained {
                        inventory.apply_avatar_move(along.source, along.target, false);
                    }
                }
            }
            // Behind a used-up stack this names a slot that 0xB04C has already
            // emptied (`on_item_consumed`).
            (
                Some(
                    InventoryOperationResult::Drop { slot }
                    | InventoryOperationResult::Removed { slot, .. },
                ),
                _,
            ) => {
                debug!("inventory: the item in slot {slot} is gone");
                for mut inventory in inventories.iter_mut() {
                    inventory.take_slot(*slot);
                }
            }
            // The gold left arrives via 0x304E right before this.
            (Some(InventoryOperationResult::DropGold { .. }), _) => {}
            (
                Some(
                    op @ (InventoryOperationResult::Pickup { .. }
                    | InventoryOperationResult::GroundToPetToInventory { .. }
                    | InventoryOperationResult::Given { .. }),
                ),
                _,
            ) => {
                if let Some(amount) = op.pickup_gold() {
                    // Gold is NOT applied here: the server sends the
                    // authoritative running total in a 0x304E right before
                    // this packet (verified 1:1 in captures), handled by
                    // `on_gold_update`. Adding `amount` on top double-counts,
                    // which reads as the pickup granting less than it should
                    // (each 0x304E then corrects the inflated value back
                    // down). Here the amount is only told.
                    debug!("inventory: picked up {} gold (total via 0x304E)", amount);
                    log.push(lines::gold_gained(amount.into(), &ui));
                } else if let Some(item) = op.pickup_item(&*item_data) {
                    debug!(
                        "inventory: picked up item ref {} into slot {}",
                        item.ref_id, item.slot
                    );
                    for mut inventory in inventories.iter_mut() {
                        let pieces = came_in(&item, inventory.get(item.slot));
                        let name = item_name(&item_data, &names, item.ref_id);
                        log.push(lines::item_gained(&name, pieces, &ui));
                        inventory.gain_item(item.clone());
                    }
                } else {
                    warn!("inventory: pickup payload not understood — capture 0xB034 for decode");
                }
            }
            // store buys/sells/buybacks are applied by
            // `hud::store::model::on_store_response`
            (
                Some(
                    InventoryOperationResult::Buy { .. }
                    | InventoryOperationResult::Sell { .. }
                    | InventoryOperationResult::BuyBack { .. },
                ),
                _,
            ) => {}
            // storage ops are applied by `hud::storage::model::on_storage_response`
            (
                Some(
                    InventoryOperationResult::StorageToStorage { .. }
                    | InventoryOperationResult::InventoryToStorage { .. }
                    | InventoryOperationResult::StorageToInventory { .. }
                    | InventoryOperationResult::StorageGoldToInventory { .. }
                    | InventoryOperationResult::InventoryGoldToStorage { .. },
                ),
                _,
            ) => {}
            // guild-warehouse ops are applied by `hud::guild_storage` against
            // its own mirror, for the same reason the personal storage ops are
            // not applied here: the inventory side of the move arrives as its
            // own 0x3040, and booking it twice is the trap op 12 already paid
            // for once
            (
                Some(
                    InventoryOperationResult::GuildStorageToGuildStorage { .. }
                    | InventoryOperationResult::InventoryToGuildStorage { .. }
                    | InventoryOperationResult::GuildStorageToInventory { .. }
                    | InventoryOperationResult::InventoryGoldToGuildStorage { .. }
                    | InventoryOperationResult::GuildStorageGoldToInventory { .. },
                ),
                _,
            ) => {}
            // A trade moves nothing until it completes; the offer itself is
            // `hud::exchange`'s.
            (
                Some(
                    InventoryOperationResult::InventoryToExchange { .. }
                    | InventoryOperationResult::ExchangeToInventory { .. }
                    | InventoryOperationResult::InventoryGoldToExchange { .. },
                ),
                _,
            ) => {}
            // `hud::store::goods` trades them, and knows which good it was.
            (
                Some(
                    InventoryOperationResult::BuyIntoPet { .. }
                    | InventoryOperationResult::SellFromPet { .. },
                ),
                _,
            ) => {}
            // the pick-pet bag ops are applied by
            // `hud::cos::state::apply_cos_bag_ops` — ops 26/27 carry only two
            // slot numbers, so the moved item record is known only to the
            // container it leaves, and that system holds both sides at once
            (
                Some(
                    InventoryOperationResult::GroundToPet { .. }
                    | InventoryOperationResult::PetToPet { .. }
                    | InventoryOperationResult::PetToGround { .. }
                    | InventoryOperationResult::PetToInventory { .. }
                    | InventoryOperationResult::InventoryToPet { .. },
                ),
                _,
            ) => {}
            (Some(InventoryOperationResult::Unknown { op, .. }), _) => {
                warn!("inventory: unknown 0xB034 op {op:#04x} — capture for decode");
            }
            (None, error) => {
                warn!("inventory: operation rejected (error {:?})", error);
                if let Some(code) = error {
                    refusals.write(Refusal::ItemOperation(code));
                }
            }
        }
        if state.drag.is_some() {
            state.drag = None;
        }
    }
}

/// Remove the item attached in one equipment slot: despawn a still-pending
/// attachment for it, then detach whatever it already spawned under the
/// character's skeleton wrapper.
///
/// Keyed on the resource **handle**, which is the identity both halves already
/// speak: `PendingItemAttachment` holds one, and `AttachResource` records it as
/// `SpawnedFromResource` for `DetachResource` to match on. Matching the pending
/// half by its `item <code name>` `Name` (as the unequip path used to) could
/// only ever find that half, and only while the spelling agreed.
pub(crate) fn remove_attached_item(
    commands: &mut Commands,
    pending: &Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    character: Entity,
    wrapper: Entity,
    handle: Handle<SroResource>,
) {
    for (entity, item, child_of) in pending.iter() {
        if child_of.parent() == character && item.0.id() == handle.id() {
            // try_despawn: the character may go with it in the same tick
            commands.entity(entity).try_despawn();
        }
    }
    commands.detach_resource(handle, wrapper);
}

/// The character's body wrapper — the child holding the [`SkeletonBinding`]
/// that attachments hang under.
pub(crate) fn body_wrapper(
    children: &Query<&Children>,
    wrappers: &Query<(), With<SkeletonBinding>>,
    character: Entity,
) -> Option<Entity> {
    children
        .get(character)
        .ok()?
        .iter()
        .find(|child| wrappers.get(*child).is_ok())
}

/// Apply 0x3038 for the local player: attach the newly equipped item's 3d
/// resource to the body (same recipe as the spawn-time attachment in
/// `game_scene::attach_character_equipment`) and let weapons switch the
/// animation stance.
///
/// **A swap removes the outgoing piece here**, because the wire never mentions
/// it: moving a bag item onto an occupied equipment slot produces a second
/// 0x3038 for that slot and no 0x3039 at all (capture-verified — two equips
/// into slot 1 at 22:15:10 and 22:15:25 in `packet_dump/0x3038.log` with
/// nothing between them in `0x3039.log`, while an explicit unequip at 22:36
/// does send one). Attaching without removing left the old armor on the body
/// underneath the new one.
#[allow(clippy::too_many_arguments)]
pub fn on_entity_equip(
    mut reader: MessageReader<EntityEquip>,
    player: Query<(Entity, &NetworkId), With<Player>>,
    remote_players: Query<(Entity, &NetworkId, &RemoteEntity), Without<Player>>,
    inventories: Query<&Inventory, With<Player>>,
    children: Query<&Children>,
    wrappers: Query<(), With<SkeletonBinding>>,
    pending: Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    let rare_effects = &tables.rare_effects;
    for msg in reader.read() {
        // 0x3038 is broadcast for everyone in range; resolve the local
        // player first, then nearby remote players by NetworkId.
        let local = player
            .single()
            .ok()
            .filter(|(_, NetworkId(uid))| msg.unique_id == *uid)
            .map(|(entity, _)| (entity, true));
        let remote = || {
            remote_players
                .iter()
                .find(|(_, NetworkId(uid), kind)| {
                    msg.unique_id == *uid && matches!(kind, RemoteEntity::Player)
                })
                .map(|(entity, ..)| (entity, false))
        };
        let Some((entity, is_local)) = local.or_else(remote) else {
            continue;
        };
        let Some(item_row) = item_data.get(&(msg.ref_id as i32)) else {
            warn!("inventory: no itemdata for equipped item {}", msg.ref_id);
            continue;
        };
        if let Some(group) = item_row.animation_group() {
            commands
                .entity(entity)
                .insert(PreferredAnimationGroup(group.to_string()));
        }
        if let Some(job) = item_row.suit().and_then(Job::from_wire) {
            commands.entity(entity).insert(WornSuit(job));
        }
        // Detach whatever this equip replaces.
        //
        // The outgoing item is read from the local player's `Inventory`, which
        // still holds it at this moment — the 0x3038 equip precedes the 0xB034
        // move that fills the slot. That is why this needs no separate
        // slot->attachment bookkeeping.
        //
        // Remote players have no `Inventory`, so their swaps keep the old piece
        // until they respawn into view. The wire gives us nothing to identify it
        // with, so that gap is UNKNOWN by construction rather than unhandled.
        //
        // A costume replaces nothing, and `msg.slot` is an avatar slot then.
        let is_costume = CostumeKind::of(item_row.type_ids()).is_some();
        if is_local && !is_costume {
            let outgoing = inventories
                .single()
                .ok()
                .and_then(|inventory| inventory.get(msg.slot))
                .filter(|item| item.ref_id != msg.ref_id)
                .and_then(|item| item_data.get(&(item.ref_id as i32)))
                .and_then(|row| row.resource_path());
            if let (Some(path), Some(wrapper)) =
                (outgoing, body_wrapper(&children, &wrappers, entity))
            {
                debug!(
                    "inventory: slot {} swap — detaching the outgoing piece",
                    msg.slot
                );
                remove_attached_item(
                    &mut commands,
                    &pending,
                    entity,
                    wrapper,
                    asset_server.load(path),
                );
            }
        }
        if let Some(item_path) = item_row.resource_path() {
            let mut item = commands.spawn((
                PendingItemAttachment(asset_server.load(item_path)),
                Worn::of(item_row.type_ids()),
                ChildOf(entity),
                Name::from(format!("item {}", item_row.code_name())),
            ));
            // +N glow, rare ("Seal of …") aura and +8 enchant flare, by the
            // rules of the spawn-time attach
            // (`game_scene::attach_character_equipment`).
            let opt_level = msg.opt_level.unwrap_or(0);
            if let Some(tier) = ShineColor::for_opt_level(opt_level) {
                item.insert(AttachmentShine(tier));
            }
            let auras: Vec<_> = rare_effects
                .get(item_row.code_name())
                .iter()
                .filter(|a| match a.min_opt {
                    Some(min) => opt_level >= min,
                    None => item_row.is_rare(),
                })
                .cloned()
                .collect();
            if !auras.is_empty() {
                item.insert(AttachmentRareAura { auras });
            }
        }
    }
}

/// Apply 0x3039: detach the unequipped item's meshes from the skeleton wrapper
/// (`DetachResource`, the inverse of the attach recipe — it also re-shows the
/// default body parts the item had replaced), and despawn a still-pending
/// attachment if the resource had not finished loading yet.
///
/// Every way this can decline to act now says so. The path is a chain of
/// lookups — the character, its itemdata row, its resource, its wrapper — and
/// each one used to `continue` in silence, which is indistinguishable from
/// "the item was detached" when the armor is still visibly on the body.
#[allow(clippy::too_many_arguments)]
pub fn on_entity_unequip(
    mut reader: MessageReader<EntityUnequip>,
    player: Query<(Entity, &NetworkId), With<Player>>,
    remote_players: Query<(Entity, &NetworkId, &RemoteEntity), Without<Player>>,
    children: Query<&Children>,
    wrappers: Query<(), With<SkeletonBinding>>,
    pending: Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    pending_shines: Query<(Entity, &PendingWeaponShine)>,
    pending_auras: Query<(Entity, &PendingRareAura)>,
    mut commands: Commands,
) {
    let item_data = &tables.item_data;
    for msg in reader.read() {
        // broadcast like 0x3038: local player or a nearby remote player
        let local = player
            .single()
            .ok()
            .filter(|(_, NetworkId(uid))| msg.unique_id == *uid)
            .map(|(entity, _)| entity);
        let remote = || {
            remote_players
                .iter()
                .find(|(_, NetworkId(uid), kind)| {
                    msg.unique_id == *uid && matches!(kind, RemoteEntity::Player)
                })
                .map(|(entity, ..)| entity)
        };
        let Some(entity) = local.or_else(remote) else {
            continue;
        };
        let Some(item_row) = item_data.get(&(msg.ref_id as i32)) else {
            warn!(
                "inventory: no itemdata for unequipped item {} (slot {}) — \
                 it stays rendered on the character",
                msg.ref_id, msg.slot
            );
            continue;
        };
        if item_row.suit().is_some() {
            commands.entity(entity).remove::<WornSuit>();
        }
        // Taking a weapon off returns the character to the unarmed stance.
        //
        // `"default"` is not a guess: it is the group `SroResource::
        // find_animation_entry` already falls back to for every type a named
        // weapon group does not carry, so naming it here asks for exactly the
        // clips an unarmed character was always going to resolve.
        //
        // A *swap* never reaches this code — the wire sends a second 0x3038 for
        // the slot and no 0x3039 at all (see `on_entity_equip`) — so a 0x3039
        // for a weapon really does mean the hands are now empty. This runs
        // before the resource-path check below, because an item with no 3d
        // resource still changes the stance.
        if item_row.animation_group().is_some() {
            commands
                .entity(entity)
                .insert(PreferredAnimationGroup("default".to_string()));
        }
        // Nothing was ever attached for an item with no 3d resource, so there
        // is nothing to take off either.
        let Some(item_path) = item_row.resource_path() else {
            continue;
        };
        let Some(wrapper) = body_wrapper(&children, &wrappers, entity) else {
            warn!(
                "inventory: unequip of {} found no skeleton wrapper on the character — \
                 it stays rendered",
                item_row.code_name()
            );
            continue;
        };
        let handle: Handle<SroResource> = asset_server.load(item_path);
        // Stale-pending guard: a queued shine/aura for this item would
        // otherwise ride its 5s timer and could land on a same-model item
        // re-equipped during a fast swap.
        for (marker, shine) in pending_shines.iter() {
            if shine.wrapper == wrapper && shine.item.id() == handle.id() {
                commands.entity(marker).despawn();
            }
        }
        for (marker, aura) in pending_auras.iter() {
            if aura.wrapper == wrapper && aura.item.id() == handle.id() {
                commands.entity(marker).despawn();
            }
        }
        remove_attached_item(&mut commands, &pending, entity, wrapper, handle);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::items_named;
    use crate::plugins::textdata::ClientItemData;
    use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
    use bevy::input::ButtonState;
    use bytes::Bytes;
    use packets::agent::character_data::{EquipmentData, InventoryItem, ItemTypeData, RentInfo};
    use packets::agent::inventory::INVENTORY_SLOT_GOLD;

    /// The `spielbar` step "open the inventory": the key goes through
    /// `InputPlugin` in the HUD as the game runs it, and the window opens.
    #[test]
    fn spielbar_the_inventory_key_opens_the_inventory() {
        let mut app = hud_app();
        assert!(!app.world().resource::<InventoryState>().open);
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::KeyI,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        app.update();
        assert!(
            app.world().resource::<InventoryState>().open,
            "the inventory key opened nothing"
        );
    }

    /// Another player takes up a +5 weapon, and it glows in the colour of +5.
    /// Nobody here knows that player's inventory: the level comes with the
    /// frame. The values are those of a captured one (vSRO, 2026-08-27).
    #[test]
    fn a_weapon_another_player_takes_up_glows_by_its_level() {
        let mut fields = vec![String::from("0"); 161];
        fields[52] = "item\\weapon.bsr".to_string(); // the 3d resource
        let items = ItemData([(4057, test_row(fields))].into());
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<SroResource>()
            .insert_resource(crate::plugins::textdata::Tables {
                item_data: ClientItemData::from_data(items),
                ..Default::default()
            })
            .add_message::<EntityEquip>()
            .add_systems(Update, on_entity_equip);
        let other = app
            .world_mut()
            .spawn((NetworkId(205166), RemoteEntity::Player))
            .id();
        app.world_mut().write_message(EntityEquip {
            unique_id: 205166,
            slot: 6,
            ref_id: 4057,
            opt_level: Some(5),
        });
        app.update();

        let mut weapons = app.world_mut().query::<(&ChildOf, &AttachmentShine)>();
        let glows: Vec<_> = weapons
            .iter(app.world())
            .map(|(owner, shine)| (owner.parent(), shine.0))
            .collect();
        assert_eq!(glows, [(other, ShineColor::Pink)]);
    }

    /// A player holding one stack of `count` potions in slot 13.
    fn app_with_stack(count: u16) -> App {
        let mut app = App::new();
        let mut slots = vec![None; 45];
        slots[13] = Some(packets::agent::character_data::InventoryItem {
            slot: 13,
            rent: RentInfo::default(),
            ref_id: 4,
            data: ItemTypeData::Expendable {
                stack_count: count,
                assimilation_prob: None,
                mag_params: vec![],
            },
        });
        app.add_message::<ItemUseResponse>()
            .add_systems(Update, on_item_consumed);
        app.world_mut().spawn((
            Player,
            Inventory {
                slots,
                avatar_slots: vec![None; 5],
                gold: 0,
            },
        ));
        app
    }

    /// A player wielding weapon class `class` with `arrows` in the ammo slot.
    fn bow_app(class: Option<u8>, arrows: Option<u16>) -> App {
        use crate::plugins::combat::LocalAttackLanded;
        use crate::plugins::skills::EquippedWeapon;

        let mut app = App::new();
        let mut slots = vec![None; 45];
        if let Some(stack_count) = arrows {
            slots[AMMO_SLOT as usize] = Some(packets::agent::character_data::InventoryItem {
                slot: AMMO_SLOT,
                rent: RentInfo::default(),
                ref_id: 62, // ITEM_ETC_AMMO_ARROW_01, from the live capture
                data: ItemTypeData::Expendable {
                    stack_count,
                    assimilation_prob: None,
                    mag_params: vec![],
                },
            });
        }
        app.add_message::<LocalAttackLanded>()
            .insert_resource(EquippedWeapon { class, reach: None })
            .add_systems(Update, predict_ammo_consumption);
        app.world_mut().spawn((
            Player,
            Inventory {
                slots,
                avatar_slots: vec![None; 5],
                gold: 0,
            },
        ));
        app
    }

    /// One of our own 0xB070 attacks, delivering `instances` damage instances.
    fn fire(app: &mut App, instances: u16) {
        app.world_mut()
            .write_message(crate::plugins::combat::LocalAttackLanded(instances));
        app.update();
    }

    /// One arrow per shot — every shot, not once per engagement.
    ///
    /// The regression this pins: the count was first taken off `AttackSwing`,
    /// which travels through the `PendingSwings` presentation queue and so is
    /// delayed, coalesced and dropped. That spent a single arrow per monster
    /// attacked no matter how many shots were loosed at it.
    #[test]
    fn every_bow_shot_spends_an_arrow() {
        let mut app = bow_app(Some(6), Some(500));

        fire(&mut app, 1);
        assert_eq!(stack_at(&app, AMMO_SLOT), Some(499));

        fire(&mut app, 1);
        fire(&mut app, 1);
        assert_eq!(
            stack_at(&app, AMMO_SLOT),
            Some(497),
            "only the first shot of the engagement was counted"
        );
    }

    /// A 2- or 3-arrow combo looses that many arrows, which the packet reports
    /// as the attack's per-target damage-instance count.
    #[test]
    fn a_multi_arrow_combo_spends_one_arrow_per_arrow() {
        let mut app = bow_app(Some(6), Some(500));

        fire(&mut app, 2);
        assert_eq!(stack_at(&app, AMMO_SLOT), Some(498));

        fire(&mut app, 3);
        assert_eq!(stack_at(&app, AMMO_SLOT), Some(495));
    }

    /// A blade swings for free — which is why the count correctly never moved
    /// while a melee weapon was equipped.
    #[test]
    fn a_melee_swing_spends_no_ammo() {
        let mut app = bow_app(Some(2), Some(500));

        fire(&mut app, 1);

        assert_eq!(stack_at(&app, AMMO_SLOT), Some(500));
    }

    /// Firing the last arrow empties the slot rather than leaving a zero stack.
    #[test]
    fn the_last_arrow_empties_the_slot() {
        let mut app = bow_app(Some(6), Some(1));

        fire(&mut app, 1);

        assert_eq!(stack_at(&app, AMMO_SLOT), None);
    }

    fn stack_at(app: &App, slot: u8) -> Option<u16> {
        let world = app.world();
        let inventory = world
            .iter_entities()
            .find_map(|entity| entity.get::<Inventory>())?;
        match inventory.get(slot)?.data {
            ItemTypeData::Expendable { stack_count, .. } => Some(stack_count),
            _ => None,
        }
    }

    /// The consumed count only ever arrives on the 0xB04C ack — no 0x3040
    /// quantity push follows an item use on this server — so drinking a potion
    /// left the bag showing the old number until the next full 0x3013.
    #[test]
    fn the_use_ack_decrements_the_stack() {
        let mut app = app_with_stack(6);
        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 5,
            type_id: 0x08ec,
        });
        app.update();
        assert_eq!(stack_at(&app, 13), Some(5));
    }

    /// `remaining` is absolute, not a delta: three uses of the same stack must
    /// land on the server's number each time, not subtract repeatedly.
    #[test]
    fn remaining_is_applied_as_an_absolute_count() {
        let mut app = app_with_stack(6);
        for remaining in [5, 4, 3] {
            app.world_mut().write_message(ItemUseResponse::Success {
                slot: 13,
                remaining,
                type_id: 0x08ec,
            });
            app.update();
            assert_eq!(stack_at(&app, 13), Some(remaining));
        }
    }

    /// The last one consumed empties the slot rather than leaving a ghost
    /// stack of zero, which would still draw an icon.
    #[test]
    fn using_the_last_one_clears_the_slot() {
        let mut app = app_with_stack(1);
        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 0,
            type_id: 0x08ec,
        });
        app.update();
        assert_eq!(stack_at(&app, 13), None);
    }

    /// A refusal must not touch the bag at all — the item was not consumed.
    #[test]
    fn a_rejected_use_leaves_the_stack_alone() {
        let mut app = app_with_stack(6);
        app.world_mut()
            .write_message(ItemUseResponse::Error { code: 0x18A5 });
        app.update();
        assert_eq!(stack_at(&app, 13), Some(6));
    }

    /// An empty bag and 100 gold, kept up to date by 0x304E and 0xB034.
    fn bag_app() -> App {
        let mut app = App::new();
        app.init_resource::<crate::plugins::textdata::Tables>()
            .init_resource::<InventoryState>()
            .init_resource::<SystemMessageLog>()
            .add_message::<CharacterPointsUpdate>()
            .add_message::<InventoryOperationResponse>()
            .add_message::<Refusal>()
            .add_systems(
                Update,
                (on_gold_update, on_inventory_operation_response).chain(),
            );
        app.world_mut().spawn((
            Player,
            Inventory {
                slots: vec![None; 45],
                avatar_slots: vec![None; 5],
                gold: 100,
            },
        ));
        app
    }

    fn pick_up(app: &mut App, operation: InventoryOperationResult) {
        app.world_mut().write_message(InventoryOperationResponse {
            result: 1,
            operation: Some(operation),
            error: None,
        });
    }

    fn system_messages(app: &App) -> Vec<&str> {
        let log = app.world().resource::<SystemMessageLog>();
        log.iter().map(|line| line.text.as_str()).collect()
    }

    /// The wire has what the slot holds now, the line tells what came in, from
    /// the ground or as a gift of the server.
    #[test]
    fn a_pickup_is_told_by_name_and_pieces() {
        const POTION: u32 = 4;
        const BLADE: u32 = 5;
        let (items, names) = items_named([
            (POTION, "HP Potion", [3, 3, 1, 1]),
            (BLADE, "Blade", [3, 1, 6, 2]),
        ]);

        let potions = |stack_count| InventoryItem {
            slot: 13,
            rent: RentInfo::default(),
            ref_id: POTION,
            data: ItemTypeData::Expendable {
                stack_count,
                assimilation_prob: None,
                mag_params: vec![],
            },
        };
        let blade = InventoryItem {
            slot: 14,
            rent: RentInfo::default(),
            ref_id: BLADE,
            data: ItemTypeData::Equipment(EquipmentData {
                opt_level: 0,
                variance: 0,
                durability: 60,
                mag_params: vec![],
                socket_tag: 1,
                sockets: vec![],
                elixir_tag: 2,
                adv_elixirs: vec![],
            }),
        };
        let mut app = bag_app();
        for item in [potions(20), potions(50), blade] {
            let operation = InventoryOperationResult::pickup(&item, &items);
            pick_up(&mut app, operation.expect("the data fits the class"));
        }
        let gift = InventoryItem {
            slot: 15,
            ..potions(5)
        };
        let operation = InventoryOperationResult::given(&gift, &items);
        pick_up(&mut app, operation.expect("the data fits the class"));
        app.insert_resource(crate::plugins::textdata::Tables {
            item_data: items,
            text_names: names,
            ..Default::default()
        });
        app.update();

        assert_eq!(
            system_messages(&app),
            [
                "item [HP Potion 20 pieces]gained.",
                "item [HP Potion 30 pieces]gained.",
                "item [Blade]gained.",
                "item [HP Potion 5 pieces]gained.",
            ]
        );
    }

    /// 0x304E comes with every pickup and speaks only when the server asks for it, so gold from
    /// the ground is told by 0xB034 alone and a share of the party's by 0x304E.
    #[test]
    fn gold_that_comes_in_is_told_once() {
        let mut app = bag_app();
        let purse = |amount, display| CharacterPointsUpdate::Gold { amount, display };
        app.world_mut().write_message(purse(350, 0));
        let from_the_ground = InventoryOperationResult::Pickup {
            slot: INVENTORY_SLOT_GOLD,
            tail: Bytes::from_static(&[250, 0, 0, 0]),
        };
        pick_up(&mut app, from_the_ground);
        app.world_mut().write_message(purse(400, 1));
        // spent, not gained
        app.world_mut().write_message(purse(10, 1));
        app.update();

        let mut told = system_messages(&app);
        told.sort_unstable();
        assert_eq!(told, ["[250]gold gained.", "[50]gold gained."]);
    }

    /// Whatever window asked, a refusal is told by its code.
    #[test]
    fn an_operation_that_is_refused_is_told_by_its_code() {
        let mut app = bag_app();
        app.world_mut().write_message(InventoryOperationResponse {
            result: 2,
            operation: None,
            error: Some(0x186C),
        });
        app.update();
        assert_eq!(refusals_told(&mut app), [Refusal::ItemOperation(0x186C)]);
    }
}
