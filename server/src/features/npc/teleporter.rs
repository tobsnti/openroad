//! The teleporters: an NPC or a gate building sends a character to another
//! place (0x705A), and a gate building becomes its return point (0x7059).

use packets::agent::ingame::{
    TeleportRecallRequest, TeleportRecallResponse, TeleportRequest, TeleportResponse,
};
use packets::Packet;
use sro_textdata::teleport::{LinkRestriction, TeleportTable};

use crate::features::inventory::api::{take, tell_gold, tell_left};
use crate::features::travel::api::{self as travel, HAS_TRANSPORT, NO_TARGET};
use crate::placed::{options, point, PASSAGE};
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
const NO_TELEPORTER: u16 = 3;
const TOO_FAR: u16 = 4;
const SHORT_OF_GOLD: u16 = 0x1C07;
const UNKNOWN_KIND: u16 = 0x1C0F;
/// Its transport is out, and out of reach [F OpenVSRO, e404152d5].
const TRANSPORT_TOO_FAR: u16 = 0x1C13;
const SCROLL_WORKS: u16 = 0x1C14;
const OVER_LEVEL_20: u16 = 0x1C20;
/// No gate building sends a murderer to another [F OpenVSRO, e404152d5].
const MURDERER: u16 = 0x1C16;
/// It must walk ([`World::must_walk`]) [F OpenVSRO, e404152d5].
const MUST_WALK: u16 = 0x1C17;

/// Up to this level a character is new to the original: a link costs it
/// nothing, and it may go back to a saved point. Both compare the highest
/// level the character has reached (MaxLevel), not its level now, with 20
/// [V original server].
const NEWBIE_LEVEL: u8 = 20;

/// The `kind` that an item goes by which the server takes for something, as the fee of a link
/// (0xB034, op 15) [F OpenVSRO, e404152d5].
const FOR_THE_WAY: u8 = 3;

/// How far a character may stand from an NPC teleporter [V original server].
const NPC_TELEPORTER_REACH: f32 = 300.0;
/// How far a character may stand from a gate building [V original server].
const GATE_REACH: f32 = 320.0;

/// An NPC or a gate building takes 0x705A only with one of these services,
/// the original's one check for both [V original server]. The user's data
/// gives 8 and 9 and the two guides 0x1E ([`options`]), and a gate that a
/// character opened has 0x1C ([`crate::placed::Gate::services`]).
const TELEPORT_SERVICES: [u8; 4] = [0x08, 0x09, 0x1C, 0x1E];

/// A gate building becomes a return point (0x7059) only with this service
/// [V original server].
const RETURN_POINT_SERVICE: u8 = 0x07;

