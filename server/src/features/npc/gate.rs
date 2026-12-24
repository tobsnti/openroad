//! How a click on a gate building is answered. It is no NPC: the original
//! client knows it as a teleport gate and reads its selection with another
//! layout [V original handler].

use bytes::{BufMut, BytesMut};
use packets::agent::prelude::{CloseTalkResponse, SelectEntityResponse, TalkResponse};
use packets::Packet;

use crate::placed::{services, Gate};
use crate::world::World;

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
    let services = services(world.refdata().teleports(), gate.ref_id);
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
pub(crate) fn talk_refusal() -> TalkResponse {
    TalkResponse::Failure(TALK_REFUSED)
}

/// Closing a talk at a gate building is answered [`NOT_TALKING`].
pub(crate) fn close_answer() -> Packet {
    Packet::CloseTalkResponse(CloseTalkResponse::Failure(NOT_TALKING))
}
