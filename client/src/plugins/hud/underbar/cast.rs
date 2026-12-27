//! Quickslot activation → a fire-and-forget request for the owning plugin.
//!
//! Idea: the underbar's UI handlers never talk to the network themselves —
//! they translate a slot activation into an intent message. A skill slot emits
//! a `CastRequest` (target = the currently selected entity), turned into the
//! 0x7074 packet (or the local simulation offline) by
//! `skills::cast::dispatch_casts`. An item slot emits a [`UseItemRequest`];
//! [`dispatch_item_use`] resolves it against the live inventory + itemdata and
//! sends the 0x704C ItemUseRequest. An action slot orders what the action window
//! does as well ([`ActionOrder`]). Fire-and-forget either way: the server's
//! ack (0xB074.. for skills, 0xB04C for items) is logged/handled elsewhere,
//! never used to gate UI state. What it does start is the wait before the next
//! potion of the same kind ([`Wait`]).

use std::collections::HashMap;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::pet::CosKind;
use packets::agent::prelude::{BadStatus, ItemUseRequest, ItemUseResponse};
use packets::identity::Service;

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::net::out::NetOut;
use crate::plugins::config::ClientConfig;
use crate::plugins::cos::ActiveCosList;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::effects::EffectCommandsExt;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::action::ActionOrder;
use crate::plugins::hud::skill_window::model::SkillTreeRace;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::hud::underbar::model::SlotAction;
use crate::plugins::net::entities::EntityAilments;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::skills::cast::CastRequest;
use crate::plugins::textdata::Tables;

/// What the player is told when the #215 gate swallows an item-use.
///
/// **Invented copy, stated deviation (ADR 0009):** the original has no such
/// message because the original's server implements `0x704C`. No `UIIT_MSG_*`
/// id covers "this server does not implement item use", and inventing a string
/// *id* would be the defect — so this is plain text with its rationale. It
/// names the entry that turns item use on again.
pub const ITEM_USE_DISABLED_NOTICE: &str =
    "Item use is turned off in config.yaml (item_use_enabled, see issue #215).";

/// Use an item, identified by its ref id. Emitted by the underbar and by
/// right-clicking an inventory slot; resolved to a 0x704C send by
/// [`dispatch_item_use`].
#[derive(Message)]
pub struct UseItemRequest {
    pub ref_id: u32,
    /// The exact slot to use, when the caller knows it (an inventory click
    /// does; a quickslot only knows the ref). Without it the first slot
    /// holding `ref_id` is used, which picks the wrong one when two slots
    /// hold the same item.
    pub slot: Option<u8>,
    /// The slot of the item this one is used **on** — set only by the
    /// arm-click-confirm flow in `hud::inventory::use_on_item` (pet revival
    /// and its siblings). Its presence is what selects the `WithSlot` body
    /// over `Simple`.
    pub target_slot: Option<u8>,
}

/// Does what lies on a quickslot, each by the plugin it belongs to: a skill goes
/// at the selected entity, an item is used, an action carried out.
#[derive(SystemParam)]
pub struct SlotUse<'w> {
    selected: Res<'w, SelectedEntity>,
    casts: MessageWriter<'w, CastRequest>,
    item_uses: MessageWriter<'w, UseItemRequest>,
    actions: MessageWriter<'w, ActionOrder>,
}

impl SlotUse<'_> {
    pub fn activate(&mut self, action: SlotAction) {
        match action {
            SlotAction::Skill { ref_id } => {
                self.casts.write(CastRequest {
                    skill_id: ref_id,
                    target: self.selected.0,
                });
            }
            SlotAction::Item { ref_id } => {
                self.item_uses.write(UseItemRequest {
                    ref_id,
                    slot: None,
                    target_slot: None,
                });
            }
            SlotAction::Action { command } => {
                self.actions.write(ActionOrder(command));
            }
        }
    }
}

/// What we last sent, so the server's answer can be attributed to it.
///
/// The 0xB04C failure branch carries **only a code** — no slot, no ref id — so
/// without this an error cannot be named in the log or to the player.
///
/// **This used to also block retries for 30 s** after any refusal, because a
/// live vSRO session answered a COS summon with an error and then *reset the
/// connection* when the same request was repeated. The block is gone by
/// request: it made experimenting with a refusing item impossible, and the one
/// refusal it was built for turned out to be server state that never clears
/// (see `docs/net-item-use-0x704c.md`, the 0x18A5 timeline). The exposure it
/// covered is real but is the server's to fix; the client should not silently
/// swallow the player's clicks for half a minute.
#[derive(Resource, Default)]
pub struct ItemUseGate {
    /// Ref id of the request awaiting an ack.
    in_flight: Option<u32>,
    /// By the type ids of the potion.
    waits: HashMap<(u32, u32, u32, u32), Wait>,
}

