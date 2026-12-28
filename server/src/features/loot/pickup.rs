//! Picking an item up from the ground: gold, or something for the bag.

use std::f32::consts::TAU;

use bytes::Bytes;
use packets::agent::inventory::{InventoryOperationResult, PlayerPickupAnimation};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::goods::load;
use super::ground::log_gold;
use super::share::{gold_shares, receiver, tell_others};
use crate::features::combat::api as combat;
use crate::features::inventory::api as inventory;
use crate::features::movement::api::{approach, halt};
use crate::held::held_item;
use crate::placed::{Dropped, GroundItem, Owner};
use crate::registrar::Registrar;
use crate::store::{Item, Position, BAG_START};
use crate::tick::Stage;
use crate::walk::{distance, in_world, on_one_floor, span, Walk};
use crate::world::World;

/// The pickups run in the stage after the fight's, so that one that waited
/// behind a swing takes over in the step the swing ends.
pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, step);
}

/// Each step: who is to pick an item up goes for it, until it is in reach or
/// refused. There its walk ends, and its client is told what it has now or why
/// not (0xB034) and then that the action is over (`02 00`), after a refusal too
/// (115 of 115) [V capture, peer vSRO].
fn step(world: &mut World) {
    for (uid, item) in combat::pickers(world) {
        let find = pickable(world, uid, item);
        if find.is_ok_and(|find| walks_to(world, uid, find.position)) {
            continue;
        }
        halt(world, uid);
        if let Err(code) = find.and_then(|find| pick_up(world, uid, item, find)) {
            answer(world, uid, Err(code));
        }
        combat::picked(world, uid);
    }
}

/// The client of the character `uid` is told what it got, or the code of the
/// refusal (0xB034).
pub(super) fn answer(world: &mut World, uid: u32, done: Result<InventoryOperationResult, u16>) {
    let session = world.player(uid).expect("who is told is a player").session;
    world.send(session, inventory::answer(done));
}

/// An item is picked up as soon as it is within 10 units, which ends the walk
/// to it, though that leads to 2 units from it [F OpenVSRO, e404152d5]. The 55
/// walks of vSRO characters to an item ended (0xB023) 4.5 to 9.9 units from it
/// and led to a median 2.0 units from it [V capture, peer vSRO].
pub(super) const PICK_REACH: f32 = 10.0;
pub(super) const PICK_STOP: f32 = 2.0;

/// The slot 0xB034 names for gold (81 of 81 gold pickups)
/// [V capture, peer vSRO].
const GOLD_SLOT: u8 = 0xFE;

// Why a pickup is refused [F OpenVSRO, e404152d5].
/// There is no such item. The vSRO server said so 115 times
/// [V capture, peer vSRO].
const NO_SUCH_ITEM: u16 = 3;
/// It is kept for another player.
pub(super) const KEPT_FOR_ANOTHER: u16 = 0x1812;
/// Nobody picks such an item up.
const NOT_TO_PICK_UP: u16 = 0x1839;
/// It is for a quest or an event, and the character needs no more of it.
const NOT_NEEDED: u16 = 0x1874;
/// The one of those that share it whose turn it is has no room for it.
const NO_ROOM_AT_RECEIVER: u16 = 0x18DA;

/// The item `item`, if the character `uid` may go for it or send its pet, or the code
/// of the refusal. One that its client was not shown is not there for it, nor is one on
/// another floor. The original also refuses more of an item than a character may have
/// (0x1872), which three items of the user's data limit, none of which falls to the
/// ground yet.
pub(super) fn pickable(world: &World, uid: u32, item: u32) -> Result<GroundItem, u16> {
    let player = world.player(uid).expect("a picker is a player");
    let (here, shown) = (player.character.position, world.knows(player.session, item));
    let find = world.ground_item(item);
    let find = find.filter(|find| shown && on_one_floor(here, find.position));
    let find = find.ok_or(NO_SUCH_ITEM)?;
    let row = world.refdata().item(find.what.ref_id());
    if !row.is_some_and(ItemDataRow::can_pick) {
        return Err(NOT_TO_PICK_UP);
    }
    let ref_id = find.what.ref_id();
    if is_for_one(world, ref_id) && !world.wants(uid, ref_id) {
        return Err(NOT_NEEDED);
    }
    Ok(*find)
}

/// Whether the item `ref_id` is for a quest or an event. Such an item nobody
/// shares: it is for the one that it is kept for.
pub(super) fn is_for_one(world: &World, ref_id: u32) -> bool {
    let row = world.refdata().item(ref_id);
    row.is_some_and(ItemDataRow::is_quest_item)
}

/// Whether the character `uid` still has to walk to an item at `there`. It sets
/// out for it if it stands or walks somewhere else, as the vSRO server had one
/// do a median 34 ms after the request [V capture, peer vSRO].
fn walks_to(world: &mut World, uid: u32, there: Position) -> bool {
    let player = world.player(uid).expect("a picker is a player");
    if distance(player.character.position, there) <= PICK_REACH {
        return false;
    }
    if !player.walk.is_some_and(|walk| leads_to(walk, there)) {
        approach(world, uid, there, PICK_STOP);
    }
    true
}

/// Whether an item at `there` is in reach where `walk` ends.
pub(super) fn leads_to(walk: Walk, there: Position) -> bool {
    span(walk.goal, in_world(there)) <= PICK_REACH
}

