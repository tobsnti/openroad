//! The storage of the player's guild, as far as the server has told.
//!
//! Idea: one member at a time has it open, and nobody else gets in until that member closes it. So
//! the window comes with the server's word that it is open (0xB250), and whatever takes the window
//! away closes the storage too (0x7251).
//!
//! The player picks its line at an NPC for guilds (`npc_dialog::guild`). When the NPC agrees, the
//! client asks for the storage (0x7250), and once it is open for what lies there (0x7252)
//! [F OpenVSRO, e404152d5]: its gold (0x3253), its items in parts (0x3255) and the end (0x3254).
//! These usually come in one frame, so the systems that read them are chained.
//!
//! The level of the guild and the right of the member are the server's to check. Its refusals say
//! which of them it was.

use bevy::prelude::*;

use packets::agent::character_data::ItemSection;
use packets::agent::guild_storage::{
    parse_guild_storage_items, GuildStorageCloseRequest, GuildStorageCloseResponse,
    GuildStorageDataBegin, GuildStorageDataChunk, GuildStorageDataEnd, GuildStorageListRequest,
    GuildStorageListResponse, GuildStorageOpenRequest, GuildStorageResponse,
};
use packets::agent::prelude::{InventoryOperationResponse, InventoryOperationResult};
use packets::hexdump;

use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState, OpenGuildStorage};
use crate::plugins::hud::storage::model::STORAGE_SLOTS_PER_PAGE;
use crate::plugins::hud::storage::view::ShownItem;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// "At the moment guild member %s is using guild storage, so it cannot be
/// opened." — the original formats exactly this key with the name the 0xB250
/// in-use arm carries (`textuisystem.txt:1423`).
pub const IN_USE_KEY: &str = "UIIT_MSG_GUILD_WAREHOUSE_USE";
pub const IN_USE_FALLBACK: &str =
    "At the moment guild member %s is using guild storage, so it cannot be opened.";

/// The server has the storage open for this character already.
const STORAGE_OPEN_ALREADY: u16 = 0x4C47;

/// The 0x3255 chunks between a 0x3253 begin and its 0x3254 end.
#[derive(Resource, Default)]
pub struct GuildStorageDataBuffer(pub Vec<u8>);

#[derive(Clone, Debug, PartialEq)]
pub struct GuildStorageSession {
    /// The NPC it is open at, which every request about it names.
    pub npc: Entity,
    pub npc_id: u32,
}

/// The guild warehouse as the server last described it, and what the window in
/// `ui.rs` renders (#185, #190).
#[derive(Resource, Default)]
pub struct GuildStorageState {
    /// Where the player asked for the storage, until the server answers.
    pub asked: Option<GuildStorageSession>,
    /// Where it is open. The window is there as long as this is.
    pub session: Option<GuildStorageSession>,
    /// Slots + the guild account's gold, mirrored ONLY from server packets,
    /// reusing [`Inventory`] exactly like the personal warehouse does.
    pub items: Inventory,
    /// The item stream arrived for this session.
    pub synced: bool,
    /// Which page of [`STORAGE_SLOTS_PER_PAGE`] the window shows. Lives in the
    /// model, not the window, so a rebuild (every arriving 0x3254) keeps it.
    pub active_page: u8,
    /// What the cells of the page in view show, ready to show: kept by `view::refresh_shown`, as
    /// `StorageState::cells` is for the account's storage.
    pub cells: Vec<Option<ShownItem>>,
}

impl GuildStorageState {
    /// Pages the mirrored contents need, never fewer than one — an empty
    /// warehouse still shows page 1 rather than no page at all.
    pub fn page_count(&self) -> u8 {
        let slots = self.items.size();
        slots.div_ceil(STORAGE_SLOTS_PER_PAGE).max(1)
    }

    /// The window goes, and the next member gets in.
    pub fn close(&mut self, out: &NetOut) {
        if let Some(session) = self.session.take() {
            self.synced = false;
            release(out, session.npc_id);
        }
    }
}

/// 0x7251: the storage is not open for this character any longer.
fn release(out: &NetOut, npc_unique_id: u32) {
    info!("guild storage: closing (0x7251) at npc {npc_unique_id}");
    out.send(GuildStorageCloseRequest { npc_unique_id });
}