/// The wait before the next potion of the same kind. The original client keeps
/// it by itself: it starts with the server's answer, and until it is over a
/// potion of that kind is not sent, without a word [F OpenVSRO, e404152d5].
#[derive(Default)]
struct Wait {
    /// How long it is after the potion sent last.
    length: Duration,
    /// When it is over, on the clock of [`Time::elapsed`].
    over: Duration,
}

/// The ailment that slows the HP potions, "Panic" (`PARAM_CURSE_HP`).
const PANIC: u32 = 1 << 21;

/// The ailment that slows the MP potions, "Combustion" (`PARAM_CURSIE_MP`).
const COMBUSTION: u32 = 1 << 22;

/// How long the next of its kind waits after this potion, `None` for an item
/// that is no potion or cure [F OpenVSRO, e404152d5].
fn potion_wait(row: &ItemDataRow, race: SkillTreeRace, ailments: BadStatus) -> Option<Duration> {
    let millis = match row.type_ids()? {
        (3, 3, 1, kind @ 1..=3) => {
            // The HP and the MP it restores in percent.
            let in_percent = [2, 4].map(|n| row.param(n).unwrap_or(0)) != [0, 0];
            let usual = match race {
                _ if in_percent => 4_000,
                SkillTreeRace::Chinese => 1_000,
                SkillTreeRace::European => 15_000,
            };
            let slowed = match kind {
                1 => ailments.0 & PANIC != 0,
                2 => ailments.0 & COMBUSTION != 0,
                _ => false,
            };
            usual + if slowed { 4_000 } else { 0 }
        }
        (3, 3, 2, 1) => 20_000,
        (3, 3, 2, 6) => 1_000,
        _ => return None,
    };
    Some(Duration::from_millis(millis))
}

/// Pack an item's four TypeInfo ids into the 0x704C `type_id` word.
///
/// Layout per `docs/net-item-use-0x704c.md` (SPEC-correct, Hyperbot/SilkroadDoc):
/// `| TID4(5b@11) | TID3(4b@7) | TID2(2b@5) | TID1(3b@2) | 00 |`, the low 2 bits
/// (item BindItem/CashItem) zero.
fn pack_type_id(tid1: u32, tid2: u32, tid3: u32, tid4: u32) -> u16 {
    ((tid1 << 2) | (tid2 << 5) | (tid3 << 7) | (tid4 << 11)) as u16
}

/// The inverse of [`pack_type_id`] — recover the four ids from the word.
///
/// Used by the item-use effect, which needs to know *what* was consumed. It
/// reads the ack's own `type_id` rather than remembering what was sent: the
/// server's answer is the authority on which item it actually consumed, and it
/// needs no ordering against `ItemUseGate`'s in-flight bookkeeping (which the
/// success path clears).
fn unpack_type_id(word: u16) -> (u32, u32, u32, u32) {
    let word = word as u32;
    (
        (word >> 2) & 0b111,
        (word >> 5) & 0b11,
        (word >> 7) & 0b1111,
        (word >> 11) & 0b1_1111,
    )
}

/// The COS that an item for one is for: the pet that grows, or else the horse, which does
/// not get hungry. A grab pet never loses HP. The original says why there is none
/// [F OpenVSRO, e404152d5].
fn cos_to_use_on(out: &ActiveCosList, food: bool) -> Result<u32, &'static str> {
    let of = |kind| out.0.iter().find(|cos| cos.kind == kind);
    let horse = || of(CosKind::Vehicle).filter(|_| !food);
    match of(CosKind::GrowthPet).or_else(horse) {
        Some(cos) => Ok(cos.unique_id),
        None if out.0.is_empty() => Err("UIIT_MSG_COSPETERR_CANT_USEITEM"),
        None => Err("UIIT_MSG_COSPETERR_CANT_USE_WRONGOBJECT"),
    }
}

