//! Decoded server packets that no system in the client reads yet.
//!
//! `packets!` decodes every opcode it registers and fans the packet out as its
//! typed message. A type that nothing reads is then dropped as quietly as an
//! opcode without a decoder, which `dispatch_packet` already reports, so a run
//! looks clean while the server's data goes nowhere. [`DECODED_UNREAD`] names
//! those types, and the receive loop says so once per opcode. A test keeps the
//! list true in both directions, as `NOT_YET_WIRED` does for keys: every
//! server-to-client type that no client code reads is on it, and a type that
//! gains a reader has to come off.

use std::collections::HashSet;

use bevy::log::{debug, warn};

/// Server-to-client opcodes that `packets!` decodes and no client system
/// reads, with the type each one decodes to.
pub(super) const DECODED_UNREAD: &[(u16, &str)] = &[
    // The handshake reads the first one off the socket; one that comes later,
    // through the receive loop, has no reader.
    (0x2001, "ModuleIdentification"),
    (0x2113, "XTrapIdentification"),
    (0xA100, "PatchResponse"),
    (0xA104, "NoticeResponse"),
    (0x34BE, "ServerTime"),
    (0x304D, "DropUnlocked"),
    (0x3C80, "AcademyUpdate"),
    (0x3C81, "AcademyData"),
    (0xB470, "AcademyCreationResponse"),
    (0xB471, "AcademyDisbandAck"),
    (0xB472, "AcademyInviteAck"),
    (0xB473, "AcademyExpelAck"),
    (0xB474, "AcademyLeaveAck"),
    (0xB475, "AcademyGraduateAck"),
    (0xB476, "AcademyForcedGraduationAck"),
    (0xB477, "AcademyNoticeEditAck"),
    (0xB478, "AcademyRankingResponse"),
    (0x747E, "AcademyMatchJoinNotify"),
    (0xB47A, "AcademyMatchCreationResponse"),
    (0xB47B, "AcademyMatchEditedResponse"),
    (0xB47C, "AcademyMatchDeleteResponse"),
    (0xB47D, "AcademyMatchListResponse"),
    (0xB47E, "AcademyMatchJoinAck"),
    (0xB05B, "TransitionCastingCancelResponse"),
    (0xB202, "MasterySkillLevelDownResponse"),
    (0xB203, "MasteryLevelDownResponse"),
    (0xB059, "TeleportRecallResponse"),
    (0x30D2, "StateBoard"),
    (0xB105, "GuildElectionStartAck"),
    (0xB106, "GuildElectionRoster"),
    (0xB107, "GuildElectionVoteAck"),
    (0xB501, "GuildGpHistoryResponse"),
    (0x3109, "GuildWarInfo"),
    (0x30EF, "GuildRelationUpdate"),
    (0x385F, "SiegeUpdate"),
    // Another guild's declaration, in the body the client sends its own with.
    (0x7110, "GuildWarStartRequest"),
    (0xB110, "GuildWarStartAck"),
    (0xB112, "GuildWarEndAck"),
    (0xB114, "GuildWarRewardAck"),
    (0x30CA, "PetStateUpdate"),
    (0x30E6, "JobProgressUpdate"),
    (0xB0E5, "JobRewardResponse"),
    (0xB461, "StallNetworkSearchResponse"),
    (0xB463, "StallNetworkBuyResponse"),
    // The client slows a body by the mask of its ailments in 0x3057.
    (0x3200, "EntityHwanSpeedUpdate"),
];

