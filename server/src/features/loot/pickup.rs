//! Picking an item up from the ground. For now such an item is a pile of gold.

use std::f32::consts::TAU;

use bytes::Bytes;
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::{InventoryOperationResult, PlayerPickupAnimation};
use packets::Packet;

use crate::features::combat::api as combat;
use crate::features::inventory::api as inventory;
use crate::features::movement::api::{approach, halt};
use crate::placed::{GroundItem, Owner};
use crate::registrar::Registrar;
use crate::store::Position;
use crate::tick::Stage;
use crate::walk::{distance, in_world, Point};
use crate::world::World;

/// The pickups run in the stage after the fight's, so that one that waited
/// behind a swing takes over in the step the swing ends.
pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, step);
}

/// Each step: who is to pick an item up goes for it, until it is in reach or
/// refused. There its walk ends, and its client is told what it picked up or why
/// it did not (0xB034) and then that the action is over (`02 00`), after a
/// refusal too (115 of 115) [V capture, peer vSRO].
fn step(world: &mut World) {
    for (uid, item) in combat::pickers(world) {
        let find = pickable(world, uid, item);
        if find.is_ok_and(|find| walks_to(world, uid, find.position)) {
            continue;
        }
        halt(world, uid);
        let done = find.and_then(|find| pick_up(world, uid, item, find));
        let session = world.player(uid).expect("a picker is a player").session;
        world.send(session, inventory::answer(done));
        combat::picked(world, uid);
    }
}

/// An item is picked up as soon as it is within 10 units, which ends the walk
/// to it, though that leads to 2 units from it [F OpenVSRO, e404152d5]. The 55
/// walks of vSRO characters to an item ended (0xB023) 4.5 to 9.9 units from it
/// and led to a median 2.0 units from it [V capture, peer vSRO].
const PICK_REACH: f32 = 10.0;
const PICK_STOP: f32 = 2.0;

/// The slot 0xB034 names for gold (81 of 81 gold pickups)
/// [V capture, peer vSRO].
const GOLD_SLOT: u8 = 0xFE;

// Why a pickup is refused [F OpenVSRO, 3fd41c714].
/// There is no such item. The vSRO server said so 115 times
/// [V capture, peer vSRO].
const NO_SUCH_ITEM: u16 = 3;
/// It is kept for another player.
const KEPT_FOR_ANOTHER: u16 = 0x1812;

/// The item `item`, if the character `uid` may go for it, or the code of the
/// refusal. One that its client was not shown is not there for it.
fn pickable(world: &World, uid: u32, item: u32) -> Result<GroundItem, u16> {
    let session = world.player(uid).expect("a picker is a player").session;
    let shown = world.knows(session, item);
    let find = world.ground_item(item).filter(|_| shown);
    find.copied().ok_or(NO_SUCH_ITEM)
}

/// Whether the character `uid` still has to walk to an item at `there`. It sets
/// out for it if it stands or walks somewhere else, as the vSRO server had one
/// do a median 34 ms after the request [V capture, peer vSRO].
fn walks_to(world: &mut World, uid: u32, there: Position) -> bool {
    let player = world.player(uid).expect("a picker is a player");
    if distance(player.character.position, there) <= PICK_REACH {
        return false;
    }
    let goal = in_world(there);
    let in_reach = |to: Point| (to.x - goal.x).hypot(to.z - goal.z) <= PICK_REACH;
    if !player.walk.is_some_and(|walk| in_reach(walk.to)) {
        approach(world, uid, there, PICK_STOP);
    }
    true
}

/// Whether an item of `owner` is kept from the character `uid`: it is another
/// player's, who is in the game [F OpenVSRO, 3fd41c714]. The original also
/// lets the owner's party have it if that shares its items.
fn is_kept_from(world: &World, uid: u32, owner: Option<Owner>) -> bool {
    let owns = |uid| owner.is_some_and(|owner| world.jid(uid) == Some(owner.jid));
    !owns(uid) && world.players().any(|(other, _)| owns(other))
}

/// Character `uid` picks up the gold of pile `item`, if it may. As from the vSRO
/// server (73 gold pickups) [V capture, peer vSRO], its client is told the new
/// total (0x304E 1) first; the clients that know the pile see it go (0x3016),
/// those that know the character see it bend down (0x3036, facing the pile), and
/// its client is told the pickup (0xB034 `01 06 FE <amount>`), which this
/// returns.
fn pick_up(
    world: &mut World,
    uid: u32,
    item: u32,
    pile: GroundItem,
) -> Result<InventoryOperationResult, u16> {
    if is_kept_from(world, uid, pile.owner) {
        return Err(KEPT_FOR_ANOTHER);
    }
    let player = world.player_mut(uid).expect("a picker is a player");
    player.character.gold += u64::from(pile.amount);
    let character = &player.character;
    let (session, gold, here) = (player.session, character.gold, character.position);
    let total = CharacterPointsUpdate::Gold {
        amount: gold,
        display: 0,
    };
    world.send(session, Packet::CharacterPointsUpdate(total));
    for session in world.observers(item) {
        world.hide(session, item);
    }
    world.remove_ground_item(item);
    let bend = PlayerPickupAnimation {
        unique_id: uid,
        rotation: facing(here, pile.position),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::PlayerPickupAnimation(bend));
    Ok(InventoryOperationResult::Pickup {
        slot: GOLD_SLOT,
        tail: Bytes::copy_from_slice(&pile.amount.to_le_bytes()),
    })
}

/// Which way a character at `from` faces `to`, as 0x3036 carries it: the angle
/// from +x toward +z, -180 to 180 degrees, in whole 255ths of a turn (244 of 244
/// pickups from where the character had stopped) [V capture, peer vSRO].
fn facing(from: Position, to: Position) -> u8 {
    let (a, b) = (in_world(from), in_world(to));
    let turns = (b.z - a.z).atan2(b.x - a.x) / TAU;
    (turns * 255.0) as i32 as u8
}