/// Resolve a [`UseItemRequest`] to the 0x704C ItemUseRequest and send it: find
/// the item's current slot in the live [`Inventory`] (which tracks
/// server-confirmed moves/consumption, so the slot stays correct after the
/// login snapshot) and pack its TypeInfo word from itemdata. Fire-and-forget —
/// the authoritative stack decrement rides the 0xB04C ack's inventory update.
///
/// A go-sro server without 0x704C resets the connection on receipt, in any body
/// form (#215). For it, `network_settings.item_use_enabled` turns the send off.
pub fn dispatch_item_use(
    mut requests: MessageReader<UseItemRequest>,
    players: Query<(&Inventory, Option<&EntityAilments>), With<Player>>,
    race: Res<SkillTreeRace>,
    time: Res<Time>,
    tables: Res<Tables>,
    config: Res<ClientConfig>,
    mut gate: ResMut<ItemUseGate>,
    summoned: Res<ActiveCosList>,
    out: NetOut,
    mut log: ResMut<SystemMessageLog>,
) {
    let item_data = &tables.item_data;
    for request in requests.read() {
        let Ok((inventory, ailments)) = players.single() else {
            warn!(
                "underbar: no player inventory to use item {}",
                request.ref_id
            );
            continue;
        };
        // The caller's slot when it knows one (an inventory right-click),
        // else the stack a quickslot counts.
        let Some(item) = request
            .slot
            .and_then(|slot| inventory.get(slot))
            .filter(|item| item.ref_id == request.ref_id)
            .or_else(|| inventory.get(inventory.slot_of(request.ref_id)?))
        else {
            debug!("underbar: item ref {} not in inventory", request.ref_id);
            continue;
        };
        let Some((row, type_ids)) = item_data
            .get(&(request.ref_id as i32))
            .and_then(|row| Some((row, row.type_ids()?)))
        else {
            warn!(
                "underbar: no itemdata type ids for item ref {}",
                request.ref_id
            );
            continue;
        };
        let wait = gate.waits.get(&type_ids);
        if wait.is_some_and(|wait| time.elapsed() < wait.over) {
            continue;
        }
        // (A refused item used to be blocked here for 30s; see `ItemUseGate`
        // for why that is gone. Every other click now reaches the server, which
        // is the only thing that actually knows whether the use is legal.)
        if !out.connected(Service::Agent) {
            warn!("underbar: not using item, no agent connection");
            continue;
        }
        // `item.slot` is the server's own slot number, where 0..12 are the
        // equipment slots and the bag starts at 13 — i.e. already the wire slot
        // the original produces by adding `+0x0D` to its bag-relative index.
        // Adding the bias here would land 13 slots past the item, and the same
        // holds for `target_slot`.
        //
        // `WithTarget` for what a COS gets, `WithSlot` when the caller named a
        // target item (the revival flow), else `Simple` — the no-tail class the
        // underbar can drive (potions, pills, plain scrolls). `WithName` still
        // needs a destination name no caller carries yet (#454).
        let (t1, t2, t3, t4) = type_ids;
        let type_id = pack_type_id(t1, t2, t3, t4);
        let slot = item.slot;
        let req = match (type_ids, request.target_slot) {
            ((3, 3, 1, 4 | 5 | 7 | 9), _) => match cos_to_use_on(&summoned, t4 == 9) {
                Ok(target) => ItemUseRequest::WithTarget {
                    slot,
                    type_id,
                    target,
                },
                Err(key) => {
                    log.tell(tables.ui_strings.get_or(key, key));
                    continue;
                }
            },
            (_, Some(target_slot)) => ItemUseRequest::WithSlot {
                slot,
                type_id,
                target_slot,
            },
            (_, None) => ItemUseRequest::Simple { slot, type_id },
        };
        if config.network_settings.item_use_enabled {
            info!(
                "underbar: using item ref {} (slot {}, type_id {:#06x}) (0x704C)",
                request.ref_id,
                req.slot(),
                req.type_id()
            );
            // Recorded only for a use that was sent; otherwise the next
            // unrelated 0xB04C error would be attributed to an item that never
            // reached the wire.
            if out.send(req) {
                gate.in_flight = Some(request.ref_id);
                let ailments = ailments.map(|ailments| ailments.0).unwrap_or_default();
                if let Some(length) = potion_wait(row, *race, ailments) {
                    gate.waits.entry(type_ids).or_default().length = length;
                }
            }
        } else {
            info!(
                "underbar: item-use not sent — 0x704C unsupported on this server (#215); ref {} slot {}",
                request.ref_id, req.slot()
            );
            // A gate the player cannot see is indistinguishable from a broken
            // client: the same "I pressed it and nothing happened" report the
            // death window earned (#236/#143). Say it, once per press.
            log.tell(ITEM_USE_DISABLED_NOTICE);
        }
    }
}

