//! Nobody gets away from its transport, or from what a quest gave it to lead: who is out of
//! reach of that takes no step further away.

use packets::agent::pet::{
    StuckDistanceWarning, STUCK_REASON_QUEST_MONSTER, STUCK_REASON_TRADE_CART,
};
use packets::Packet;

use super::pets::tell;
use super::transport;
use crate::features::movement::api::halt;
use crate::registrar::Registrar;
use crate::store::Position;
use crate::tick::Stage;
use crate::walk::{advance, distance};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.timer(Stage::World, hold_back);
}

/// How far a character may get from what a quest gave it [F OpenVSRO, e404152d5].
const BESIDE: f32 = 300.0;

/// Who strays stops, and its client is told why (0x30E7) [F OpenVSRO, e404152d5].
fn hold_back(world: &mut World) {
    let mut stray = Vec::new();
    for uid in transport::owners(world) {
        let there = transport::out(world, uid).map(|(_, there)| there);
        if there.is_some_and(|there| strays(world, uid, there, transport::REACH)) {
            stray.push((uid, STUCK_REASON_TRADE_CART));
        }
    }
    let led = world.companions().map(|(_, companion)| companion);
    for led in led.filter(|companion| companion.kind.is_of_a_quest()) {
        if strays(world, led.owner, led.position, BESIDE) {
            stray.push((led.owner, STUCK_REASON_QUEST_MONSTER));
        }
    }
    for (uid, reason) in stray {
        let warning = StuckDistanceWarning { reason };
        tell(world, uid, Packet::StuckDistanceWarning(warning));
        halt(world, uid);
    }
}

/// Whether the character `uid` is further than `reach` from `there`, and its next step takes
/// it further still.
fn strays(world: &World, uid: u32, there: Position, reach: f32) -> bool {
    let Some(player) = world.player(uid) else {
        return false;
    };
    let (mut walk, mut at) = (player.walk, player.character.position);
    let away = distance(at, there);
    advance(&mut walk, &mut at);
    away > reach && distance(at, there) > away
}
