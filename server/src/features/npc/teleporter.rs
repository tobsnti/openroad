//! The teleporters: an NPC or a gate building sends a character to another
//! place (0x705A), and a gate building becomes its return point (0x7059).

use packets::agent::ingame::{
    CharacterPointsUpdate, TeleportRecallRequest, TeleportRecallResponse, TeleportRequest,
    TeleportResponse,
};
use packets::Packet;
use sro_textdata::teleport::TeleportTable;

use crate::features::travel::api as travel;
use crate::placed::{options, point, services};
use crate::registrar::{Phases, Registrar};
use crate::store::{Character, Position};
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(request, Phases::GAME);
    r.handle(designate, Phases::GAME);
}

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

/// How far a character may stand from an NPC teleporter [V original server].
const NPC_TELEPORTER_REACH: f32 = 300.0;
/// How far a character may stand from a gate building [V original server].
const GATE_REACH: f32 = 320.0;

/// An NPC or a gate building takes 0x705A only with one of these services,
/// the original's one check for both [V original server]. The user's data
/// gives 8 and 9 ([`services`]) and the two guides 0x1E ([`options`]);
/// 0x1C, which the original gives some teleporters [U], comes from nothing
/// here.
const TELEPORT_SERVICES: [u8; 4] = [0x08, 0x09, 0x1C, 0x1E];

/// A gate building becomes a return point (0x7059) only with this service
/// [V original server].
const RETURN_POINT_SERVICE: u8 = 0x07;

/// Up to this level a character is new to the original: a teleport costs it
/// nothing (kind 2), and it may go back to a saved point (kind 5, else
/// 0x1C20). Both compare the highest level the character has reached
/// (MaxLevel), not its level now, with 20 [V original server].
const NEWBIE_LEVEL: u8 = 20;

/// 0x705A at an NPC or a gate building, checked in the original's order
/// [V original server]: an id that names nothing is not answered; anything but
/// an NPC or a gate building is 3, one out of reach 4, one without a teleport
/// service ([`TELEPORT_SERVICES`]) 3. Then the kind:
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
/// back, and then the character leaves ([`travel::start_teleport`]); that
/// `02 01 00` comes first follows from the job's way through the original's
/// shard manager [S]. Neither frame shows anything in the client. A fee is
/// taken with the `01`, its new gold (0x304E) before it [U].
///
/// When the job comes back the original checks kind 5 once more
/// [V original server]: past level 20 ([`NEWBIE_LEVEL`]) 0x1C20 takes the
/// place of the `01` and the teleport. Of its other checks there, a service
/// of the character's own (3), a quest's flag (0x1C17) and a trade cart
/// (0x1C10) have nothing to meet here.
fn request(world: &mut World, session: SessionId, request: TeleportRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let Some(teleporter) = teleporter(world, request.npc_unique_id) else {
        return Err(Reason::NotHandled);
    };
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let newbie = c.max_level <= NEWBIE_LEVEL;
    let table = world.refdata().teleports();
    let found = match teleporter {
        None => Err(NO_TELEPORTER),
        Some((_, at, reach, _)) if distance(c.position, at) > reach => Err(TOO_FAR),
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
    travel::start_teleport(world, uid, to);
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
fn designate(
    world: &mut World,
    session: SessionId,
    request: TeleportRecallRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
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
        (Some(gate), _) if distance(at, gate.position) > GATE_REACH => Err(TOO_FAR),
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

/// Entity `uid` as a teleporter: `Some(Some(..))` with its model, its place,
/// its reach and its services for an NPC or a gate building, `Some(None)` for
/// any other entity, `None` for an id that names nothing.
fn teleporter(world: &World, uid: u32) -> Option<Option<(u32, Position, f32, Vec<u8>)>> {
    let refdata = world.refdata();
    if let Some(npc) = world.npc(uid) {
        let services = options(refdata, npc.ref_id);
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
        1 => Ok((travel::return_point(table, c).ok_or(NO_TARGET)?, 0)),
        2 => {
            let destination = destination.expect("kind 2 carries its destination");
            let link = id
                .and_then(|id| table.links.get(&id))
                .and_then(|links| links.iter().find(|link| link.destination == destination))
                .ok_or(NO_TARGET)?;
            let to = travel::arrival(table, destination).ok_or(NO_TARGET)?;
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