/// Logs a decoded packet whose type nothing reads: `warn` on the first frame
/// of the opcode, `debug` after it, so a chatty opcode cannot flood the log.
pub(super) fn report_unread(opcode: u16, len: usize, reported: &mut HashSet<u16>) {
    let Some((_, name)) = DECODED_UNREAD.iter().find(|(listed, _)| *listed == opcode) else {
        return;
    };
    if reported.insert(opcode) {
        warn!(
            "network: {opcode:#06X} {name} ({len} bytes) decoded, but nothing reads it yet; \
             repeats at debug"
        );
    } else {
        debug!("network: {opcode:#06X} {name} ({len} bytes) decoded, nothing reads it");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::path::Path;

    use regex::Regex;

    use super::DECODED_UNREAD;
    use crate::plugins::settings::keymap::tests::{client_sources, shipping_code};

    /// The list against the three places that hold its parts: the registry
    /// says what is decoded, the client's code what is read, and the ledger's
    /// Direction column what the server sends. That column agrees with the
    /// registry's own (`scripts/check_opcode_ledger.py`). The range is no rule:
    /// `0x6005` arrives although it is a `0x6xxx`.
    #[test]
    fn every_decoded_server_packet_is_either_read_or_declared_unread() {
        let directions = ledger_directions();
        let read = read_by_client();
        // Positive control, one plain and one path-qualified reader: a scan
        // that finds nothing must fail here instead of listing everything.
        for known in ["GlobalStateUpdate", "BuffAdd"] {
            assert!(
                read.contains(known),
                "the client reads {known}; the scan is broken"
            );
        }

        let unread: BTreeSet<(u16, String)> = decoded()
            .into_iter()
            .filter(|entry| {
                let direction = directions.get(entry).unwrap_or_else(|| {
                    panic!(
                        "{:#06X} {} has no ledger row; run scripts/check_opcode_ledger.py",
                        entry.0, entry.1
                    )
                });
                direction.contains("S→C") || direction.trim() == "both"
            })
            .filter(|(_, name)| !read.contains(name))
            .collect();
        let listed: BTreeSet<(u16, String)> = DECODED_UNREAD
            .iter()
            .map(|&(opcode, name)| (opcode, name.to_string()))
            .collect();

        let missing: Vec<String> = unread.difference(&listed).map(show).collect();
        assert!(
            missing.is_empty(),
            "the server sends these, we decode them, and nothing reads them; \
             read them or list them in DECODED_UNREAD:\n  {}",
            missing.join("\n  ")
        );
        // The list must not outlive its reason: a listed type that gained a
        // reader would warn about packets that are read.
        let stale: Vec<String> = listed.difference(&unread).map(show).collect();
        assert!(
            stale.is_empty(),
            "these are read now, or no longer decoded server packets; \
             take them off DECODED_UNREAD:\n  {}",
            stale.join("\n  ")
        );
    }

    fn show((opcode, name): &(u16, String)) -> String {
        format!("{opcode:#06X} {name}")
    }

    fn opcode(hex: &str) -> u16 {
        u16::from_str_radix(hex, 16).expect("four hex digits")
    }

    /// A file of the repository, read when the test runs.
    fn repo_file(path: &str) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// What `packets!` decodes, by opcode and type: its plain entries and its
    /// `inbound` section. The `outbound` section is only ever encoded, and it
    /// comes last, so the scan stops there.
    fn decoded() -> Vec<(u16, String)> {
        let lib = shipping_code(&repo_file("packets/src/lib.rs"));
        let registry = Regex::new(r"(?ms)^packets!\s*\{(.*?)\n\}")
            .unwrap()
            .captures(&lib)
            .and_then(|found| found.get(1))
            .expect("the packets! registry")
            .as_str();
        let decodable = Regex::new(r"\boutbound\s*\{")
            .unwrap()
            .split(registry)
            .next()
            .unwrap_or_default();
        Regex::new(r"0x([0-9A-Fa-f]{4})\s*=>\s*(\w+)")
            .unwrap()
            .captures_iter(decodable)
            .map(|entry| (opcode(&entry[1]), entry[2].to_string()))
            .collect()
    }

    /// The Direction cell of every ledger row, by opcode and type. An opcode
    /// with a body per direction has one row for each.
    fn ledger_directions() -> HashMap<(u16, String), String> {
        let ledger = repo_file("docs/protocol/opcodes.md");
        Regex::new(r"(?m)^\|\s*`?0x([0-9A-Fa-f]{4})`?\s*\|\s*`?(\w+)`?\s*\|([^|]*)\|")
            .unwrap()
            .captures_iter(&ledger)
            .map(|row| ((opcode(&row[1]), row[2].to_string()), row[3].to_string()))
            .collect()
    }

    /// The types client code reads: a `MessageReader` of the type under any
    /// path, or a `Packet::` arm, which is how a reader of the whole `Packet`
    /// stream (`game_scene`) takes them.
    fn read_by_client() -> HashSet<String> {
        let reader = Regex::new(r"MessageReader<\s*(?:\w+::)*(\w+)\s*>|\bPacket::(\w+)").unwrap();
        let mut read = HashSet::new();
        for text in client_sources() {
            for found in reader.captures_iter(&text) {
                let name = found
                    .get(1)
                    .or_else(|| found.get(2))
                    .expect("one form matched");
                read.insert(name.as_str().to_string());
            }
        }
        read
    }
}