/// 0x705A at an NPC or a gate building, checked in the original's order
/// [V original server]: an id that names nothing is not answered; while a return
/// scroll works that lets the request through, 0x1C14 [F OpenVSRO, e404152d5];
/// anything but an NPC or a gate building is 3, one out of reach 4, one without
/// a teleport service ([`TELEPORT_SERVICES`]) 3. Then the kind:
/// - 1 goes to the character's return point ([`designate`]), for nothing.
/// - 2 goes to a teleporter linked from this one (else 2), with a transport that
///   is out if it stands in reach (else 0x1C13), unless a module minds
///   ([`World::gate_barred`]) or the link does ([`travel::link`]), for the
///   link's fee above level 20, the tax of the fortress on it (0x1C07 when the
///   gold is short) and the items it takes [F OpenVSRO, e404152d5].
/// - 3 goes where a gate leads that the character opened, for nothing. It is 2 at
///   another character's gate, and for any place but the one that the gate lists
///   [F OpenVSRO, e404152d5]. A gate that a module put up ([`World::passage`]) leads any
///   of its places that it lists, the one the character names, unless the module bars it.
/// - 5 goes back to a saved point [V original server], for nothing [U]:
///   choice 2 to the point a return scroll keeps, 3 to the place of death.
///   An empty point or any other choice is 2; the original never sends
///   0x1C21, though its client has a text for it.
/// - Any other kind is 0x1C0F.
///
/// Kinds 1, 3 and 5 are not for who has a transport out (0x1C10)
/// [F OpenVSRO, e404152d5]. Before that, 3, 5 and at a gate building 2 are not for who must walk
/// (0x1C17) [F OpenVSRO, e404152d5].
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
/// When the job comes back the original checks once more, and a refusal takes
/// the place of the `01` and the teleport: kind 5 past level 20
/// ([`NEWBIE_LEVEL`]) with 0x1C20 [V original server], and kind 3 with a
/// transport out or for who may not go into the world behind the gate
/// ([`travel::may_enter`]) [F OpenVSRO, e404152d5]. Of its other checks there, a service
/// of the character's own (3) has nothing to meet here, and the transport of the other kinds
/// is refused with the rest.
fn request(world: &mut World, session: SessionId, request: TeleportRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let Some(teleporter) = teleporter(world, uid, request.npc_unique_id) else {
        return Err(Reason::NotHandled);
    };
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let newbie = c.max_level <= NEWBIE_LEVEL;
    let transport = world.cargo(uid).map(|cargo| cargo.in_reach);
    let to = request.destination_id;
    let barred = to.and_then(|to| world.gate_barred(uid, to));
    let gate = world.gate(request.npc_unique_id);
    let barred = barred.or((gate.is_some() && world.is_murderer(uid)).then_some(MURDERER));
    let carries = matches!(request.kind, 3 | 5) || request.kind == 2 && gate.is_some();
    let leads = leads(world, uid, request.npc_unique_id, request.extra);
    let table = world.refdata().teleports();
    let model = teleporter.as_ref().map_or(0, |(ref_id, ..)| *ref_id);
    let found = match teleporter {
        _ if travel::scroll_works(world, uid) => Err(SCROLL_WORKS),
        None => Err(NO_TELEPORTER),
        Some((_, at, reach, _)) if distance(c.position, at) > reach => Err(TOO_FAR),
        Some((.., services)) if !services.iter().any(|s| TELEPORT_SERVICES.contains(s)) => {
            Err(NO_TELEPORTER)
        }
        Some(_) if carries && world.must_walk(uid) => Err(MUST_WALK),
        Some((ref_id, ..)) => {
            let from = point(table, ref_id);
            route(table, from, c, transport, barred, leads, &request)
        }
    };
    let found = found.and_then(|(to, mut price)| {
        price.tax = world.tax(model, uid, price.gold);
        price.gold = price.gold.saturating_add_signed(price.tax);
        let is_short = c.gold < price.gold;
        (!is_short).then_some((to, price)).ok_or(SHORT_OF_GOLD)
    });
    let (to, price) = match found {
        Ok(found) => found,
        Err(code) => {
            let refused = TeleportResponse::Status { code };
            world.send(session, Packet::TeleportResponse(refused));
            return Ok(());
        }
    };
    let accepted = TeleportResponse::Status { code: ACCEPTED };
    world.send(session, Packet::TeleportResponse(accepted));
    let to = match (request.kind, request.destination_id) {
        // Last of all, because a copy of a world may open for it.
        (2, Some(point)) => travel::way_into(world, uid, point, to),
        (3, _) if transport.is_some() => Err(HAS_TRANSPORT),
        (3, _) => travel::may_enter(world, uid, to.layer).map(|()| to),
        (5, _) if !newbie => Err(OVER_LEVEL_20),
        _ => Ok(to),
    };
    let to = match to {
        Ok(to) => to,
        Err(code) => {
            let refused = TeleportResponse::Status { code };
            world.send(session, Packet::TeleportResponse(refused));
            return Ok(());
        }
    };
    if price.gold > 0 {
        let c = &mut world
            .player_mut(uid)
            .expect("a character in the game has a player")
            .character;
        c.gold -= price.gold;
        tell_gold(world, uid, 0);
        world.take_tax(model, price.tax);
    }
    for item in price.items {
        for left in take(world, uid, item, 1) {
            tell_left(world, session, &left, FOR_THE_WAY);
        }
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
/// without service 7, all but the seven town gates in the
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
    let building = match (world.gate(id), teleporter(world, uid, id)) {
        (_, None) => Err(NO_OBJECT),
        (None, _) => Err(NO_TELEPORTER),
        (Some(gate), _) if distance(at, gate.position) > GATE_REACH => Err(TOO_FAR),
        (Some(gate), _) if !gate.services(table).contains(&RETURN_POINT_SERVICE) => {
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

/// Entity `uid` as a teleporter for the character `who`: `Some(Some(..))` with its model, its
/// place, its reach and its services for an NPC or a gate building, `Some(None)` for any other
/// entity, `None` for an id that names nothing.
fn teleporter(world: &World, who: u32, uid: u32) -> Option<Option<(u32, Position, f32, Vec<u8>)>> {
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
        let mut services = gate.services(refdata.teleports());
        services.extend(world.passage(who, uid).map(|_| PASSAGE));
        return Some(Some((gate.ref_id, gate.position, GATE_REACH, services)));
    }
    let named = world.monster(uid).is_some()
        || world.player(uid).is_some()
        || world.ground_item(uid).is_some();
    named.then_some(None)
}

/// Where the gate `gate` takes the character `uid` that asks for its place number `way` in the
/// list that the gate gave (kind 3): where a module's gate leads it, unless the module bars it
/// ([`World::passage`]), or the one place of a gate that the character opened. Anything else is
/// 2 [F OpenVSRO, e404152d5].
fn leads(world: &World, uid: u32, gate: u32, way: Option<u8>) -> Result<Position, u16> {
    if let Some(passage) = world.passage(uid, gate) {
        if let Some(code) = passage.barred {
            return Err(code);
        }
        let to = way.and_then(|way| passage.ways.get(usize::from(way)));
        return to.copied().ok_or(NO_TARGET);
    }
    let name = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character
        .name;
    let opened = world.gate(gate).and_then(|gate| gate.opened.as_ref());
    let own = opened.filter(|gate| gate.by == *name && way == Some(0));
    own.map(|gate| gate.to).ok_or(NO_TARGET)
}

/// What a teleport costs: gold, with the `tax` in it, and one piece of each of the items.
#[derive(Default)]
struct Price {
    gold: u64,
    tax: i64,
    items: Vec<u32>,
}

/// Where the teleporter that owns point `id` sends character `c` for `request`,
/// and for what; or the original's refusal. If the character has a
/// transport out, `transport` says whether that is in reach; `barred` is why the
/// character may not go to the destination it asks for, if a module minds; `leads` is where a gate
/// takes it with kind 3 ([`leads`]).
fn route(
    table: &TeleportTable,
    id: Option<u32>,
    c: &Character,
    transport: Option<bool>,
    barred: Option<u16>,
    leads: Result<Position, u16>,
    request: &TeleportRequest,
) -> Result<(Position, Price), u16> {
    let for_nothing = |to: Option<Position>| {
        let to = to.ok_or(NO_TARGET);
        to.map(|to| (to, Price::default()))
    };
    match request.kind {
        1 | 5 if transport.is_some() => Err(HAS_TRANSPORT),
        1 => for_nothing(travel::return_point(table, c)),
        2 if transport == Some(false) => Err(TRANSPORT_TOO_FAR),
        2 => {
            let from = id.ok_or(NO_TARGET)?;
            let to = request.destination_id;
            let to = to.expect("kind 2 carries its destination");
            let (to, link) = travel::link(table, from, to, c, transport.is_some(), barred)?;
            let is_new = c.max_level <= NEWBIE_LEVEL;
            let gold = if is_new { 0 } else { link.fee };
            let taken = link.restrictions.iter().filter_map(|it| match it {
                LinkRestriction::Takes(item) => Some(*item),
                _ => None,
            });
            let price = Price {
                gold,
                items: taken.collect(),
                ..Price::default()
            };
            Ok((to, price))
        }
        3 => leads.map(|to| (to, Price::default())),
        5 => for_nothing(match request.extra {
            Some(2) => c.returned_from,
            Some(3) => c.died_at,
            _ => None,
        }),
        _ => Err(UNKNOWN_KIND),
    }
}
