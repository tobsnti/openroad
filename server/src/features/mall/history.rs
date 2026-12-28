//! When an account got silk, and how much (0x711A) [F OpenVSRO, e404152d5].

use packets::agent::mall::{SilkHistoryEntry, SilkHistoryRequest, SilkHistoryResponse};
use packets::Packet;

use super::silk::Silk;
use crate::clock::{server_time, unix_now};
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(history, Phases::GAME);
}

/// How far back each period goes, the first of them 1.
const DAYS: [u64; 4] = [1, 7, 30, 90];

/// 0x711A. The newest grant stands first; how the original orders them is not
/// known [U].
fn history(
    world: &mut World,
    session: SessionId,
    request: SilkHistoryRequest,
) -> Result<(), Reason> {
    let account = world.jid(world.uid(session)?).ok_or(Reason::NotHandled)?;
    let SilkHistoryRequest { list, period } = request;
    if period == SilkHistoryRequest::CANCEL {
        return Ok(());
    }
    let days = DAYS.get(usize::from(period).wrapping_sub(1));
    let days = days.ok_or(Reason::NotHandled)?;
    let since = unix_now().saturating_sub(days * 24 * 60 * 60);
    // The first list is that of the first kind of silk.
    let grants = world.state::<Silk>().grants.iter().map(|(_, grant)| grant);
    let listed = grants.filter(|grant| {
        grant.account == account && grant.kind.checked_add(1) == Some(list) && grant.at >= since
    });
    let mut entries: Vec<SilkHistoryEntry> = listed
        .map(|grant| SilkHistoryEntry {
            amount: grant.amount,
            at: server_time(grant.at),
        })
        .collect();
    entries.reverse();
    let answer = SilkHistoryResponse {
        list,
        period,
        result: 0,
        entries,
    };
    world.send(session, Packet::SilkHistoryResponse(answer));
    Ok(())
}
