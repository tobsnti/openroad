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

use packets::agent::ingame::{CharacterPointsUpdate, StateBoard, TeleportResponse};
use packets::agent::prelude::GameReset;
use packets::Packet;
use sro_textdata::teleport::TeleportTable;

use crate::combat;
use crate::join;
use crate::npc;
use crate::refdata::CharacterRef;
use crate::store::{Character, Position};
use crate::world::{Phase, Reason, SessionId, World};

/// The original server's answers to 0x705A, by the re-team's reading of its
/// GameServer [V original server] (decision 0028, addendum): 1 on the way to
/// a teleport, the others refuse.
const ACCEPTED: u16 = 1;
const NO_TARGET: u16 = 2;
const NO_TELEPORTER: u16 = 3;
const TOO_FAR: u16 = 4;
const SHORT_OF_GOLD: u16 = 0x1C07;
const UNKNOWN_KIND: u16 = 0x1C0F;
const OUT_OF_LEVEL: u16 = 0x1C15;
const NO_SAVED_POINT: u16 = 0x1C21;
const SCROLL_WORKING: u16 = 0x1C14;

/// How far a character may stand from an NPC teleporter [V original server].
const NPC_TELEPORTER_REACH: f32 = 300.0;
/// How far a character may stand from a gate building [V original server].
const GATE_REACH: f32 = 320.0;

/// An NPC or a gate building takes 0x705A only with one of these services,
/// the original's one check for both [V original server]. The user's data
/// gives 8 and 9 ([`services`]) and the two guides 0x1E ([`npc::options`]);
/// 0x1C, which the original gives some teleporters [U], comes from nothing
/// here.
const TELEPORT_SERVICES: [u8; 4] = [0x08, 0x09, 0x1C, 0x1E];

/// `GATE_RC_MOUNTAIN_GATE`, the one point with a link whose
/// BindInteractionMask is 0, so that the original gives it no 8
/// [V Shard, _RefTeleport.BindInteractionMask]. The client's tables lack the
/// column, so this one value stands here (studio decision 0029).
const MOUNTAIN_GATE_POINT: u32 = 160;

/// Up to this level a teleport costs nothing: the original compares a field
/// of the character with 20, likely its level [S].
const FREE_UP_TO_LEVEL: u8 = 20;

/// Where kind 1 and the death window send a character: its return point.
/// Until a character keeps one, that is Jangan's gate (teleportdata id 1),
/// the start town of the Chinese characters (decision 0028 E5) [U].
const RETURN_POINT: u32 = 1;

/// Player `uid`, in the game, leaves for `destination` (its heading stays).
/// Whoever sees the character is told it left (0x3016); its own client is
/// sent the empty state board, forgets what it knows and is sent 0x34B5.
/// Whether there was such a player in the game.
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
    world.send(session, Packet::StateBoard(StateBoard::default()));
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
    join::load(
        world,
        session,
        account,
        player.character,
        speeds,
        player.rising,
    );
    Ok(())
}

