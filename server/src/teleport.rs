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

use packets::agent::ingame::{
    CharacterPointsUpdate, StateBoard, TeleportRecallResponse, TeleportResponse,
};
use packets::agent::prelude::GameReset;
use packets::Packet;
use sro_textdata::teleport::TeleportTable;

use crate::combat;
use crate::join;
use crate::npc;
use crate::refdata::CharacterRef;
use crate::store::{Character, Position};
use crate::world::{Phase, Reason, SessionId, World};

/// The original server's answers to 0x705A and 0x7059, by the re-team's
/// reading of its GameServer [V original server] (decision 0028, addendum):
/// 1 on the way to a teleport, the others refuse.
const ACCEPTED: u16 = 1;
const NO_OBJECT: u16 = 0;
const NO_TARGET: u16 = 2;
const NO_TELEPORTER: u16 = 3;
const TOO_FAR: u16 = 4;
const SHORT_OF_GOLD: u16 = 0x1C07;
const UNKNOWN_KIND: u16 = 0x1C0F;
const OUT_OF_LEVEL: u16 = 0x1C15;
const OVER_LEVEL_20: u16 = 0x1C20;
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

/// A gate building becomes a return point (0x7059) only with this service
/// [V original server].
const RETURN_POINT_SERVICE: u8 = 0x07;

/// Up to this level a character is new to the original: a teleport costs it
/// nothing (kind 2), and it may go back to a saved point (kind 5, else
/// 0x1C20). Both compare the highest level the character has reached
/// (MaxLevel), not its level now, with 20 [V original server].
const NEWBIE_LEVEL: u8 = 20;

/// The return point of a character that has designated none: Jangan's gate
/// building, in the start town of the Chinese characters (decision 0028 E5)
/// [U]. Migration 0004 gives it to the characters stored before.
pub const FIRST_RETURN_POINT: u32 = 2094;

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
/// - 1 goes to the character's return point ([`designate`]), for nothing.
/// - 2 goes to a teleporter linked from this one (else 2), for the link's fee
///   above level 20 (0x1C07 when the gold is short), within the link's level
///   floor (0x1C15). The table carries no ceiling, and every type-1 link of
///   the user's data allows up to 999. A fortress tax would add to the fee;
///   no fortress has an owner here.
/// - 3 needs a portal opened at the teleporter, which this server has none of
///   (2).
/// - 5 goes back to a saved point [V original server], for nothing [U]:
///   choice 2 to the point a return scroll keeps, 3 to the place of death.
///   An empty point or any other choice is 2; the original never sends
///   0x1C21, though its client has a text for it.
/// - Any other kind is 0x1C0F.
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
///
/// When the job comes back the original checks kind 5 once more
/// [V original server]: past level 20 ([`NEWBIE_LEVEL`]) 0x1C20 takes the
/// place of the `01` and the teleport. Of its other checks there, a service
/// of the character's own (3), a quest's flag (0x1C17) and a trade cart
/// (0x1C10) have nothing to meet here.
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
    let newbie = c.max_level <= NEWBIE_LEVEL;
    let table = world.refdata().teleports();
    let found = match teleporter {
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
    if request.kind == 5 && !newbie {
        let refused = TeleportResponse::Status {
            code: OVER_LEVEL_20,
        };
        world.send(session, Packet::TeleportResponse(refused));
        return Ok(());
    }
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

/// 0x7059: the character keeps gate building `teleport_unique_id` as its
/// return point, by the building's ref, and is answered `01`. The original
/// refuses with `02` and a code, checked in this order [V original server]:
/// 0 for an id that names nothing, 3 for anything but a gate building (an
/// NPC teleporter too), 4 beyond the building's reach, and 3 for a building
/// without service 7 ([`services`]), all but the seven town gates in the
/// user's data. Between the last two the original checks the building's
/// type ids (Bionic 0, 4/1), which every building placed here has.
pub(crate) fn designate(
    world: &mut World,
    session: SessionId,
    packet: Packet,
) -> Result<(), Reason> {
    let Packet::TeleportRecallRequest(request) = packet else {
        unreachable!("0x7059 decodes to TeleportRecallRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let id = request.teleport_unique_id;
    let at = world
        .player(uid)
        .expect("a character in the game has a player")
        .character
        .position;
    let table = world.refdata().teleports();
    let building = match (world.gate(id), teleporter(world, id)) {
        (_, None) => Err(NO_OBJECT),
        (None, _) => Err(NO_TELEPORTER),
        (Some(gate), _) if combat::distance(at, gate.position) > GATE_REACH => Err(TOO_FAR),
        (Some(gate), _) if !services(table, gate.ref_id).contains(&RETURN_POINT_SERVICE) => {
            Err(NO_TELEPORTER)
        }
        (Some(gate), _) => Ok(gate.ref_id),
    };
    let answer = match building {
        Ok(building) => {
            let player = world.player_mut(uid).expect("checked above");
            player.character.return_point = building;
            TeleportRecallResponse::Success
        }
        Err(code) => TeleportRecallResponse::Failure(code),
    };
    world.send(session, Packet::TeleportRecallResponse(answer));
    Ok(())
}

/// Where character `c`'s return point puts it (kind 1, the death window, the
/// return scroll), if the user's data places the teleporter of its building.
pub(crate) fn return_point(table: &TeleportTable, c: &Character) -> Option<Position> {
    arrival(table, point(table, c.return_point)?)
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
) -> Result<(Position, u64), u16> {
    match kind {
        1 => Ok((return_point(table, c).ok_or(NO_TARGET)?, 0)),
        2 => {
            let destination = destination.expect("kind 2 carries its destination");
            let link = id
                .and_then(|id| table.links.get(&id))
                .and_then(|links| links.iter().find(|link| link.destination == destination))
                .ok_or(NO_TARGET)?;
            let to = arrival(table, destination).ok_or(NO_TARGET)?;
            let fee = if c.max_level <= NEWBIE_LEVEL {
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
            Ok((to, fee))
        }
        3 => Err(NO_TARGET),
        5 => {
            let saved = match choice {
                Some(2) => c.returned_from,
                Some(3) => c.died_at,
                _ => None,
            };
            Ok((saved.ok_or(NO_TARGET)?, 0))
        }
        _ => Err(UNKNOWN_KIND),
    }
}
