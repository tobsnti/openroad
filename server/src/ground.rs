//! What becomes of an item on the ground: a character picks it up, or it goes
//! when its DecayTime is up. For now such an item is a pile of gold. Any
//! character may pick it up, a deliberate simplification (decision 0021 E4):
//! how long a pile is kept for its owner is decided with the party.

use std::f32::consts::TAU;

use bytes::Bytes;
use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::inventory::{
    InventoryOperationResponse, InventoryOperationResult, PlayerPickupAnimation,
};
use packets::Packet;

use crate::movement::approach;
use crate::placed::GroundItem;
use crate::registrar::Registrar;
use crate::store::Position;
use crate::tick::Stage;
use crate::walk::{distance, in_world};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.timer(Stage::World, tend);
}

/// Each step: the items whose time is up go, and the clients that know them
/// are told (0x3016).
fn tend(world: &mut World) {
    let now = world.steps();
    let due: Vec<u32> = world
        .ground_items()
        .filter(|(_, item)| item.decays <= now)
        .map(|(uid, _)| uid)
        .collect();
    for uid in due {
        for session in world.observers(uid) {
            world.hide(session, uid);
        }
        world.remove_ground_item(uid);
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

/// A step of character `uid` on its way to the item `item`: it walks there, or
/// picks the item up. Whether that is over, as it also is when the item went
/// meanwhile.
pub(crate) fn fetch(world: &mut World, uid: u32, item: u32) -> bool {
    let player = world.player(uid).expect("a picker is a player");
    let here = player.character.position;
    if player.walk.is_some() {
        return false;
    }
    let Some(&pile) = world.ground_item(item) else {
        return true;
    };
    let reached = distance(here, pile.position) <= PICK_REACH;
    if reached {
        pick_up(world, uid, item, pile);
    } else {
        approach(world, uid, pile.position, PICK_STOP);
    }
    reached
}

/// Character `uid` picks up the gold of pile `item`. As from the vSRO server
/// (73 gold pickups) [V capture, peer vSRO], its client is told the new total
/// (0x304E 1) first; the clients that know the pile see it go (0x3016), those
/// that know the character see it bend down (0x3036, facing the pile), and its
/// client is told the pickup (0xB034 `01 06 FE <amount>`); the end of the
/// action (`02 00`) follows.
fn pick_up(world: &mut World, uid: u32, item: u32, pile: GroundItem) {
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
    let picked = InventoryOperationResponse {
        result: 1,
        operation: Some(InventoryOperationResult::Pickup {
            slot: GOLD_SLOT,
            tail: Bytes::copy_from_slice(&pile.amount.to_le_bytes()),
        }),
        error: None,
    };
    world.send(session, Packet::InventoryOperationResponse(picked));
}

/// Which way a character at `from` faces `to`, in 256ths of a turn from +x
/// toward +z, as 0x3036 carries it [S: in the vSRO captures the byte follows
/// the direction of the walk to the pile].
fn facing(from: Position, to: Position) -> u8 {
    let (a, b) = (in_world(from), in_world(to));
    let turns = (b.z - a.z).atan2(b.x - a.x) / TAU;
    ((turns.rem_euclid(1.0) * 256.0).round() as u32 % 256) as u8
}