/// Whether an item of `owner` is kept from the character `uid`: the player it
/// is kept for is in the game and does not share it with `uid`
/// [F OpenVSRO, 3fd41c714].
pub(super) fn is_kept_from(world: &World, uid: u32, owner: Option<Owner>, shared: bool) -> bool {
    let owns = |uid| owner.is_some_and(|owner| world.jid(uid) == Some(owner.jid));
    let sharers = match shared {
        true => world.sharers(uid),
        false => vec![uid],
    };
    let mut players = world.players().map(|(player, _)| player);
    players.any(|player| owns(player) && !sharers.contains(&player))
}

/// The character `uid` picks up `find`, which is `item`, if it may. As from the
/// vSRO server (73 pickups of gold and 28 of items) [V capture, peer vSRO], the
/// clients that know it see it go (0x3016), those that know the character see it
/// bend down (0x3036, facing the item), and its client is told what it has now
/// (0xB034 `01 06`).
///
/// Where characters share what they pick up, another one may get it, whose
/// client is told so then. If it has no room, both are told that
/// [F OpenVSRO, e404152d5]. Nobody shares the goods of a trader.
fn pick_up(world: &mut World, uid: u32, item: u32, find: GroundItem) -> Result<(), u16> {
    let ref_id = find.what.ref_id();
    let is_good = world.refdata().is_trade_good(ref_id);
    let shared = !is_good && !is_for_one(world, ref_id);
    if is_kept_from(world, uid, find.owner, shared) {
        return Err(KEPT_FOR_ANOTHER);
    }
    let player = world.player(uid).expect("a picker is a player");
    let at = player.character.position;
    let receiver = match shared {
        true => receiver(world, uid, at),
        false => uid,
    };
    let got = match find.what {
        Dropped::Gold { amount, .. } => gain(world, receiver, amount, PICKED_UP),
        Dropped::Item(found) if is_good => Some(load(world, uid, found)?),
        Dropped::Item(found) => match stow(world, receiver, found, PICKED_UP) {
            Err(code) if receiver != uid => {
                answer(world, receiver, Err(code));
                return Err(NO_ROOM_AT_RECEIVER);
            }
            done => Some(done?),
        },
    };
    take_away(world, item, find.position, (uid, at));
    if let Some(got) = got {
        answer(world, receiver, Ok(got));
    }
    if let Dropped::Item(found) = find.what {
        if !is_good {
            tell_others(world, receiver, &found);
        }
    }
    Ok(())
}

/// `item`, which lies at `there`, is gone: the clients that know it see it go, and
/// those that know the picker, whose unique id and place these are, see it bend down.
pub(super) fn take_away(world: &mut World, item: u32, there: Position, by: (u32, Position)) {
    for session in world.observers(item) {
        world.hide(session, item);
    }
    world.remove_ground_item(item);
    let (uid, at) = by;
    let bend = PlayerPickupAnimation {
        unique_id: uid,
        rotation: facing(at, there),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::PlayerPickupAnimation(bend));
}

/// The character `uid` gets `amount` gold, with those it shares it with. Their
/// clients are told their gold ahead of everything else (73 gold pickups)
/// [V capture, peer vSRO]. Where it is shared they also show what came in, for
/// none is sent a 0xB034 then [F OpenVSRO, e404152d5]. The item log has what
/// each got, under the number `operation`, where the original's has all of it for `uid`.
pub(super) fn gain(
    world: &mut World,
    uid: u32,
    amount: u32,
    operation: u8,
) -> Option<InventoryOperationResult> {
    let shared = world.sharers(uid).len() > 1;
    for (sharer, share) in gold_shares(world, uid, amount) {
        log_gold(world, operation, sharer, share);
        let player = world.player_mut(sharer).expect("who shares is a player");
        player.character.gold += u64::from(share);
        inventory::tell_gold(world, sharer, shared.into());
    }
    let tail = Bytes::copy_from_slice(&amount.to_le_bytes());
    let slot = GOLD_SLOT;
    (!shared).then_some(InventoryOperationResult::Pickup { slot, tail })
}

/// The item log's number for gold or an item picked up [F OpenVSRO, e404152d5].
pub(super) const PICKED_UP: u8 = 30;

/// `found` goes into the bag of the character `uid`, and into the item log under the
/// number `operation`. What its client is told is the item as it lies there now, a stack
/// with its new count, as the vSRO server told 440 arrows when 70 came to 370
/// [V capture, peer vSRO].
pub(super) fn stow(
    world: &mut World,
    uid: u32,
    mut found: Item,
    operation: u8,
) -> Result<InventoryOperationResult, u16> {
    world.number(&mut found);
    let most = world.refdata().max_stack(found.ref_id);
    let player = world.player_mut(uid).expect("who gets an item is a player");
    let slots = BAG_START..player.character.inventory_size;
    let held = inventory::add(&mut player.character.bag, slots, most, found)?;
    world.log_item(operation, (uid, None), &mut found);
    world.items_changed(uid, found.ref_id, found.count.into());
    let refdata = world.refdata();
    let record = held_item(&held, world);
    let told = record.and_then(|item| InventoryOperationResult::pickup(&item, refdata.items()));
    Ok(told.expect("every item of the itemdata has a record"))
}

/// Which way a character at `from` faces `to`, as 0x3036 carries it: the angle
/// from +x toward +z, -180 to 180 degrees, in whole 255ths of a turn (244 of 244
/// pickups from where the character had stopped) [V capture, peer vSRO].
fn facing(from: Position, to: Position) -> u8 {
    let (a, b) = (in_world(from), in_world(to));
    let turns = (b.z - a.z).atan2(b.x - a.x) / TAU;
    (turns * 255.0) as i32 as u8
}
