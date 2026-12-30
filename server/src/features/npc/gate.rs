//! How a click on a gate building is answered. It is no NPC: the original
//! client knows it as a teleport gate and reads its selection with another
//! layout [V original handler].

use bytes::{BufMut, BytesMut};
use packets::agent::prelude::SelectEntityResponse;

use crate::placed::{Gate, PASSAGE};
use crate::store::Position;
use crate::world::World;

/// The teleport gates whose selection the original client reads with more
/// fields that this server has no module for, picked by codename [V original handler]; what to
/// send for them is [U], so their selection is not answered. The desert gates and the one to Seth
/// are not of them: what a module says of them stands before their services
/// ([`crate::registrar::Registrar::greeting`]).
const SPECIAL: [&str; 1] = ["STORE_TOMB_GATE_IN"];

/// The answer to selecting gate `uid`, as the vSRO server answered for the
/// Jangan gate (`01 0c000000 02 07 08 0000`, 11 of 11): what the modules say of the
/// gate, none for that one, the building's services, then the tax of its fortress, if
/// it has one, as for an NPC ([`crate::refdata::RefData::fortress_of`]). The original
/// writes a building's services so [V original server]; in the user's data the seven
/// town gates offer 7 and 8, `STORE_TD_GATE` 9, 45 buildings 8 and two none. A gate that
/// a character opened, or that a module put up ([`crate::registrar::Registrar::passage`]),
/// says where it leads after that ([`way`]). `None` for a gate of [`SPECIAL`].
pub(crate) fn selection(
    world: &World,
    character: u32,
    uid: u32,
    gate: &Gate,
) -> Option<SelectEntityResponse> {
    let owner = i32::try_from(gate.ref_id).ok()?;
    let building = world.refdata().teleports().buildings.get(&owner)?;
    if SPECIAL.contains(&building.codename.as_str()) {
        return None;
    }
    let passage = world.passage(character, uid);
    let mut services = gate.services(world.refdata().teleports());
    services.extend(passage.as_ref().map(|_| PASSAGE));
    let mut tail = BytesMut::new();
    tail.put_slice(&world.greeting(character, uid));
    tail.put_u8(u8::try_from(services.len()).expect("four services at most"));
    tail.put_slice(&services);
    if world.refdata().fortress_of(gate.ref_id).is_some() {
        tail.put_i16_le(world.tax_percent(gate.ref_id, None));
    }
    match (&gate.opened, &passage) {
        (Some(opened), _) => way(&mut tail, &[opened.to]),
        (None, Some(passage)) => way(&mut tail, &passage.ways),
        (None, None) => {}
    }
    Some(SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    })
}

/// The places that a gate leads to: their number, then each by its kind. The ones there are
/// here have kind 2, their region and three whole numbers; kind 1 would name a teleport point,
/// and 0 be nothing [F OpenVSRO, e404152d5].
fn way(tail: &mut BytesMut, to: &[Position]) {
    const PLACE: u8 = 2;
    tail.put_u8(u8::try_from(to.len()).expect("a handful of places"));
    for place in to {
        tail.put_u8(PLACE);
        tail.put_u16_le(place.region);
        for along in [place.x, place.y, place.z] {
            tail.put_i32_le(along as i32);
        }
    }
}
