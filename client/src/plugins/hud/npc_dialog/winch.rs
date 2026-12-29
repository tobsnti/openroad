//! The line of the winch behind a gate of a fortress, which opens the gate or shuts it.
//!
//! Idea: the winch is an NPC, and the answer to its selection (0xB045) says how its gate is. The
//! members of the guild that holds the fortress see the line, and those with a post for the
//! battle can pick it [F OpenVSRO, e404152d5]. The server checks both for itself.

use bevy::prelude::*;
use packets::agent::entity_spawn::STRUCTURE_OPEN;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::model::{end_talk, NpcDialogState};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::net::NetOut;

const OPENS: (&str, &str) = ("SN_FORTRESS_STRUCTURE_OPERATE_OPEN", "Opens the gate.");
const SHUTS: (&str, &str) = ("SN_FORTRESS_STRUCTURE_OPERATE_CLOSE", "Closed the gate.");

const SHUT: u16 = 0;

/// The state of the gate whose winch was selected last. `None` after another NPC.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct WinchGate(pub Option<u16>);

/// What the winch in this fortress offers the player `name`: the label, what it asks the server
/// for, and whether the player's post is up to it. Nothing if the gate is destroyed.
pub fn line(
    gate: &WinchGate,
    (fortress_id, holders): (u32, &FortressHolders),
    (roster, name): (&GuildRoster, &str),
) -> Option<((&'static str, &'static str), SiegeAsk, bool)> {
    let (label, state) = match gate.0? {
        SHUT => (OPENS, STRUCTURE_OPEN),
        STRUCTURE_OPEN => (SHUTS, SHUT),
        _ => return None,
    };
    let may = holders.battle_post(fortress_id, roster, name)?;
    Some((label, SiegeAsk::Gate { fortress_id, state }, may))
}

/// The gate moves, and the talk is over [F OpenVSRO, e404152d5].
pub fn end_with_the_gate(
    mut answers: MessageReader<SiegeResponse>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut state: ResMut<NpcDialogState>,
) {
    let mut done = answers.read().filter_map(|answer| match answer {
        SiegeResponse::Done(done) => Some(done),
        SiegeResponse::Refused { .. } => None,
    });
    if done.any(|done| matches!(done, SiegeDone::GateSet { .. })) {
        end_talk(&out, &ids, &mut state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::community::guild::test::{member, record};

    /// The master of the guild that `record` makes has this post in it, and `holder` holds the
    /// fortress 1.
    fn offered(
        gate: Option<u16>,
        holder: &str,
        post: u8,
    ) -> Option<(&'static str, SiegeAsk, bool)> {
        let mut own = member("Master", true);
        own.fortress_position = post;
        let mut guild = record();
        guild.members = vec![own];
        let roster = GuildRoster {
            data: Some(guild),
            ..default()
        };
        let holders = FortressHolders::with(1, holder, "Master");
        let offered = line(&WinchGate(gate), (1, &holders), (&roster, "Master"));
        offered.map(|((_, label), ask, may)| (label, ask, may))
    }

    #[test]
    fn a_winch_opens_a_shut_gate_and_shuts_an_open_one() {
        let own = record().name;
        let to = |state| SiegeAsk::Gate {
            fortress_id: 1,
            state,
        };
        for post in [1, 2, 4] {
            let opens = Some(("Opens the gate.", to(2), true));
            assert_eq!(offered(Some(0), &own, post), opens);
            let shuts = Some(("Closed the gate.", to(0), true));
            assert_eq!(offered(Some(2), &own, post), shuts);
        }
        for post in [0, 8, 16, 32] {
            let (.., may) = offered(Some(0), &own, post).unwrap();
            assert!(!may, "the post {post}");
        }
        assert_eq!(offered(Some(1), &own, 1), None, "it is destroyed");
        assert_eq!(offered(None, &own, 1), None, "another NPC");
        assert_eq!(offered(Some(0), "Blues", 1), None, "another's fortress");
    }
}