/// Log the server's 0xB04C item-use result, start the [`Wait`] of a potion and
/// tell the player what refused an item. Cooldown UI is out of scope
/// (#135/EP-07); the stack decrement rides the ack's own inventory update.
pub fn log_item_use_response(
    mut reader: MessageReader<ItemUseResponse>,
    time: Res<Time>,
    mut gate: ResMut<ItemUseGate>,
    mut refusals: MessageWriter<Refusal>,
    mut log: ResMut<SystemMessageLog>,
) {
    for response in reader.read() {
        match response {
            ItemUseResponse::Success {
                slot,
                remaining,
                type_id,
            } => {
                info!(
                    "item use ok: slot {slot}, {remaining} left, type_id {type_id:#06x} (0xB04C)"
                );
                gate.in_flight = None;
                if let Some(wait) = gate.waits.get_mut(&unpack_type_id(*type_id)) {
                    wait.over = time.elapsed() + wait.length;
                }
            }
            ItemUseResponse::Error { code } => {
                warn!(
                    "item use rejected: code {code:#06x} for item {:?} (0xB04C)",
                    gate.in_flight.take(),
                );
                let refusal = Refusal::ItemOperation(*code);
                refusals.write(refusal);
                // The original says nothing for a code without a text. A press
                // that does nothing looks like a broken client, so the player
                // reads the code and can quote it.
                if refusal.row().is_none() {
                    log.tell(format!("The server refused this item (code {code:#06x})."));
                }
            }
        }
    }
}

