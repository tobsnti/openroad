//! A teleport: the character leaves its place and is loaded again at another.
//!
//! The vSRO server did it so for the one captured teleport (a return scroll,
//! 2026-08-17) [V capture, peer vSRO]: its client is told that every entity
//! it knows is gone, then 0x34B5 names the destination's region. The client
//! answers 0x34B6 when it has reset its world, and gets the character record
//! as at the join, under a new unique id; 0x3012 then brings the values and
//! the surroundings (studio decision 0028 E1, E2). Until the record begins
//! the original client drops every frame but 0x34A5, 0x34B5 and 0xB05A
//! [V original handler], so nothing else goes to it in between. Ahead of it
//! all, the vSRO server sent the client its state board (0x30D2) empty; so
//! does this server, which sets no states yet.

use packets::agent::ingame::StateBoard;
use packets::agent::prelude::{GameReset, GameResetComplete};
use packets::Packet;
use sro_textdata::teleport::TeleportTable;

use super::loading::load;
use crate::placed::point;
use crate::registrar::{Phases, Registrar};
use crate::store::{Character, Position};
use crate::walk::{in_region, in_world};
use crate::world::{Phase, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(reset_complete, Phases::TELEPORTING);
}

/// The original server's refusals of a link, by the re-team's reading of its
/// GameServer [V original server] (decision 0028, addendum).
pub(crate) const NO_TARGET: u16 = 2;
const SHORT_OF_GOLD: u16 = 0x1C07;
const OUT_OF_LEVEL: u16 = 0x1C15;
/// These two are for who has a transport out [F OpenVSRO, e404152d5].
pub(crate) const HAS_TRANSPORT: u16 = 0x1C10;
const TRANSPORT_TOO_FAR: u16 = 0x1C13;

/// Up to this level a character is new to the original: a link costs it
/// nothing, and at a teleporter it may go back to a saved point. Both compare
/// the highest level the character has reached (MaxLevel), not its level now,
/// with 20 [V original server].
pub(crate) const NEWBIE_LEVEL: u8 = 20;

/// Player `uid`, in the game, leaves for `destination` (its heading stays).
/// Whoever sees the character is told it left (0x3016); its own client is
/// sent the empty state board, forgets what it knows and is sent 0x34B5. The
/// character stops walking, or the steps until its client has reset would
/// carry it off again. Whether there was such a player in the game.
pub fn start(world: &mut World, uid: u32, destination: Position) -> bool {
    let Some(session) = world.player(uid).map(|p| p.session) else {
        return false;
    };
    let Some(Phase::Game { account, .. }) = world.phase(session) else {
        return false;
    };
    world.leave(uid);
    for observer in world.observers(uid) {
        if observer != session {
            world.hide(observer, uid);
        }
    }
    world.send(session, Packet::StateBoard(StateBoard::default()));
    let known = world.known(session);
    world.hide_group(session, known);
    world.deselect(session);
    // A place given past its region's edge (an admin's region and offset) is
    // named by the region it lies in: the client takes a spawn only at
    // region-local 0 to 1920 and keeps its old place otherwise, and every walk
    // it then asks for is in a region out of the character's reach.
    let (region, local) = in_region(in_world(destination));
    let player = world
        .player_mut(uid)
        .expect("a character in the game has a player");
    player.walk = None;
    player.character.position = Position {
        region,
        x: local.x,
        y: local.y,
        z: local.z,
        heading: player.character.position.heading,
    };
    let reset = GameReset { region };
    world.send(session, Packet::GameReset(reset));
    world.enter(session, Phase::Teleporting { account, uid });
    true
}

/// 0x34B6: the client has reset; the character is loaded at its destination
/// under a new unique id ([`load`]).
fn reset_complete(
    world: &mut World,
    session: SessionId,
    _: GameResetComplete,
) -> Result<(), Reason> {
    let Some(Phase::Teleporting { account, uid }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let player = world
        .remove_player(uid)
        .expect("a teleporting character has a player");
    let model = world.refdata().character(player.character.ref_id);
    let speeds = model.expect("the join found it");
    load(world, session, account, player.character, speeds);
    Ok(())
}

/// Where character `c`'s return point puts it (kind 1, the death window, the
/// return scroll), if the user's data places the teleporter of its building.
pub(crate) fn return_point(table: &TeleportTable, c: &Character) -> Option<Position> {
    arrival(table, point(table, c.return_point)?)
}

/// Where the link from teleport point `from` to point `to` takes character `c`,
/// and for how much gold; or the original's refusal, `barred` if a module has
/// one ([`World::gate_barred`]). If the character has a transport out,
/// `transport` says whether that is in reach.
pub(crate) fn link(
    table: &TeleportTable,
    from: u32,
    to: u32,
    c: &Character,
    transport: Option<bool>,
    barred: Option<u16>,
) -> Result<(Position, u64), u16> {
    let links = table.links.get(&from);
    let link = links
        .and_then(|links| links.iter().find(|link| link.destination == to))
        .ok_or(NO_TARGET)?;
    let place = arrival(table, to).ok_or(NO_TARGET)?;
    if let Some(code) = barred {
        return Err(code);
    }
    let fee = if c.max_level <= NEWBIE_LEVEL {
        0
    } else {
        link.fee
    };
    if c.gold < fee {
        return Err(SHORT_OF_GOLD);
    }
    if transport == Some(false) {
        return Err(TRANSPORT_TOO_FAR);
    }
    if link
        .min_level
        .is_some_and(|floor| u16::from(c.level) < floor)
    {
        return Err(OUT_OF_LEVEL);
    }
    if transport.is_some() && link.refuses_transports {
        return Err(HAS_TRANSPORT);
    }
    Ok((place, fee))
}

/// The teleport point of the gate building with the code name `name`.
pub(crate) fn gate_named(table: &TeleportTable, name: &str) -> Option<u32> {
    let mut gates = table.buildings.iter();
    let (owner, _) = gates.find(|(_, gate)| gate.codename == name)?;
    table.by_owner_ref.get(owner).copied()
}

/// Where teleport point `id` puts a character, by the user's data; `start`
/// keeps the character's heading.
pub(crate) fn arrival(table: &TeleportTable, id: u32) -> Option<Position> {
    let place = table.info.get(&id)?;
    Some(Position {
        region: place.region,
        x: place.position.x,
        y: place.position.y,
        z: place.position.z,
        heading: 0,
    })
}
