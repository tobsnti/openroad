//! Bounds-checked little-endian reader for the decoding of the group-spawn
//! payload (0x3019), whose records need the itemdata/characterdata tables to
//! select their layout (see `entity_spawn.rs`). The wire-block shapes
//! themselves (position, character state) are defined in
//! `crate::agent::character_data`; this reader just decodes them
//! `Option`-fashion so a malformed or truncated record fails safe (and keeps a
//! byte offset for diagnostics) instead of erroring through `std::io`.

use crate::agent::character_data::{ActiveBuff, EntityMovement, EntityState, SpawnPosition};
use crate::agent::entity_spawn::RefResolver;
#[cfg(feature = "bevy")]
use bevy::prelude::Component;

/// A player's guild affiliation, from the spawn record's guild block. Attached
/// to the spawned entity so the nameplate can draw the guild line under the
/// name.
///
/// Only constructed for a **non-empty** guild name: guildless players are on
/// the wire as an empty string, not as an absent block.
#[cfg_attr(feature = "bevy", derive(Component))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildTag {
    pub name: String,
    /// The guild-granted nickname. Parsed and carried because the record
    /// provides it; no consumer yet.
    pub granted_nick: String,
}

/// Bounds-checked little-endian reader.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// The current read offset into the buffer.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Move the read offset to `pos` (used to resume behind a record whose
    /// width was derived, see `entity_spawn::recover_unknown_record`).
    pub fn seek(&mut self, pos: usize) -> Option<()> {
        (pos <= self.buf.len()).then(|| self.pos = pos)
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }

    /// The next `N` bytes.
    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    /// A u16-length-prefixed string (lossy UTF-8; SRO names are single-byte).
    pub fn string(&mut self) -> Option<String> {
        let len = self.u16()? as usize;
        let bytes = self.take(len)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn position(&mut self) -> Option<SpawnPosition> {
        Some(SpawnPosition {
            region: self.u16()?,
            x: self.f32()?,
            y: self.f32()?,
            z: self.f32()?,
            heading: self.u16()?,
        })
    }

    /// The movement block, read by [`EntityMovement::read`], the one reader
    /// of this block.
    pub fn movement(&mut self) -> Option<EntityMovement> {
        let mut cursor = std::io::Cursor::new(self.buf.get(self.pos..)?);
        let movement = EntityMovement::read(&mut cursor).ok()?;
        self.pos += cursor.position() as usize;
        Some(movement)
    }

    /// Read the character-state block: `life, unk, motion, body` (4×u8),
    /// walk/run/berserk speeds (3×f32), then a `u8` buff count and that many
    /// active-buff entries of 8 bytes, an aura's of 9.
    pub fn character_state(&mut self, resolver: &impl RefResolver) -> Option<EntityState> {
        let life_state = self.u8()?;
        let unk = self.u8()?;
        let motion_state = self.u8()?;
        let body_state = self.u8()?;
        let walk_speed = self.f32()?;
        let run_speed = self.f32()?;
        let hwan_speed = self.f32()?;
        let buff_count = self.u8()?;
        let mut buffs = Vec::with_capacity(buff_count as usize);
        for _ in 0..buff_count {
            let ref_skill_id = self.u32()?;
            let buff_instance_id = self.u32()?;
            let holder = match resolver.skill_is_aura(ref_skill_id) {
                true => Some(self.u8()?),
                false => None,
            };
            buffs.push(ActiveBuff {
                ref_skill_id,
                buff_instance_id,
                holder,
            });
        }
        Some(EntityState {
            life_state,
            unk,
            motion_state,
            body_state,
            walk_speed,
            run_speed,
            hwan_speed,
            buffs,
        })
    }

    /// Read the guild block: name string, a u32, nick string, then 14 bytes.
    /// The u32 and the 14 bytes are [U]; go-sro's `WriteGuild` calls them the
    /// guild id, crest revision, union id, union crest revision and two flag
    /// bytes. The name and nick come back as the [`GuildTag`], then the u32
    /// behind the name and the 14 bytes.
    ///
    /// The block is **always present**, guild or not: a guildless player sends
    /// a zero-length name and the same zeroed tail, so this is not conditional
    /// on membership. `None` (a short read) aborts the record like every other
    /// parse failure here.
    ///
    /// The captured player records are all guildless; a guilded player's
    /// block is read as go-sro's `WriteGuild` writes it [U].
    pub fn guild(&mut self) -> Option<(GuildTag, u32, [u8; 14])> {
        let name = self.string()?;
        let id = self.u32()?;
        let granted_nick = self.string()?;
        let tail = self.array()?;
        Some((GuildTag { name, granted_nick }, id, tail))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// The reader moves on by exactly the block's bytes: a trailing sentinel
    /// is the next byte, for a destination of either width and for a turn.
    #[test]
    fn movement_reads_exactly_its_block() {
        // An overworld destination: 3 × u16.
        let mut b: Vec<u8> = vec![1, 0];
        b.extend_from_slice(&0x60A8u16.to_le_bytes());
        b.extend_from_slice(&[1, 0, 2, 0, 3, 0]);
        b.push(0xEE);
        let mut r = Reader::new(&b);
        let m = r.movement().unwrap();
        assert_eq!((m.dest_x, m.dest_y, m.dest_z), (Some(1), Some(2), Some(3)));
        assert_eq!(r.u8(), Some(0xEE));

        // A dungeon destination: 3 × i32.
        let mut b: Vec<u8> = vec![1, 0];
        b.extend_from_slice(&0x8001u16.to_le_bytes());
        b.extend_from_slice(&(-5i32).to_le_bytes());
        b.extend_from_slice(&[0; 8]);
        b.push(0xEE);
        let mut r = Reader::new(&b);
        assert_eq!(r.movement().unwrap().dest_x, Some(-5));
        assert_eq!(r.u8(), Some(0xEE));

        // A standing turn: source byte + heading.
        let b: Vec<u8> = vec![0, 1, 1, 0xEC, 0x2F, 0xEE];
        let mut r = Reader::new(&b);
        let m = r.movement().unwrap();
        assert_eq!((m.source, m.angle), (Some(1), Some(0x2FEC)));
        assert_eq!(r.u8(), Some(0xEE));

        // A short block fails and moves nothing.
        let b: Vec<u8> = vec![1, 0, 0xA8];
        let mut r = Reader::new(&b);
        assert_eq!(r.movement(), None);
        assert_eq!(r.pos(), 0);
    }
}