/// The NPC agreed to open the storage, so the client asks the server for it (0x7250).
pub fn open_guild_storage(
    mut requests: MessageReader<OpenGuildStorage>,
    npcs: Query<&NetworkId>,
    out: NetOut,
    mut state: ResMut<GuildStorageState>,
) {
    for &OpenGuildStorage { npc } in requests.read() {
        let Ok(&NetworkId(npc_id)) = npcs.get(npc) else {
            continue;
        };
        info!("guild storage: opening (0x7250) at npc {npc_id}");
        state.asked = Some(GuildStorageSession { npc, npc_id });
        out.send(GuildStorageOpenRequest {
            npc_unique_id: npc_id,
        });
    }
}

/// 0xB250: the storage is open, or it is not and the talk ends [F OpenVSRO, 3fd41c714]. An open
/// one shows its window next to the inventory, and the client asks for what lies there.
///
/// The server may still have the storage open for this character though the window is gone, as a
/// teleport closes nothing. That it closes then, and the next try succeeds, is **ours**.
#[allow(clippy::too_many_arguments)]
pub fn on_guild_storage_response(
    mut reader: MessageReader<GuildStorageResponse>,
    tables: Res<Tables>,
    ids: Query<&NetworkId>,
    out: NetOut,
    mut state: ResMut<GuildStorageState>,
    mut dialog: ResMut<NpcDialogState>,
    mut inventory: ResMut<InventoryState>,
    mut log: ResMut<SystemMessageLog>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        let Some(asked) = state.asked.take() else {
            debug!("guild storage: 0xB250 that nobody waits for: {msg:?}");
            continue;
        };
        let npc_id = asked.npc_id;
        if msg.is_success() {
            if dialog.npc() != Some(asked.npc) {
                // the player left while the answer was on its way
                release(&out, npc_id);
                continue;
            }
            *state = GuildStorageState {
                session: Some(asked),
                ..default()
            };
            inventory.open = true;
            info!("guild storage: requesting contents (0x7252) at npc {npc_id}");
            out.send(GuildStorageListRequest {
                npc_unique_id: npc_id,
            });
            continue;
        }
        warn!("guild storage: refused: {msg:?}");
        match msg.lock_holder() {
            Some(holder) => {
                let row = tables.ui_strings.get_or(IN_USE_KEY, IN_USE_FALLBACK);
                log.tell(format_template(row, &[holder]));
            }
            None => {
                refusals.write_batch(msg.error_code.map(Refusal::Guild));
            }
        }
        if msg.error_code == Some(STORAGE_OPEN_ALREADY) {
            release(&out, npc_id);
        }
        end_talk(&out, &ids, &mut dialog);
    }
}

/// 0xB251: the answer to a close (0x7251). The window is gone by then, so there is only a refusal
/// to tell.
pub fn on_guild_storage_closed(
    mut reader: MessageReader<GuildStorageCloseResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        refusals.write_batch(msg.error_code.map(Refusal::Guild));
    }
}

/// 0xB252: the server does not send what lies in the storage. The original does nothing with it.
/// Here the storage closes and the talk ends (**ours**): otherwise an empty window would keep
/// everyone else out.
pub fn on_guild_storage_list_refused(
    mut reader: MessageReader<GuildStorageListResponse>,
    ids: Query<&NetworkId>,
    out: NetOut,
    mut state: ResMut<GuildStorageState>,
    mut dialog: ResMut<NpcDialogState>,
    mut refusals: MessageWriter<Refusal>,
) {
    for msg in reader.read() {
        let Some(code) = msg.error_code else {
            continue;
        };
        refusals.write(Refusal::Guild(code));
        state.close(&out);
        end_talk(&out, &ids, &mut dialog);
    }
}

