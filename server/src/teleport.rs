//! A teleport: the character leaves its place and is loaded again at another.
//!
//! The vSRO server did it so for the one captured teleport (a return scroll,
//! 2026-08-17) [V capture, peer vSRO]: its client is told that every entity
//! it knows is gone, then 0x34B5 names the destination's region. The client
//! answers 0x34B6 when it has reset its world, and gets the character record
//! as at the join, under a new unique id; 0x3012 then brings the values and
//! the surroundings (studio decision 0028 E1, E2). Until the record begins
//! the original client drops every frame but 0x34A5, 0x34B5 and 0xB05A
//! [V original handler], so nothing else goes to it in between. The vSRO
//! server also cleared the client's state board (0x30D2) before 0x34B5; this
//! server sets no states yet, and sends it once 0x30D2 has its packets type.

use packets::agent::prelude::GameReset;
use packets::Packet;

use crate::join;
use crate::refdata::CharacterRef;
use crate::store::Position;
use crate::world::{Phase, Reason, SessionId, World};

/// Player `uid`, in the game, leaves for `destination` (its heading stays).
/// Whoever sees the character is told it left (0x3016); its own client
/// forgets what it knows and is sent 0x34B5. Whether there was such a player
/// in the game.
pub fn start(world: &mut World, uid: u32, destination: Position) -> bool {
    let Some(session) = world.player(uid).map(|p| p.session) else {
        return false;
    };
    let Some(Phase::Game { account, .. }) = world.phase(session) else {
        return false;
    };
    for observer in world.observers(uid) {
        if observer != session {
            world.hide(observer, uid);
        }
    }
    let known = world.known(session);
    world.hide_group(session, known);
    world.forget_interactions(session);
    let player = world
        .player_mut(uid)
        .expect("a character in the game has a player");
    player.character.position = Position {
        heading: player.character.position.heading,
        ..destination
    };
    let reset = GameReset {
        region: destination.region,
    };
    world.send(session, Packet::GameReset(reset));
    world.enter(session, Phase::Teleporting { account, uid });
    true
}

/// 0x34B6: the client has reset; the character is loaded at its destination
/// under a new unique id ([`join::load`]).
pub(crate) fn reset_complete(
    world: &mut World,
    session: SessionId,
    _: Packet,
) -> Result<(), Reason> {
    let Some(Phase::Teleporting { account, uid }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let player = world
        .remove_player(uid)
        .expect("a teleporting character has a player");
    let speeds = CharacterRef {
        walk_speed: player.walk_speed,
        run_speed: player.run_speed,
    };
    join::load(world, session, account, player.character, speeds);
    Ok(())
}
