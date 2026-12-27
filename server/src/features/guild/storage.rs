//! The storage of a guild, from level 2 on: gold and items for all members that
//! have the right for it. One at a time has it open. It asks for it at an NPC
//! for guilds (0x7250), its client for what lies there (0x7252), and items and
//! gold go in and out (0x7034 ops 29 to 33) by the rules of every storage
//! ([`Stored`]), until it closes it (0x7251).
//!
//! Idea: who has the storage open is a part of the guild ([`Holder`]). Nobody
//! else changes what lies there, so its client shows what is there. Meanwhile
//! the guild cannot be disbanded, and that member neither goes nor loses the
//! right.
//!
//! The checks, their order and their codes are the original's
//! [F OpenVSRO, 3fd41c714]. No frame of it is on record.

use bytes::Bytes;
use packets::agent::guild::GuildMember;
use packets::agent::guild_storage::{
    GuildStorageCloseRequest, GuildStorageCloseResponse, GuildStorageDataBegin,
    GuildStorageDataChunk, GuildStorageDataEnd, GuildStorageListRequest, GuildStorageListResponse,
    GuildStorageOpenRequest, GuildStorageResponse,
};
use packets::agent::inventory::{
    GuildStorageGoldPutRequest, GuildStorageGoldTakeRequest, GuildStorageMoveRequest,
    GuildStoragePutRequest, GuildStorageTakeRequest, InventoryOperationResult,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::codes::*;
use super::found::GUILD_OPTION;
use super::level::Level;
use super::roster::{guild, guild_mut, guild_of, Guild};
use crate::features::inventory::api::{operation, stored_items, Stored};
use crate::registrar::{Phases, Registrar};
use crate::store::Storage;
use crate::talk::counter;
use crate::world::{Reason, SessionId, World};

/// The storage in the item log, for gold with the original's numbers
/// [F OpenVSRO, 3fd41c714].
const GOLD_IN: u8 = 29;
const GOLD_OUT: u8 = 39;
/// Those for items are ours, as none of the original is known for them. It gives
/// these two to nothing [F OpenVSRO, e404152d5].
const ITEM_IN: u8 = 254;
const ITEM_OUT: u8 = 255;

pub(super) fn register(r: &mut Registrar) {
    r.handle(open, Phases::GAME);
    r.handle(list, Phases::GAME);
    r.handle(close, Phases::GAME);
    r.on_leave(leaves);
    operation(r, rearrange);
    operation(r, put);
    operation(r, take);
    operation(r, put_gold);
    operation(r, take_gold);
}

/// The member that has the storage open.
#[derive(Clone)]
pub(super) struct Holder {
    /// The character's id in the store.
    character: u32,
    /// Whether its client was sent what lies there. Before that nothing moves.
    sent: bool,
}

impl Guild {
    /// The member that has the storage open.
    pub fn holder(&self) -> Option<&GuildMember> {
        let holder = self.open_to.as_ref()?;
        let mut members = self.members.iter();
        members.find(|m| m.member_id == holder.character)
    }

    /// Whether the member at `place` has the storage open.
    pub fn is_holder(&self, place: usize) -> bool {
        let holder = self.holder();
        holder.is_some_and(|m| m.member_id == self.members[place].member_id)
    }

    fn slots(&self) -> u8 {
        Level::of(self.level).storage
    }
}

/// The storage of the guild that a character is in.
struct OfGuild;

impl Stored for OfGuild {
    const OPTION: u8 = GUILD_OPTION;

    fn opened(world: &World, uid: u32) -> Option<&Storage> {
        let (number, place) = guild_of(world, uid)?;
        let guild = guild(world, number);
        let sent = guild.open_to.as_ref()?.sent;
        (sent && guild.is_holder(place)).then_some(&guild.storage)
    }

    fn opened_mut(world: &mut World, uid: u32) -> Option<&mut Storage> {
        let (number, _) = guild_of(world, uid)?;
        Some(&mut guild_mut(world, number).storage)
    }

    fn size(world: &World, uid: u32) -> u8 {
        guild_of(world, uid).map_or(0, |(number, _)| guild(world, number).slots())
    }

    /// Half of the KeepingFee of each piece. What may not change hands does not
    /// go in, and neither does what is for a quest.
    fn fee(item: &ItemDataRow, count: u16) -> Option<u64> {
        let takes = item.can_be_stored_by_guild() && item.can_trade() && !item.is_quest_item();
        let fee = u64::from(count) * item.keeping_fee() / 2;
        takes.then_some(fee)
    }
}

/// The guild of the character `uid`, which is at the NPC for guilds `npc`, and
/// its place in it. The guild has a storage.
fn at_storage(world: &World, uid: u32, npc: u32) -> Result<(u32, usize), u16> {
    if counter(world, uid, npc, GUILD_OPTION).is_err() {
        return Err(WRONG_NPC);
    }
    let (number, place) = guild_of(world, uid).ok_or(NOT_IN_A_GUILD)?;
    let has_storage = guild(world, number).slots() > 0;
    has_storage
        .then_some((number, place))
        .ok_or(TOO_LOW_FOR_STORAGE)
}

/// [`at_storage`] of a member that has the right for it.
fn with_right(world: &World, uid: u32, npc: u32) -> Result<(u32, usize), u16> {
    let (number, place) = at_storage(world, uid, npc)?;
    let rights = guild(world, number).rights(place);
    rights
        .can_use_storage()
        .then_some((number, place))
        .ok_or(PERMISSION_DENIED)
}

/// 0x7250. Who comes too late is told which member has the storage open.
fn open(
    world: &mut World,
    session: SessionId,
    request: GuildStorageOpenRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let refused = hold(world, uid, request.npc_unique_id).err();
    let (error_code, holder_name) = refused.unzip();
    let answer = GuildStorageResponse {
        result: if error_code.is_none() { 1 } else { 2 },
        error_code,
        holder_name: holder_name.flatten(),
    };
    world.send(session, Packet::GuildStorageResponse(answer));
    Ok(())
}

/// The character `uid` has the storage open from now on. A refusal is its code,
/// and for [`STORAGE_IN_USE`] the name of the member that has it open.
fn hold(world: &mut World, uid: u32, npc: u32) -> Result<(), (u16, Option<String>)> {
    let (number, place) = with_right(world, uid, npc).map_err(|code| (code, None))?;
    let guild = guild(world, number);
    if guild.is_holder(place) {
        return Err((STORAGE_OPEN_ALREADY, None));
    }
    if let Some(holder) = guild.holder() {
        return Err((STORAGE_IN_USE, Some(holder.name.clone())));
    }
    let character = guild.members[place].member_id;
    guild_mut(world, number).open_to = Some(Holder {
        character,
        sent: false,
    });
    Ok(())
}

/// 0x7252, which the client sends by itself when the storage is open: its gold
/// (0x3253), its items (0x3255) and the end (0x3254), once.
fn list(
    world: &mut World,
    session: SessionId,
    request: GuildStorageListRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let number = match at_storage(world, uid, request.npc_unique_id) {
        Ok((number, place)) if guild(world, number).is_holder(place) => number,
        refused => {
            let code = refused.err().unwrap_or(STORAGE_NOT_OPEN);
            let answer = GuildStorageListResponse::of(Err(code));
            world.send(session, Packet::GuildStorageListResponse(answer));
            return Ok(());
        }
    };
    if OfGuild::opened(world, uid).is_some() {
        return Ok(());
    }
    let guild = guild(world, number);
    let (storage, slots) = (guild.storage.clone(), guild.slots());
    let Some(raw) = stored_items(world, session, "guild storage", &storage, slots) else {
        return Ok(());
    };
    let holder = guild_mut(world, number).open_to.as_mut();
    holder.expect("it is the holder").sent = true;
    let begin = GuildStorageDataBegin {
        gold: storage.gold,
        tail: Bytes::new(),
    };
    world.send(session, Packet::GuildStorageDataBegin(begin));
    let chunk = GuildStorageDataChunk { raw };
    world.send(session, Packet::GuildStorageDataChunk(chunk));
    world.send(session, Packet::GuildStorageDataEnd(GuildStorageDataEnd));
    Ok(())
}

/// 0x7251. Who has the storage open may close it wherever it is, which is ours:
/// the original wants it to be at the NPC still, and else nobody could open the
/// storage until it logs out. Who does not have it open is told so in the answer
/// to an opening.
fn close(
    world: &mut World,
    session: SessionId,
    request: GuildStorageCloseRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let outcome = if let_go(world, uid) {
        Ok(())
    } else {
        with_right(world, uid, request.npc_unique_id).and(Err(STORAGE_NOT_OPEN))
    };
    let answer = if outcome == Err(STORAGE_NOT_OPEN) {
        Packet::GuildStorageResponse(GuildStorageResponse {
            result: 2,
            error_code: outcome.err(),
            holder_name: None,
        })
    } else {
        Packet::GuildStorageCloseResponse(GuildStorageCloseResponse::of(outcome))
    };
    world.send(session, answer);
    Ok(())
}

/// The character `uid` does not have the storage open any more. Whether it had.
fn let_go(world: &mut World, uid: u32) -> bool {
    let Some((number, place)) = guild_of(world, uid) else {
        return false;
    };
    let had = guild(world, number).is_holder(place);
    if had {
        guild_mut(world, number).open_to = None;
    }
    had
}

/// Whose session ends does not have the storage open any more. Who teleports or
/// dies still has.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_none() {
        let_go(world, uid);
    }
}