/// 0x3253 — the stream begins and carries the guild account's gold.
pub fn on_guild_storage_begin(
    mut reader: MessageReader<GuildStorageDataBegin>,
    mut state: ResMut<GuildStorageState>,
    mut buffer: ResMut<GuildStorageDataBuffer>,
) {
    for msg in reader.read() {
        info!("guild storage: data begin (0x3253), gold {}", msg.gold);
        if !msg.tail.is_empty() {
            debug!(
                "guild storage: 0x3253 has an unexpected tail {} — capture for decode",
                hexdump(&msg.tail, 24)
            );
        }
        state.items.gold = msg.gold;
        buffer.0.clear();
    }
}

/// 0x3255 — accumulate; the item section can span several packets.
pub fn on_guild_storage_chunk(
    mut reader: MessageReader<GuildStorageDataChunk>,
    mut buffer: ResMut<GuildStorageDataBuffer>,
) {
    for msg in reader.read() {
        buffer.0.extend_from_slice(&msg.raw);
    }
}

/// 0x3254 — the accumulated chunks are complete: parse the item section.
pub fn on_guild_storage_end(
    mut reader: MessageReader<GuildStorageDataEnd>,
    tables: Res<Tables>,
    mut state: ResMut<GuildStorageState>,
    mut buffer: ResMut<GuildStorageDataBuffer>,
) {
    let item_data = &tables.item_data;
    for _ in reader.read() {
        let raw = std::mem::take(&mut buffer.0);
        if raw.is_empty() {
            warn!("guild storage: 0x3254 end with no 0x3255 chunks — storage stays unsynced");
            continue;
        }
        match parse_guild_storage_items(&raw, &*item_data) {
            Ok(ItemSection {
                size,
                items,
                stopped_at,
            }) => {
                info!(
                    "guild storage: data end (0x3254) — size {size}, {} items",
                    items.len()
                );
                if let Some(stop) = stopped_at {
                    warn!(
                        "guild storage: list cut short at record {} (ref {}) — the records \
                         behind it are not shown; capture for decode",
                        stop.index, stop.ref_id
                    );
                }
                let gold = state.items.gold;
                let mut slots = vec![None; size as usize];
                for item in items {
                    let index = item.slot as usize;
                    if index >= slots.len() {
                        slots.resize(index + 1, None);
                    }
                    slots[index] = Some(item);
                }
                state.items = Inventory {
                    slots,
                    avatar_slots: Vec::new(),
                    gold,
                };
                state.synced = true;
            }
            Err(e) => warn!(
                "guild storage: item section parse failed ({e:?}) — {} bytes: {} — capture for decode",
                raw.len(),
                hexdump(&raw, 64)
            ),
        }
    }
}

