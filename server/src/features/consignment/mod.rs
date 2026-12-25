//! The consignment trade, as far as the server holds it: no listings yet.

#[cfg(test)]
mod tests;

use packets::agent::prelude::{ConsignmentListRequest, ConsignmentListResponse};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(list, Phases::GAME);
}

/// 0x750E, which the original client sends after the entry. There are no
/// listings, so the answer is success with none, as the vSRO server answered
/// both captured requests (`01 00`) [V capture, peer vSRO].
fn list(world: &mut World, session: SessionId, _: ConsignmentListRequest) -> Result<(), Reason> {
    let none = ConsignmentListResponse {
        result: 1,
        count: Some(0),
        listings: Vec::new(),
        error: None,
    };
    world.send(session, Packet::ConsignmentListResponse(none));
    Ok(())
}