/// The character `uid` and the guild whose storage it has open.
fn with_guild(world: &World, uid: u32) -> (u32, u32) {
    let (number, _) = guild_of(world, uid).expect("it has its storage open");
    (uid, number)
}

fn rearrange(
    world: &mut World,
    uid: u32,
    GuildStorageMoveRequest(request): GuildStorageMoveRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = OfGuild::rearrange(world, uid, &request)?;
    Ok(InventoryOperationResult::GuildStorageToGuildStorage {
        source: request.source,
        target: request.target,
        amount,
    })
}

fn put(
    world: &mut World,
    uid: u32,
    GuildStoragePutRequest(request): GuildStoragePutRequest,
) -> Result<InventoryOperationResult, u16> {
    let mut item = OfGuild::put(world, uid, &request)?;
    world.log_item_of_guild(ITEM_IN, with_guild(world, uid), &mut item);
    let (source, target) = (request.source, item.slot);
    Ok(InventoryOperationResult::InventoryToGuildStorage { source, target })
}

fn take(
    world: &mut World,
    uid: u32,
    GuildStorageTakeRequest(request): GuildStorageTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let mut item = OfGuild::take(world, uid, &request)?;
    world.log_item_of_guild(ITEM_OUT, with_guild(world, uid), &mut item);
    let (source, target) = (request.source, item.slot);
    Ok(InventoryOperationResult::GuildStorageToInventory { source, target })
}

fn put_gold(
    world: &mut World,
    uid: u32,
    GuildStorageGoldPutRequest(request): GuildStorageGoldPutRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = OfGuild::put_gold(world, uid, request.amount)?;
    world.log_gold_of_guild(GOLD_IN, with_guild(world, uid), amount);
    Ok(InventoryOperationResult::InventoryGoldToGuildStorage { amount })
}

fn take_gold(
    world: &mut World,
    uid: u32,
    GuildStorageGoldTakeRequest(request): GuildStorageGoldTakeRequest,
) -> Result<InventoryOperationResult, u16> {
    let amount = OfGuild::take_gold(world, uid, request.amount)?;
    world.log_gold_of_guild(GOLD_OUT, with_guild(world, uid), amount);
    Ok(InventoryOperationResult::GuildStorageGoldToInventory { amount })
}