/// 0x705A at an NPC or a gate building, checked in the original's order
/// [V original server]: an id that names nothing is not answered; while the
/// character's return scroll works it is 0x1C14; anything but an NPC or a
/// gate building is 3, one out of reach 4, one without a teleport service
/// ([`TELEPORT_SERVICES`]) 3. Then the kind:
/// - 1 goes to the return point, for nothing.
/// - 2 goes to a teleporter linked from this one (else 2), for the link's fee
///   above level 20 (0x1C07 when the gold is short), within the link's level
///   floor (0x1C15). The table carries no ceiling, and every type-1 link of
///   the user's data allows up to 999. A fortress tax would add to the fee;
///   no fortress has an owner here.
/// - 3 needs a portal opened at the teleporter, which this server has none of
///   (2); 5 needs a saved point, the last return point or the place of death
///   (0x1C21 until a character keeps them, 2 for any other choice); any other
///   kind is 0x1C0F.
///
/// A point that the user's data does not place is 2, as a missing target is
/// in the original.
///
/// A teleport is answered as the original answers it [V original server]:
/// its handler sends `02 01 00` itself, then `01` when the teleport job comes
/// back, and then the character leaves ([`start`]); that `02 01 00` comes
/// first follows from the job's way through the original's shard manager
/// [S]. Neither frame shows anything in the client. A fee is taken with the
/// `01`, its new gold (0x304E) before it [U].
pub(crate) fn request(world: &mut World, session: SessionId, packet: Packet) -> Result<(), Reason> {
    let Packet::TeleportRequest(request) = packet else {
        unreachable!("0x705A decodes to TeleportRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let Some(teleporter) = teleporter(world, request.npc_unique_id) else {
        return Err(Reason::NotHandled);
    };
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let working = world.player(uid).is_some_and(|p| p.scroll_due.is_some());
    let table = world.refdata().teleports();
    let route = match teleporter {
        _ if working => Err(SCROLL_WORKING),
        None => Err(NO_TELEPORTER),
        Some((_, at, reach, _)) if combat::distance(c.position, at) > reach => Err(TOO_FAR),
        Some((.., services)) if !services.iter().any(|s| TELEPORT_SERVICES.contains(s)) => {
            Err(NO_TELEPORTER)
        }
        Some((ref_id, ..)) => route(
            table,
            point(table, ref_id),
            c,
            request.kind,
            request.destination_id,
            request.extra,
        ),
    };
    let found = route.and_then(|(id, fee)| Ok((arrival(table, id).ok_or(NO_TARGET)?, fee)));
    let (to, fee) = match found {
        Ok(found) => found,
        Err(code) => {
            let refused = TeleportResponse::Status { code };
            world.send(session, Packet::TeleportResponse(refused));
            return Ok(());
        }
    };
    let accepted = TeleportResponse::Status { code: ACCEPTED };
    world.send(session, Packet::TeleportResponse(accepted));
    if fee > 0 {
        let c = &mut world
            .player_mut(uid)
            .expect("a character in the game has a player")
            .character;
        c.gold -= fee;
        let gold = CharacterPointsUpdate::Gold {
            amount: c.gold,
            display: 0,
        };
        world.send(session, Packet::CharacterPointsUpdate(gold));
    }
    world.send(session, Packet::TeleportResponse(TeleportResponse::Success));
    start(world, uid, to);
    Ok(())
}

/// Where the return point puts a character (kind 1 and the death window), if
/// the user's data places it.
pub(crate) fn return_point(table: &TeleportTable) -> Option<Position> {
    arrival(table, RETURN_POINT)
}

/// Where teleport point `id` puts a character, by the user's data; `start`
/// keeps the character's heading.
fn arrival(table: &TeleportTable, id: u32) -> Option<Position> {
    let place = table.info.get(&id)?;
    Some(Position {
        region: place.region,
        x: place.position.x,
        y: place.position.y,
        z: place.position.z,
        heading: 0,
    })
}

/// The services the teleport point of model `ref_id` gives it, ascending, as
/// the original server gives them when it loads its teleport tables
/// [V original server]: 7 for `can_be_resurrect_pos` (a return point a
/// character may keep), 8 for a point with a link of its own, 9 for
/// `can_goto_resurrect_pos`. For 8 the original also wants the point's
/// BindInteractionMask to be 1, a column its teleport table has and the
/// client's lacks. It is 1 at every NPC teleporter and at every gate with a
/// link but the Roc's mountain gate ([`MOUNTAIN_GATE_POINT`])
/// [V Shard, _RefTeleport.BindInteractionMask].
pub(crate) fn services(table: &TeleportTable, ref_id: u32) -> Vec<u8> {
    let Some(id) = point(table, ref_id) else {
        return Vec::new();
    };
    let Some(info) = table.info.get(&id) else {
        return Vec::new();
    };
    let linked = id != MOUNTAIN_GATE_POINT && table.links.get(&id).is_some_and(|l| !l.is_empty());
    let offered = [
        (info.can_be_resurrect_pos, 0x07),
        (linked, 0x08),
        (info.can_goto_resurrect_pos, 0x09),
    ];
    offered
        .into_iter()
        .filter_map(|(offers, service)| offers.then_some(service))
        .collect()
}

/// The teleport point model `ref_id` owns, if any.
fn point(table: &TeleportTable, ref_id: u32) -> Option<u32> {
    let owner = i32::try_from(ref_id).ok()?;
    table.by_owner_ref.get(&owner).copied()
}

/// Entity `uid` as a teleporter: `Some(Some(..))` with its model, its place,
/// its reach and its services for an NPC or a gate building, `Some(None)` for
/// any other entity, `None` for an id that names nothing.
fn teleporter(world: &World, uid: u32) -> Option<Option<(u32, Position, f32, Vec<u8>)>> {
    let refdata = world.refdata();
    if let Some(npc) = world.npc(uid) {
        let services = npc::options(refdata, npc.ref_id);
        return Some(Some((
            npc.ref_id,
            npc.position,
            NPC_TELEPORTER_REACH,
            services,
        )));
    }
    if let Some(gate) = world.gate(uid) {
        let services = services(refdata.teleports(), gate.ref_id);
        return Some(Some((gate.ref_id, gate.position, GATE_REACH, services)));
    }
    let named = world.monster(uid).is_some()
        || world.player(uid).is_some()
        || world.ground_item(uid).is_some();
    named.then_some(None)
}

/// Where the teleporter that owns point `id` sends character `c` for `kind`
/// (and its destination or choice), and for how much gold; or the original's
/// refusal.
fn route(
    table: &TeleportTable,
    id: Option<u32>,
    c: &Character,
    kind: u8,
    destination: Option<u32>,
    choice: Option<u8>,
) -> Result<(u32, u64), u16> {
    match kind {
        1 => Ok((RETURN_POINT, 0)),
        2 => {
            let destination = destination.expect("kind 2 carries its destination");
            let link = id
                .and_then(|id| table.links.get(&id))
                .and_then(|links| links.iter().find(|link| link.destination == destination))
                .filter(|_| table.info.contains_key(&destination))
                .ok_or(NO_TARGET)?;
            let fee = if c.level <= FREE_UP_TO_LEVEL {
                0
            } else {
                link.fee
            };
            if c.gold < fee {
                return Err(SHORT_OF_GOLD);
            }
            if link
                .min_level
                .is_some_and(|floor| u16::from(c.level) < floor)
            {
                return Err(OUT_OF_LEVEL);
            }
            Ok((destination, fee))
        }
        3 => Err(NO_TARGET),
        5 if matches!(choice, Some(2 | 3)) => Err(NO_SAVED_POINT),
        5 => Err(NO_TARGET),
        _ => Err(UNKNOWN_KIND),
    }
}
