//! How a click on a gate building is answered. It is no NPC: the original
//! client knows it as a teleport gate and reads its selection with another
//! layout [V original handler].

use bytes::{BufMut, BytesMut};
use packets::agent::prelude::SelectEntityResponse;

use crate::placed::{Gate, Opened};
use crate::world::World;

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
/// none. A gate that a character opened says where it leads after that
/// ([`way`]). `None` for a gate of [`SPECIAL`].
pub(crate) fn selection(world: &World, uid: u32, gate: &Gate) -> Option<SelectEntityResponse> {
    let owner = i32::try_from(gate.ref_id).ok()?;
    let building = world.refdata().teleports().buildings.get(&owner)?;
    if SPECIAL.contains(&building.codename.as_str()) {
        return None;
    }
    let services = gate.services(world.refdata().teleports());
    let mut tail = BytesMut::new();
    tail.put_u8(u8::try_from(services.len()).expect("four services at most"));
    tail.put_slice(&services);
    if world.refdata().in_listed_fortress(gate.ref_id) {
        tail.put_u16_le(0);
    }
    if let Some(opened) = &gate.opened {
        way(&mut tail, opened);
    }
    Some(SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    })
}

/// The places that a gate leads to: their number, then each by its kind. The one there is
/// here has kind 2, its region and three whole numbers; kind 1 would name a teleport point,
/// and 0 be nothing [F OpenVSRO, e404152d5].
fn way(tail: &mut BytesMut, opened: &Opened) {
    const PLACE: u8 = 2;
    tail.put_slice(&[1, PLACE]);
    tail.put_u16_le(opened.to.region);
    for along in [opened.to.x, opened.to.y, opened.to.z] {
        tail.put_i32_le(along as i32);
    }
}
