//! Picking an item up from the ground. For now such an item is a pile of gold.

use std::f32::consts::TAU;

use bytes::Bytes;
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::{InventoryOperationResult, PlayerPickupAnimation};
use packets::Packet;

use crate::features::combat::api as combat;
use crate::features::inventory::api as inventory;
use crate::features::movement::api::approach;
use crate::placed::{GroundItem, Owner};
use crate::registrar::Registrar;
use crate::store::Position;
use crate::tick::Stage;
use crate::walk::{distance, in_world};
use crate::world::World;

/// The pickups run in the stage after the fight's, so that one that waited
/// behind a swing takes over in the step the swing ends.
pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, step);
}

/// Each step: who is to pick an item up goes for it, until it has the item or
/// is refused it. Its client is told which (0xB034) and then that the action
/// is over (`02 00`), after a refusal too (115 of 115) [V capture, peer vSRO].
fn step(world: &mut World) {
    for (uid, item) in combat::pickers(world) {
        let Some(done) = fetch(world, uid, item) else {
            continue;
        };
        let session = world.player(uid).expect("a picker is a player").session;
        world.send(session, inventory::answer(done));
        combat::picked(world, uid);
    }
}

/// A character picks an item up where it stands when it is within 10 units
/// of it, and else first walks until it is 1.9 units from it [S, from 54
/// walks of vSRO characters to a pile: each began 10.7 units from it or
/// further, and ended a median 1.87 units from it, 48 of them 0.5 to 2.5].
const PICK_REACH: f32 = 10.0;
const PICK_STOP: f32 = 1.9;

/// The slot 0xB034 names for gold (81 of 81 gold pickups)
/// [V capture, peer vSRO].
const GOLD_SLOT: u8 = 0xFE;

// Why a pickup is refused [F OpenVSRO, 3fd41c714].
/// There is no such item. The vSRO server said so 115 times
/// [V capture, peer vSRO].
const NO_SUCH_ITEM: u16 = 3;
/// It is kept for another player.
const KEPT_FOR_ANOTHER: u16 = 0x1812;

/// A step of character `uid` on its way to the item `item`: `None` while it
/// walks there, then what it picked up, or the code of the refusal. An item
/// that its client was not shown is not there for it.
fn fetch(world: &mut World, uid: u32, item: u32) -> Option<Result<InventoryOperationResult, u16>> {
    let player = world.player(uid).expect("a picker is a player");
    let (session, here) = (player.session, player.character.position);
    if player.walk.is_some() {
        return None;
    }
    let shown = world.knows(session, item);
    let Some(&pile) = world.ground_item(item).filter(|_| shown) else {
        return Some(Err(NO_SUCH_ITEM));
    };
    if distance(here, pile.position) > PICK_REACH {
        approach(world, uid, pile.position, PICK_STOP);
        return None;
    }
    if is_kept_from(world, uid, pile.owner) {
        return Some(Err(KEPT_FOR_ANOTHER));
    }
    Some(Ok(pick_up(world, uid, item, pile)))
}

/// Whether an item of `owner` is kept from the character `uid`: it is another
/// player's, who is in the game [F OpenVSRO, 3fd41c714]. The original also
/// lets the owner's party have it if that shares its items.
fn is_kept_from(world: &World, uid: u32, owner: Option<Owner>) -> bool {
    let owns = |uid| owner.is_some_and(|owner| world.jid(uid) == Some(owner.jid));
    !owns(uid) && world.players().any(|(other, _)| owns(other))
}

/// Character `uid` picks up the gold of pile `item`. As from the vSRO server
/// (73 gold pickups) [V capture, peer vSRO], its client is told the new total
/// (0x304E 1) first; the clients that know the pile see it go (0x3016), those
/// that know the character see it bend down (0x3036, facing the pile), and its
/// client is told the pickup (0xB034 `01 06 FE <amount>`), which this returns.
fn pick_up(world: &mut World, uid: u32, item: u32, pile: GroundItem) -> InventoryOperationResult {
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
    InventoryOperationResult::Pickup {
        slot: GOLD_SLOT,
        tail: Bytes::copy_from_slice(&pile.amount.to_le_bytes()),
    }
}

/// Which way a character at `from` faces `to`, in 256ths of a turn from +x
/// toward +z, as 0x3036 carries it [S: in the vSRO captures the byte follows
/// the direction of the walk to the pile].
fn facing(from: Position, to: Position) -> u8 {
    let (a, b) = (in_world(from), in_world(to));
    let turns = (b.z - a.z).atan2(b.x - a.x) / TAU;
    ((turns.rem_euclid(1.0) * 256.0).round() as u32 % 256) as u8
}