/// The storage closes with the talk: the player walked away, or picked another target.
pub fn close_guild_storage_with_dialog(
    dialog: Res<NpcDialogState>,
    out: NetOut,
    mut state: ResMut<GuildStorageState>,
) {
    let open_at = state.session.as_ref().map(|session| session.npc);
    if open_at.is_some() && dialog.npc() != open_at {
        state.close(&out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::hud::npc_dialog::model::{DialogPage, GUILD};
    use packets::agent::guild_storage::GUILD_STORAGE_IN_USE;
    use std::net::TcpStream;

    const OPENED: GuildStorageResponse = GuildStorageResponse {
        result: 1,
        error_code: None,
        holder_name: None,
    };

    /// The NPC with the unique id 7 has agreed to open the storage, and the client has asked the
    /// server for it. The stream is the other end of the connection.
    fn asked() -> (App, TcpStream) {
        let (connection, peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        let read = (
            open_guild_storage,
            on_guild_storage_response,
            on_guild_storage_list_refused,
            close_guild_storage_with_dialog,
        );
        app.init_resource::<GuildStorageState>()
            .init_resource::<InventoryState>()
            .init_resource::<SystemMessageLog>()
            .init_resource::<Tables>()
            .add_message::<OpenGuildStorage>()
            .add_message::<GuildStorageResponse>()
            .add_message::<GuildStorageListResponse>()
            .add_message::<Refusal>()
            .add_systems(Update, read.chain());
        app.world_mut().spawn((connection, AgentConnection));
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![GUILD],
        });
        app.world_mut().write_message(OpenGuildStorage { npc });
        app.update();
        assert_eq!(sent(&mut app), [0x7250]);
        (app, peer)
    }

    fn answer(app: &mut App, answer: GuildStorageResponse) {
        app.world_mut().write_message(answer);
        app.update();
    }

    /// What went out since the last look. Each of it names the NPC.
    fn sent(app: &mut App) -> Vec<u16> {
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        let queued = connections.single(app.world()).expect("one").queued();
        let to_npc = |(_, body): &(u16, Vec<u8>)| body[..] == [7, 0, 0, 0];
        assert!(queued.iter().all(to_npc), "{queued:?}");
        queued.into_iter().map(|(opcode, _)| opcode).collect()
    }

    fn is_open(app: &App) -> bool {
        app.world()
            .resource::<GuildStorageState>()
            .session
            .is_some()
    }

    #[test]
    fn the_storage_is_open_from_the_servers_word_to_the_end_of_the_talk() {
        let (mut app, _peer) = asked();
        assert!(!is_open(&app));

        answer(&mut app, OPENED);
        assert!(is_open(&app));
        assert_eq!(sent(&mut app), [0x7252]);

        app.insert_resource(NpcDialogState::Closed);
        app.update();
        assert!(!is_open(&app));
        assert_eq!(sent(&mut app), [0x7251]);
    }

    #[test]
    fn a_storage_that_opens_after_the_talk_closes_again() {
        let (mut app, _peer) = asked();
        app.insert_resource(NpcDialogState::Closed);
        answer(&mut app, OPENED);
        assert!(!is_open(&app));
        assert_eq!(sent(&mut app), [0x7251]);
    }

    /// The storage that is still open from an earlier talk closes, so that the next try succeeds.
    #[test]
    fn a_refusal_ends_the_talk() {
        for (code, goes_out) in [
            (0x4C4A, vec![0x704B]),
            (STORAGE_OPEN_ALREADY, vec![0x7251, 0x704B]),
        ] {
            let (mut app, _peer) = asked();
            let refused = GuildStorageResponse {
                result: 2,
                error_code: Some(code),
                holder_name: None,
            };
            answer(&mut app, refused);
            assert_eq!(sent(&mut app), goes_out, "{code:#06x}");
            let world = app.world_mut();
            assert_eq!(
                *world.resource::<NpcDialogState>(),
                NpcDialogState::Closed,
                "{code:#06x}"
            );
            let mut refusals = world.resource_mut::<Messages<Refusal>>();
            let told: Vec<Refusal> = refusals.drain().collect();
            assert_eq!(told, [Refusal::Guild(code)]);
        }
    }

    #[test]
    fn the_player_reads_who_has_the_storage_open() {
        let (mut app, _peer) = asked();
        let in_use = GuildStorageResponse {
            result: 2,
            error_code: Some(GUILD_STORAGE_IN_USE),
            holder_name: Some("Grunt".into()),
        };
        answer(&mut app, in_use);
        let log = app.world().resource::<SystemMessageLog>();
        let lines: Vec<&str> = log.iter().map(|line| line.text.as_str()).collect();
        let line =
            "At the moment guild member Grunt is using guild storage, so it cannot be opened.";
        assert_eq!(lines, [line]);
    }

    #[test]
    fn a_storage_whose_contents_the_server_refuses_closes() {
        let (mut app, _peer) = asked();
        answer(&mut app, OPENED);
        assert_eq!(sent(&mut app), [0x7252]);

        let refused = GuildStorageListResponse::of(Err(0x4C49));
        app.world_mut().write_message(refused);
        app.update();
        assert!(!is_open(&app));
        assert_eq!(sent(&mut app), [0x7251, 0x704B]);
    }

    /// The 0x3255 chunks are meaningless alone. Drive the real systems in
    /// their registered order with a section split across two packets: an
    /// unordered (or unbuffered) consumer decodes "0 bytes" here — the exact
    /// defect `docs/net-storage-0x3047-0x3049.md:162-165` records for the
    /// personal family.
    #[test]
    fn the_guild_item_stream_is_buffered_across_chunks_before_it_parses() {
        use bytes::Bytes;

        let mut app = App::new();
        app.add_message::<GuildStorageDataBegin>()
            .add_message::<GuildStorageDataChunk>()
            .add_message::<GuildStorageDataEnd>()
            .init_resource::<GuildStorageState>()
            .init_resource::<GuildStorageDataBuffer>()
            .init_resource::<crate::plugins::textdata::Tables>()
            .add_systems(
                Update,
                (
                    on_guild_storage_begin,
                    on_guild_storage_chunk,
                    on_guild_storage_end,
                )
                    .chain(),
            );

        app.world_mut().write_message(GuildStorageDataBegin {
            gold: 1000,
            tail: Bytes::new(),
        });
        // capacity 60, count 0 — split so the end marker cannot parse a
        // complete section from either half on its own
        app.world_mut().write_message(GuildStorageDataChunk {
            raw: Bytes::from_static(&[60]),
        });
        app.world_mut().write_message(GuildStorageDataChunk {
            raw: Bytes::from_static(&[0]),
        });
        app.world_mut().write_message(GuildStorageDataEnd);
        app.update();

        let state = app.world().resource::<GuildStorageState>();
        assert!(state.synced, "the section parsed from the joined chunks");
        assert_eq!(state.items.size(), 60);
        assert_eq!(state.items.gold, 1000, "0x3253 carries the guild gold");
        assert!(
            app.world()
                .resource::<GuildStorageDataBuffer>()
                .0
                .is_empty(),
            "the buffer is consumed, so a second stream cannot inherit it"
        );
    }
}

/// Apply the guild-warehouse acks (0xB034 ops 29/30/31) to the mirror.
///
/// The ack is authoritative, not the request: nothing moves on send. Ops 32/33
/// (gold) are not applied here — the money button is a later slice, and the
/// player's own total comes from 0x304E, which is the double-booking trap the
/// personal warehouse already paid for once.
pub fn on_guild_storage_operation(
    mut reader: MessageReader<InventoryOperationResponse>,
    mut state: ResMut<GuildStorageState>,
    mut inventories: Query<&mut Inventory, With<Player>>,
    tables: Res<Tables>,
) {
    let item_data = &tables.item_data;
    for msg in reader.read() {
        let Some(operation) = &msg.operation else {
            continue;
        };
        match *operation {
            InventoryOperationResult::GuildStorageToGuildStorage {
                source,
                target,
                amount,
            } => {
                debug!("guild storage: moved {source} -> {target} (x{amount})");
                state.items.shift(source, target, amount, item_data);
            }
            InventoryOperationResult::InventoryToGuildStorage { source, target } => {
                let Ok(mut inventory) = inventories.single_mut() else {
                    continue;
                };
                let Some(mut item) = inventory
                    .slots
                    .get_mut(source as usize)
                    .and_then(|slot| slot.take())
                else {
                    warn!("guild storage: deposit ack for an empty inventory slot {source}");
                    continue;
                };
                debug!("guild storage: deposited slot {source} -> guild {target}");
                item.slot = target;
                state.items.place(item);
            }
            InventoryOperationResult::GuildStorageToInventory { source, target } => {
                let Some(mut item) = state
                    .items
                    .slots
                    .get_mut(source as usize)
                    .and_then(|slot| slot.take())
                else {
                    warn!("guild storage: withdraw ack for an empty guild slot {source}");
                    continue;
                };
                debug!("guild storage: withdrew guild {source} -> slot {target}");
                item.slot = target;
                for mut inventory in inventories.iter_mut() {
                    inventory.gain_item(item.clone());
                }
            }
            // Gold: the ack's amount is authoritative for the GUILD total
            // only. The player's own total is NOT touched here — the server
            // sends the authoritative new value in a 0x304E alongside, and
            // subtracting on top of it double-counted the move until a relog.
            // That trap is the personal warehouse's, already paid for once.
            InventoryOperationResult::InventoryGoldToGuildStorage { amount } => {
                debug!("guild storage: deposited {amount} gold (player total via 0x304E)");
                state.items.gold = state.items.gold.saturating_add(amount);
            }
            InventoryOperationResult::GuildStorageGoldToInventory { amount } => {
                debug!("guild storage: withdrew {amount} gold (player total via 0x304E)");
                state.items.gold = state.items.gold.saturating_sub(amount);
            }
            _ => {}
        }
    }
}
