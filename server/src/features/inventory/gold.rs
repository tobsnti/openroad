//! What a client knows of its character's gold.

use packets::agent::ingame::CharacterPointsUpdate;
use packets::Packet;

use crate::world::World;

/// The client of the character `uid` is told how much gold it has (0x304E 1),
/// and to show what came in if `display` is 1.
pub(crate) fn tell_gold(world: &mut World, uid: u32, display: u8) {
    let player = world.player(uid).expect("whose gold it is");
    let (session, amount) = (player.session, player.character.gold);
    let gold = CharacterPointsUpdate::Gold { amount, display };
    world.send(session, Packet::CharacterPointsUpdate(gold));
}