/// Play the configured particle effect on the player when the server confirms
/// an item use (0xB04C success).
///
/// Idea: the effect is attached to the player's **body wrapper**, so it follows
/// the character and anchors where the model is — the same anchor and the same
/// `TimedEffect` lifetime the level-up flash uses
/// (`combat::on_entity_level_up`), because these are the same kind of thing: a
/// fire-and-forget burst on a character, with no cleanup of its own.
///
/// **What plays is entirely `effects.item_use`'s business** (see
/// [`EffectSettings`](crate::plugins::config::effects::EffectSettings)): no
/// archive file maps a *consumable* to an effect, so the table is derived by
/// pairing effect filenames with captured type ids, and an unlisted item plays
/// nothing. The `info!` on that path is the discovery aid — it names the exact
/// key to add, once per type id so a spammed hotkey cannot flood the log.
///
/// A separate reader from [`log_item_use_response`] rather than a branch inside
/// it: that system is already at a comfortable parameter count, and the two
/// have nothing to say to each other.
pub fn play_item_use_effect(
    mut reader: MessageReader<ItemUseResponse>,
    config: Option<Res<ClientConfig>>,
    players: Query<(Entity, &Children), With<Player>>,
    wrappers: Query<(), With<crate::commands::SpawnedFromResource>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
    mut announced: Local<std::collections::HashSet<(u32, u32, u32, u32)>>,
) {
    let Some(config) = config else {
        return;
    };
    for response in reader.read() {
        let ItemUseResponse::Success { type_id, .. } = response else {
            continue;
        };
        let type_ids = unpack_type_id(*type_id);
        // Owned: `AssetServer::load` needs a `'static` path, and the config is
        // only borrowed for this system's run.
        let paths: Option<Vec<String>> = config
            .effects
            .item_use_effects(type_ids)
            .map(<[String]>::to_vec);
        let Some(paths) = paths else {
            // Loud enough to be seen without `RUST_LOG=debug` — an item that
            // silently plays nothing is indistinguishable from a broken effect,
            // which is how the universal pill's missing row went unnoticed. Once
            // per type id, so holding a hotkey does not flood the log.
            if announced.insert(type_ids) {
                let (a, b, c, d) = type_ids;
                info!(
                    "item use: no effect configured for type id {a}.{b}.{c}.{d} — \
                     add `effects.item_use: {{ \"{a}.{b}.{c}.{d}\": \"particles://...\" }}` \
                     to config.yaml to play one"
                );
            }
            continue;
        };
        let Ok((player, children)) = players.single() else {
            continue;
        };
        // The wrapper is where the model lives; falling back to the root keeps
        // the effect on the character rather than dropping it, for the frames
        // before the body has spawned.
        let anchor = children
            .iter()
            .find(|child| wrappers.contains(*child))
            .unwrap_or(player);
        // A row may name several effects that play together — a cure is a burst
        // *and* a ring, and one without the other does not read as a cure. Each
        // gets its own wrapper, the way the skill path spawns one per emission.
        for path in paths {
            debug!("item use: playing {path}");
            let effect =
                commands.attach_effect(asset_server.load(path), anchor, Transform::IDENTITY);
            // `OneShotEffect` is what stops the replay. Without it `lifespan_of`
            // gives the tree's static and sub-emitter nodes `Lifespan::Loop`, and
            // `tick_effect_nodes` wraps their age at the node's own period — so a
            // ~1s `item_hpotion.efp` inside a 2s wrapper visibly plays twice. Same
            // defect the skills path already carries the marker for
            // (`skills::status`), and the reason a potion looked doubled.
            commands.entity(effect).insert((
                crate::plugins::combat::TimedEffect::new(config.effects.item_use_seconds),
                crate::plugins::effects::OneShotEffect,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::character_data::{InventoryItem, ItemTypeData, RentInfo};

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::config::tests::example_config;
    use crate::plugins::cos::CosStatus;
    use crate::plugins::error_text::refusals_told;
    use crate::plugins::textdata::ClientItemData;

    const HP: u32 = 5;
    const MP: u32 = 12;

    /// The potion or cure 3/3/`tid3`/`tid4` with these first four params.
    fn potion(tid3: u32, tid4: u32, params: [u32; 4]) -> ItemDataRow {
        let mut fields = vec![String::from("0"); 161];
        for (field, id) in (9..).zip([3, 3, tid3, tid4]) {
            fields[field] = id.to_string();
        }
        for (field, param) in (118..).step_by(2).zip(params) {
            fields[field] = param.to_string();
        }
        crate::assets::textdata::test_row(fields)
    }

    #[test]
    fn how_long_the_next_potion_waits() {
        use SkillTreeRace::{Chinese, European};
        let [herb, mana, vigor] = [1, 2, 3].map(|kind| potion(1, kind, [120, 0, 120, 0]));
        let [grain, share] = [[0, 25, 0, 0], [0, 0, 0, 25]].map(|of| potion(1, 1, of));
        let [pill, cure, grass] = [(2, 6), (2, 1), (1, 6)].map(|(a, b)| potion(a, b, [0; 4]));
        for (row, race, ailments, seconds) in [
            (&herb, Chinese, 0, Some(1)),
            (&herb, European, 0, Some(15)),
            (&herb, Chinese, PANIC, Some(5)),
            (&herb, Chinese, COMBUSTION, Some(1)),
            (&mana, Chinese, COMBUSTION, Some(5)),
            (&mana, European, PANIC, Some(15)),
            (&vigor, Chinese, PANIC | COMBUSTION, Some(1)),
            (&grain, European, 0, Some(4)),
            (&share, Chinese, PANIC, Some(8)),
            (&pill, European, 0, Some(1)),
            (&cure, Chinese, 0, Some(20)),
            (&grass, Chinese, 0, None),
        ] {
            let wait = potion_wait(row, race, BadStatus(ailments));
            assert_eq!(
                wait,
                seconds.map(Duration::from_secs),
                "{:?}",
                row.type_ids()
            );
        }
    }

    /// A player with an HP potion in slot 13 and an MP potion in slot 14, connected.
    fn thirsty() -> App {
        let kinds = [(HP, 13, 1), (MP, 14, 2)];
        let rows =
            kinds.map(|(ref_id, _, kind)| (ref_id as i32, potion(1, kind, [120, 0, 120, 0])));
        let tables = Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            ..default()
        };
        let mut inventory = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        for (ref_id, slot, _) in kinds {
            inventory.slots[usize::from(slot)] = Some(InventoryItem {
                slot,
                rent: RentInfo::default(),
                ref_id,
                data: ItemTypeData::Expendable {
                    stack_count: 50,
                    assimilation_prob: None,
                    mag_params: Vec::new(),
                },
            });
        }
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.insert_resource(tables)
            .insert_resource(example_config())
            .init_resource::<Time>()
            .init_resource::<SkillTreeRace>()
            .init_resource::<ItemUseGate>()
            .init_resource::<ActiveCosList>()
            .init_resource::<SystemMessageLog>()
            .add_message::<UseItemRequest>()
            .add_message::<ItemUseResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, (log_item_use_response, dispatch_item_use).chain());
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut().spawn((Player, inventory));
        app
    }

    /// Asks for both potions after so many milliseconds and says which slots
    /// were sent.
    fn drunk_after(app: &mut App, millis: u64) -> Vec<u8> {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_millis(millis));
        for ref_id in [HP, MP] {
            app.world_mut().write_message(UseItemRequest {
                ref_id,
                slot: None,
                target_slot: None,
            });
        }
        app.update();
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        let sent = connections.single(app.world()).unwrap().queued();
        sent.iter().map(|(_, body)| body[0]).collect()
    }

    /// The wait starts with the answer, and only for the kind that was answered.
    #[test]
    fn a_potion_is_not_sent_before_the_wait_is_over() {
        let mut app = thirsty();
        assert_eq!(drunk_after(&mut app, 0), [13, 14]);
        assert_eq!(drunk_after(&mut app, 600), [13, 14]);

        app.world_mut().write_message(ItemUseResponse::Success {
            slot: 13,
            remaining: 49,
            type_id: pack_type_id(3, 3, 1, 1),
        });
        assert_eq!(drunk_after(&mut app, 600), [14]);
        assert_eq!(drunk_after(&mut app, 999), [14]);
        assert_eq!(drunk_after(&mut app, 1), [13, 14]);
        let log = app.world().resource::<SystemMessageLog>();
        assert_eq!(log.iter().count(), 0);
    }

    /// With a horse only, a potion is for the horse and food for nobody.
    #[test]
    fn a_horse_gets_no_food() {
        let cos = |unique_id, kind| CosStatus {
            unique_id,
            ref_id: 0,
            kind,
            name: None,
            hp: 1,
            hp_max: 1,
            local_only: false,
        };
        let mut out = ActiveCosList(vec![cos(1, CosKind::Vehicle)]);
        assert_eq!(cos_to_use_on(&out, false), Ok(1));
        assert!(cos_to_use_on(&out, true).is_err());
        out.0.push(cos(2, CosKind::GrowthPet));
        assert_eq!(
            [false, true].map(|food| cos_to_use_on(&out, food)),
            [Ok(2); 2]
        );
    }

    /// The item-use effect picks its table entry from the ack's own `type_id`,
    /// so the unpack has to be the exact inverse of the pack — a shifted field
    /// would look up the wrong effect for every item rather than failing.
    #[test]
    fn the_type_id_word_round_trips() {
        // one from each family, at the top of each field's range
        for ids in [
            (3u32, 3u32, 1u32, 1u32), // HP potion
            (3, 3, 3, 2),             // COS summon scroll
            (3, 1, 6, 2),             // sword
            (3, 3, 15, 31),           // maxima of TID3 (4b) and TID4 (5b)
            (7, 3, 0, 0),             // maxima of TID1 (3b) and TID2 (2b)
        ] {
            let (a, b, c, d) = ids;
            assert_eq!(unpack_type_id(pack_type_id(a, b, c, d)), ids, "{ids:?}");
        }
    }

    /// The #215 gate must never be silent. Pin the notice's substance rather
    /// than its wording: it has to name the entry (so a player knows the client
    /// is not broken, and what to change) and carry the issue that says why.
    #[test]
    fn the_gated_item_use_notice_explains_itself() {
        assert!(ITEM_USE_DISABLED_NOTICE.contains("item_use_enabled"));
        assert!(ITEM_USE_DISABLED_NOTICE.contains("#215"));
    }

    /// The original has a text for a second horse and none for a scroll during
    /// a teleport: there the player reads the code.
    #[test]
    fn an_item_that_is_refused_says_why() {
        let codes = [0x185C, 0x1869];
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<ItemUseGate>()
            .init_resource::<SystemMessageLog>()
            .add_message::<ItemUseResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, log_item_use_response);
        for code in codes {
            app.world_mut()
                .write_message(ItemUseResponse::Error { code });
        }
        app.update();

        assert_eq!(refusals_told(&mut app), codes.map(Refusal::ItemOperation));
        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<&str> = log.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(lines, ["The server refused this item (code 0x1869)."]);
    }
}
