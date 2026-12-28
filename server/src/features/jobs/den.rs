//! The thieves' den: a teleporter lets nobody in who belongs to the traders or the hunters,
//! in its suit or out of it [F OpenVSRO, e404152d5].

use packets::agent::job::Job;

use super::{career, character};
use crate::registrar::Registrar;

/// The teleport point in the den.
const DEN: &str = "GATE_TD";

const ONLY_FOR_THIEVES: u16 = 0x1C18;

pub(super) fn register(r: &mut Registrar) {
    r.bars_gate(|world, uid, to| {
        let job = career(world, character(world, uid).id).job;
        let hunts_thieves = matches!(job, Some(Job::Trader | Job::Hunter));
        (to.codename == DEN && hunts_thieves).then_some(ONLY_FOR_THIEVES)
    });
}
