//! Gate buildings stand where `teleportbuilding.txt` places them, as the vSRO
//! server stood the Jangan gate (ref 2094 at 25000 / 1254, -6, 1374, 20 of 20
//! records) [V capture, peer vSRO]. They are no NPCs: the original client
//! knows them as teleport gates and reads their selection with another layout
//! [V original handler]. Each of the user's 55 placed buildings owns a
//! teleporter (`teleportdata.txt`), whose row gives it its services
//! ([`teleport::services`]); a teleport from one reaches 320, the original's
//! reach for a building [V original server].

use bytes::{BufMut, BytesMut};
use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::prelude::{CloseTalkResponse, SelectEntityResponse, TalkResponse};
use packets::Packet;

use crate::store::Position;
use crate::teleport;
use crate::world::World;

#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub ref_id: u32,
    pub position: Position,
}

/// The 12 bytes after a building's position in its spawn record, all 20 of
/// the Jangan gate's alike [V capture, peer vSRO]; their layout is [U].
const RECORD_TAIL: [u8; 12] = [1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];

/// The code the vSRO server refused a talk at the Jangan gate with, option 1,
/// 4 of 4 [V capture, peer vSRO]. No talk at a building was ever accepted, so
/// every talk is refused; one about an offered option is [U].
const TALK_REFUSED: u16 = 3;

/// The code the vSRO server answered closing a talk at the Jangan gate with,
/// 6 of 8 [V capture, peer vSRO]; when it answered `01` instead is [U].
const NOT_TALKING: u16 = 0x1C0D;

/// The teleport gates whose selection the original client reads with more
/// fields, picked by codename [V original handler]; what to send for them is
/// [U], so their selection is not answered.
const SPECIAL: [&str; 4] = [
    "STORE_TOMB_GATE_IN",
    "STORE_DESERT_MERCHANT_HUNTER_GATE",
    "STORE_DESERT_THIEF_GATE",
    "INS_TEMPLE_SETH_TELEPORT",
];

/// The building as its record in a group spawn shows it.
pub(crate) fn entity(uid: u32, gate: &Gate) -> SpawnedEntity {
    SpawnedEntity {
        ref_id: gate.ref_id,
        unique_id: uid,
        position: gate.position.into(),
        name: None,
        guild: None,
        movement: None,
        state: None,
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Structure { tail: RECORD_TAIL },
    }
}

/// The answer to selecting gate `uid`, as the vSRO server answered for the
/// Jangan gate (`01 0c000000 02 07 08 0000`, 11 of 11): the building's
/// services, then two bytes for a building of a listed fortress, as for an
/// NPC ([`crate::refdata::RefData::in_listed_fortress`]). The original writes
/// a building's services so [V original server]; in the user's data the
/// seven town gates offer 7 and 8, `STORE_TD_GATE` 9, 45 buildings 8 and two
/// none. `None` for a gate of [`SPECIAL`].
pub(crate) fn selection(world: &World, uid: u32, gate: &Gate) -> Option<SelectEntityResponse> {
    let owner = i32::try_from(gate.ref_id).ok()?;
    let building = world.refdata().teleports().buildings.get(&owner)?;
    if SPECIAL.contains(&building.codename.as_str()) {
        return None;
    }
    let services = teleport::services(world.refdata().teleports(), gate.ref_id);
    let mut tail = BytesMut::new();
    tail.put_u8(u8::try_from(services.len()).expect("three services at most"));
    tail.put_slice(&services);
    if world.refdata().in_listed_fortress(gate.ref_id) {
        tail.put_u16_le(0);
    }
    Some(SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    })
}

/// A talk at a gate building is refused ([`TALK_REFUSED`]).
pub(crate) fn talk_refusal() -> Packet {
    Packet::TalkResponse(TalkResponse::Failure(TALK_REFUSED))
}

/// Closing a talk at a gate building is answered [`NOT_TALKING`].
pub(crate) fn close_answer() -> Packet {
    Packet::CloseTalkResponse(CloseTalkResponse::Failure(NOT_TALKING))
}
