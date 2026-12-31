use bytes::Bytes;
use packets::agent::entity_spawn::{SingleTail, SpawnedEntity};
use packets::agent::prelude::GROUP_SPAWN;
use packets::global::ModuleIdentification;
use packets::Packet;

use sro_net::frame::SilkroadFrame;

pub mod connection;
mod handshake;
pub mod out;
pub mod response_lock;

fn module_identification_frame() -> SilkroadFrame {
    let payload: Bytes = ModuleIdentification::client().into();
    SilkroadFrame::Packet {
        opcode: 0x2001,
        encrypted: 1,
        crc: 0,
        count: 0,
        data: payload,
    }
}

/// Logs what the spawn parser noted, one warning each, under the parser's own
/// log target: these are the lines it logged itself before the notes became
/// data, and the bench counts them by text.
pub fn log_spawn_notes(parsed: &packets::agent::entity_spawn::GroupSpawnParse) {
    for note in &parsed.notes {
        bevy::log::warn!(target: "client::net::entity_spawn", "{note}");
    }
}

/// Reads a single spawn (0x3015) to its end, who it is and how that came into sight, or says
/// that it did not, under the parser's log target and in the words the bench counts an
/// unparsed spawn record by — the group frames' notes say it the same way.
pub fn read_single_spawn(
    raw: &[u8],
    resolver: &impl packets::agent::entity_spawn::RefResolver,
) -> Option<(SpawnedEntity, SingleTail)> {
    let read = packets::agent::entity_spawn::parse_single_spawn(raw, resolver);
    if read.is_none() {
        bevy::log::warn!(
            target: "client::net::entity_spawn",
            "entity_spawn: could not parse spawn record of a single spawn, {} bytes: {}",
            raw.len(),
            packets::hexdump(raw, 192)
        );
    }
    read
}

/// One group spawn/despawn, read as the original reads it [V original handler]:
/// 0x3017 opens a group with its kind and record count, each 0x3019 appends its
/// whole body to one buffer, and 0x3018 reads that buffer once. The records are
/// one stream across the data packets and differ in length, so a record may
/// straddle two packets; a packet read on its own loses that record and every
/// one behind it. Groups do not nest: a begin starts a new buffer. The game
/// scene and the headless netcheck both read groups through it.
#[derive(Default)]
pub struct GroupSpawnBuffer {
    /// The open group's (spawning, count), from its begin to its end.
    open: Option<(bool, u16)>,
    data: Vec<u8>,
}

impl GroupSpawnBuffer {
    /// Take the next packet in wire order; at a group's end, its (spawning,
    /// count, joined data) for `parse_group_spawn`.
    pub fn read(&mut self, packet: &Packet) -> Option<(bool, u16, &[u8])> {
        match packet {
            Packet::GroupEntitySpawnBegin(begin) => {
                self.open = Some((begin.kind == GROUP_SPAWN, begin.count));
                self.data.clear();
            }
            Packet::GroupEntitySpawnData(data) => {
                if self.open.is_some() {
                    self.data.extend_from_slice(&data.raw);
                } else {
                    bevy::log::warn!(
                        "network: GroupEntitySpawnData without a preceding begin; ignoring"
                    );
                }
            }
            Packet::GroupEntitySpawnEnd(_) => {
                let Some((spawning, count)) = self.open.take() else {
                    bevy::log::warn!(
                        "network: GroupEntitySpawnEnd without a preceding begin; ignoring"
                    );
                    return None;
                };
                return Some((spawning, count, self.data.as_slice()));
            }
            _ => {}
        }
        None
    }
}
