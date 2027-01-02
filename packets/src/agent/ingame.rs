//! Post-join in-game packets (self-spawn foundation).
//!
//! After the `CharacterJoinRequest`/`CharacterJoinResponse` handshake
//! (`lobby.rs`), the agent server streams the character into the world:
//! `CharacterDataBegin` → `CharacterData` (the big blob) → `CharacterDataEnd`,
//! plus a `CelestialPosition` carrying the server time and the player's unique
//! id. Once the client has loaded, it answers with `GameReady`.
//!
//! Two shapes here don't fit the derive-based (de)serialization, so both
//! hand-write the `TryFrom<Bytes>` / `From<_> for Bytes` conversions the
//! `packets!` macro relies on:
//!   * `CharacterDataBody` carries its body **unparsed** (`Bytes`) — the vSRO
//!     layout has type-dependent inventory items whose sizes need itemdata,
//!     which lives in the client. The body's wire structs and staged parser
//!     live in `agent::character_data`; the client calls it with its itemdata
//!     lookup (`ItemClassResolver`).
//!   * the framing/ready packets have **empty bodies**.
//!   * the movement packets (`MovementRequest`/`MovementResponse`) have a
//!     coordinate width that depends on the region flag, which the derive can't
//!     express — hand-written below.
//!
//! Also here: the logout flow (`LogoutRequest`/`LogoutResponse`/cancel/success,
//! 0x7005/0xB005/0x7006/0xB006/0x300A) driving the Esc system window's
//! Quit/Restart buttons.

use std::io::Read;

use crate::agent::barena::ArenaOffer;
use crate::agent::cursor::{put_string, Cursor};
use crate::agent::flagwar::FlagWarOffer;
use crate::agent::guild_war::GuildWarStartRequest;
use crate::agent::job::Job;
use crate::region::is_dungeon;
use crate::Message;
use byteorder::ReadBytesExt;
use bytes::{BufMut, Bytes, BytesMut};

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// 0x34A5 — marks the start of the character-data stream. Empty body.
#[derive(Message, Clone, Debug, Default)]
pub struct CharacterDataBegin;

/// 0x3013 — the character-data blob (between `CharacterDataBegin` and
/// `CharacterDataEnd`). Carried unparsed because decoding needs the client's
/// itemdata tables; see `agent::character_data::parse_character_info`. Named
/// `...Body` to avoid the collision with the lobby's `CharacterData` (the
/// char-list container).
#[derive(Message, Clone, Debug)]
pub struct CharacterDataBody {
    pub raw: Bytes,
}

/// 0x34A6 — marks the end of the character-data stream. Empty body. The client
/// treats this as "self-spawn complete" and answers with [`GameReady`].
#[derive(Message, Clone, Debug, Default)]
pub struct CharacterDataEnd;

/// 0x3020 — per-character celestial position sent on entering the world. The
/// `unique_id` is the **local player's** in-world id.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct CelestialPosition {
    pub unique_id: u32,
    /// The in-game **day counter** — not a moon phase. The original's
    /// handler feeds this `u16` straight into
    /// its in-game clock as the day, next to the hour and minute
    /// [V original handler]. The capture
    /// agrees: `packet_dump/0x3020.log` gives 471 then 503 across ~15 h of wall
    /// clock, which no phase index would do.
    pub day: u16,
    pub hour: u8,
    pub minute: u8,
}

/// 0x3027 — periodic celestial (time-of-day) update. No unique id.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct CelestialUpdate {
    /// The in-game day counter — see [`CelestialPosition::day`]. The
    /// `0x3027` handler reads the same three fields without the leading `u32`
    /// [V original handler].
    pub day: u16,
    pub hour: u8,
    pub minute: u8,
}

/// 0x34BE — the **real-world** server clock, pushed every ~10 minutes, packed
/// into one `u32`. Not to be confused with the in-game time-of-day clock
/// (`0x3020`/`0x3027`): this is the wall clock the original feeds into a C
/// `tm` and `mktime`.
///
/// The bit layout is read straight off the handler
/// [V original handler], which is a single
/// 4-byte read followed by:
///
/// ```text
/// tm_year = (v & 0x3F) + 100      // years since 1900 -> 2000 + (v & 0x3F)
/// tm_mon  = ((v >> 6) & 0x0F) - 1 // wire month is 1-based
/// tm_mday = (v >> 10) & 0x1F
/// tm_hour = (v >> 15) & 0x1F
/// tm_min  = (v >> 20) & 0x3F
/// tm_sec  = v >> 26               // top 6 bits
/// ```
///
/// [V] — the six captured samples in `packet_dump/0x34be.log` decode to
/// 2026-08-10 11:29:22 … 12:19:22, exactly ten minutes apart and matching the
/// dump's own timestamps to the second (the server's clock runs 7 h behind the
/// capture host's UTC).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct ServerTime {
    pub packed: u32,
}

impl ServerTime {
    /// Full year (the original adds 100 to get `tm_year`, i.e. 1900 + 100 + n).
    pub fn year(&self) -> u16 {
        2000 + (self.packed & 0x3F) as u16
    }

    /// 1-based month, as on the wire (the original subtracts 1 for `tm_mon`).
    pub fn month(&self) -> u8 {
        ((self.packed >> 6) & 0x0F) as u8
    }

    pub fn day(&self) -> u8 {
        ((self.packed >> 10) & 0x1F) as u8
    }

    pub fn hour(&self) -> u8 {
        ((self.packed >> 15) & 0x1F) as u8
    }

    pub fn minute(&self) -> u8 {
        ((self.packed >> 20) & 0x3F) as u8
    }

    pub fn second(&self) -> u8 {
        (self.packed >> 26) as u8
    }

    /// In seconds since 1970, by the clock of the place where the server is.
    pub fn unix_seconds(&self) -> u64 {
        let fields = [
            self.month(),
            self.day(),
            self.hour(),
            self.minute(),
            self.second(),
        ];
        let [month, day, hour, minute, second] = fields.map(i64::from);
        let date = [self.year().into(), month, day, hour, minute, second];
        crate::date::unix_seconds(date) as u64
    }
}

/// 0x3012 — client → server "loading finished / game ready". Empty body; the
/// server continues the spawn sequence once it arrives.
#[derive(Message, Clone, Debug, Default)]
pub struct GameReady;

/// 0x34B5 — server → client SERVER_AGENT_GAME_RESET: tear the world down and
/// reload (sent after a teleport commits). Capture-VERIFIED vSRO 1.188
/// (2026-08-07, `packet_dump/0x34b5.log`: `a7 61` = destination region
/// 0x61A7 — exactly where the relog landed). The server then goes COMPLETELY
/// silent (even HP ticks stop) until the client answers with
/// [`GameResetComplete`], after which it replays the CHARACTER_DATA stream
/// and waits for a second [`GameReady`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct GameReset {
    /// Destination region id.
    pub region: u16,
}

/// 0x34B6 — client → server CLIENT_AGENT_GAME_RESET_COMPLETE: the client
/// finished resetting and is ready for the post-teleport replay. Empty body.
#[derive(Message, Clone, Debug, Default)]
pub struct GameResetComplete;

// --- Hand-written wire conversions for the raw / empty bodies ---------------
//
// The `packets!` macro only needs `TryFrom<Bytes>` (decode) and
// `From<Self> for Bytes` (encode) per type; the derive macros generate exactly
// those. Empty and raw bodies provide them directly.

macro_rules! empty_packet {
    ($name:ident) => {
        impl TryFrom<Bytes> for $name {
            type Error = SerializationError;
            fn try_from(_: Bytes) -> Result<Self, Self::Error> {
                Ok($name)
            }
        }
        impl From<$name> for Bytes {
            fn from(_: $name) -> Self {
                Bytes::new()
            }
        }
    };
}

pub(crate) use empty_packet;

empty_packet!(CharacterDataBegin);
empty_packet!(CharacterDataEnd);
empty_packet!(GameReady);
empty_packet!(GameResetComplete);

impl TryFrom<Bytes> for CharacterDataBody {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        Ok(CharacterDataBody { raw: value })
    }
}

impl From<CharacterDataBody> for Bytes {
    fn from(value: CharacterDataBody) -> Self {
        value.raw
    }
}

// --- Movement (0x7021 request / 0xB021 response) ---------------------------
//
// Coordinates are raw region-local units; on the wire their width depends on the
// region (`is_dungeon`): overworld regions use 2-byte shorts, dungeon regions
// use 4-byte ints. The derive macro can't switch a field's width on a prior
// field, so these are hand-written.

fn short_packet() -> SerializationError {
    SerializationError::IoError(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "packet too short",
    ))
}

/// Bounds-checked little-endian reader — the `bytes::Buf` getters panic on
/// underflow, which we must not do on a malformed packet.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], SerializationError> {
        let end = self.pos.checked_add(n).ok_or_else(short_packet)?;
        let slice = self.buf.get(self.pos..end).ok_or_else(short_packet)?;
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, SerializationError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, SerializationError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, SerializationError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, SerializationError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, SerializationError> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, SerializationError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, SerializationError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, SerializationError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// One coordinate component, widened to i32 (short for overworld regions).
    fn coord(&mut self, region: u16) -> Result<i32, SerializationError> {
        if is_dungeon(region) {
            self.i32()
        } else {
            Ok(self.i16()? as i32)
        }
    }
    /// An optional trailing byte (the movement source is not always present).
    fn opt_u8(&mut self) -> Option<u8> {
        let b = self.buf.get(self.pos).copied();
        if b.is_some() {
            self.pos += 1;
        }
        b
    }
}

fn put_coord(buf: &mut BytesMut, region: u16, v: i32) {
    if is_dungeon(region) {
        buf.put_i32_le(v);
    } else {
        buf.put_i16_le(v as i16);
    }
}

fn put_coords(buf: &mut BytesMut, region: u16, x: i32, y: i32, z: i32) {
    for v in [x, y, z] {
        put_coord(buf, region, v);
    }
}

/// 0x7021 — client → server move order. **Two forms**, selected by the first
/// byte, exactly mirroring [`MovementResponse`]'s two branches.
///
/// `1` is a destination: region plus raw region-local coordinates (a capture
/// showed ×10 scaling made the server wrap the destination several regions
/// over). `0` is a direction: a `moving` byte and a `u16` heading, no
/// coordinates. The vSRO server leads the character on that way until it is told
/// something else: 59 s and 2,958 units in one capture [V capture, peer vSRO].
///
/// Over 99 dump roots, **79 of 4,172** captured `0x7021` bodies have this form,
/// **55 of them spoken by the original client**. All 79 read `00 01 <u16>`:
/// kind 0, the same `moving` byte the response carries, and the heading. The
/// 4,093 nine-byte bodies decode and re-encode byte-exactly.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum MovementRequest {
    /// Kind `1`: go to this spot.
    ToLocation { region: u16, x: i32, y: i32, z: i32 },
    /// Kind `0`: go on in this direction. `u16` over the full circle, like
    /// [`MovementResponse::angle`].
    ToAngle { angle: u16 },
}

impl From<MovementRequest> for Bytes {
    fn from(p: MovementRequest) -> Self {
        let mut buf = BytesMut::new();
        match p {
            MovementRequest::ToLocation { region, x, y, z } => {
                buf.put_u8(1);
                buf.put_u16_le(region);
                put_coords(&mut buf, region, x, y, z);
            }
            MovementRequest::ToAngle { angle } => {
                buf.put_u8(0);
                // All 79 captured frames of this form carry `01` here.
                buf.put_u8(1);
                buf.put_u16_le(angle);
            }
        }
        buf.freeze()
    }
}

impl TryFrom<Bytes> for MovementRequest {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        if r.u8()? == 0 {
            let _moving = r.u8()?;
            return Ok(MovementRequest::ToAngle { angle: r.u16()? });
        }
        let region = r.u16()?;
        Ok(MovementRequest::ToLocation {
            region,
            x: r.coord(region)?,
            y: r.coord(region)?,
            z: r.coord(region)?,
        })
    }
}

/// 0xB021 — server → client movement update: `unique_id` goes to a destination,
/// or in the direction `angle`.
#[derive(Message, Clone, Debug, Default, PartialEq)]
pub struct MovementResponse {
    pub unique_id: u32,
    pub has_destination: bool,
    /// Valid when `has_destination`: region + raw region-local coords.
    pub region: u16,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Valid when `!has_destination`: heading.
    pub angle: u16,
    /// Valid when `!has_destination`: it goes on in that direction, as 26 of 26
    /// such frames say [V capture, peer vSRO]. Another server says with 0 here
    /// that it stands (6,327 frames).
    pub moving: bool,
    /// Where it sets out. All 26 frames with a direction name it, and most of
    /// those with a destination [V capture, peer vSRO].
    pub source: Option<MovementSource>,
}

/// Where a [`MovementResponse`] starts, region-local. On the wire x and z are
/// tenths, as wide as the region has them; tenths in a dungeon are [U].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementSource {
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl TryFrom<Bytes> for MovementResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let unique_id = r.u32()?;
        let has_destination = r.u8()? != 0;
        let mut out = MovementResponse {
            unique_id,
            has_destination,
            ..Default::default()
        };
        if has_destination {
            out.region = r.u16()?;
            out.x = r.coord(out.region)?;
            out.y = r.coord(out.region)?;
            out.z = r.coord(out.region)?;
        } else {
            out.moving = r.u8()? != 0;
            out.angle = r.u16()?;
        }
        if r.opt_u8() == Some(1) {
            let region = r.u16()?;
            out.source = Some(MovementSource {
                region,
                x: r.coord(region)? as f32 / 10.0,
                y: r.f32()?,
                z: r.coord(region)? as f32 / 10.0,
            });
        }
        Ok(out)
    }
}

impl From<MovementResponse> for Bytes {
    fn from(p: MovementResponse) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u32_le(p.unique_id);
        buf.put_u8(p.has_destination as u8);
        if p.has_destination {
            buf.put_u16_le(p.region);
            put_coords(&mut buf, p.region, p.x, p.y, p.z);
        } else {
            buf.put_u8(p.moving as u8);
            buf.put_u16_le(p.angle);
        }
        buf.put_u8(p.source.is_some() as u8);
        if let Some(MovementSource { region, x, y, z }) = p.source {
            let tenths = |v: f32| (v * 10.0).round() as i32;
            buf.put_u16_le(region);
            put_coord(&mut buf, region, tenths(x));
            buf.put_f32_le(y);
            put_coord(&mut buf, region, tenths(z));
        }
        buf.freeze()
    }
}

/// 0xB023 — server → client absolute position sync for one entity: snap the
/// addressed entity to `region` + region-local float coords + heading. Unlike
/// [`MovementResponse`] (a move *order* whose coordinate width depends on the
/// region), this carries the entity's exact current position as floats — used for
/// teleports/knockback/corrections. Same position shape as the CHARACTER_DATA
/// block, so it needs no hand-written width handling.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MovementPositionUpdate {
    pub unique_id: u32,
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: u16,
}

/// 0x3028 — server → client: where an entity is while it goes on as it goes. Unlike
/// [`MovementPositionUpdate`] it stops nobody [V original handler]. By its code the vSRO
/// server sends one every five seconds for whoever goes in a direction and is 100 units
/// further [F OpenVSRO, e404152d5]; a captured one was silent through 95 s of such a walk
/// [V capture, peer vSRO], and ours is. Who has marked a character with a `'hntp'` skill gets
/// one, too, whenever that comes into another square of 320 units [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityPositionUpdate {
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: u16,
    pub unique_id: u32,
}

/// 0xB024 — server → client: an entity turned **in place**. Without this an
/// entity that rotates without moving (an idle turn, or facing an NPC or a
/// target) keeps its old facing until its next move order.
///
/// 6-byte body, taken from the original's parser, which reads a `u32` then a
/// `u16` and stops (`PacketParser.EntityMovementAngle`). `angle` is the same
/// `0..=u16::MAX → 0..2π` heading encoding used everywhere else on the wire,
/// as in [`MovementPositionUpdate`].
///
/// No capture exists yet (`packet_dump/0xb024.log` is absent), so the layout
/// rests on the parser alone. The heading mapping is no longer uncorroborated
/// though: the C→S half [`MovementAngleRequest`] carries the same encoding and
/// is capture-verified.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MovementAngleResponse {
    pub unique_id: u32,
    pub angle: u16,
}

/// 0x7024 — client → server: the heading the character is **actually** facing.
/// It follows an order in a direction (`0x7021` kind 0) and keeps coming while
/// the character turns. It steers nobody: after 52 of them within 16 s a
/// character that went in a direction was 0.2 units off its straight line, not
/// the 6.5 that they would have led it aside [V capture, peer vSRO].
///
/// 80 frames in two original-client sessions (`proxy-local/c2s` 75,
/// `capture-orig/.../S2-progress/c2s` 5), swept over every dump root this
/// workspace has. Every one is exactly **two bytes** — no trailing flag, no
/// timestamp — across 49 distinct values spread over the whole circle. Each of
/// the 24 `0x7021` frames with a direction in those sessions is followed by a
/// `0x7024` 6–20 ms later (median 13 ms) carrying the *same* heading bytes: 22
/// of 24 identical or within two units. That pairing, not a guess, is what
/// fixes the width and the encoding — the same `0..=u16::MAX → 0..2π` heading
/// as [`MovementRequest::ToAngle`].
///
/// This replaces an earlier note here that the original has no builder for
/// `0x7024` and an empty dispatch stub. That was read in **xBot**
/// (`PacketBuilder.cs`, `Agent.cs:275-277`) and attributed to the original: the
/// original client sends it in both captured sessions, and the vSRO GameServer
/// dispatches it to a real handler (server dispatch table).
///
/// `[U]` — *when* the client sends one. In one session a `0x7024` follows every
/// direction (19 of 19), in the other only 5 of 53; the condition is not
/// settled, so nothing here should be read as "one per direction".
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MovementAngleRequest {
    pub angle: u16,
}

/// 0x7023 — client → server: the character stands, if it goes in a direction
/// (`0x7021` kind 0). One that goes to a destination goes on
/// [F OpenVSRO, e404152d5]. No capture has one.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MovementStopRequest {
    /// As wide as the one of [`MovementAngleRequest`]; what it says is [U].
    pub angle: u16,
}

/// 0x30D0 — server → client movement-speed change for one entity (buffs, GM
/// speed command, mounts). Layout per go-sro's `EntityUpdateMovementSpeed`
/// writer: unique id + walk/run speeds in game units per second.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntitySpeedUpdate {
    pub unique_id: u32,
    pub walk_speed: f32,
    pub run_speed: f32,
}

/// 0x3200 — server → client: how long the actions of `unique_id` last from now
/// on, in percent of what their rows say, as the third speed of its spawn record
/// has it: 200 under a frostbite [F OpenVSRO, e404152d5]. No capture has one.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityHwanSpeedUpdate {
    pub unique_id: u32,
    pub hwan_speed: f32,
}

// --- Vitals / points / stats updates (0x3057 / 0x304E / 0x303D) -------------
//
// These three feed the player mini-info HUD: 0x3057 moves the HP/MP bars,
// 0x304E fills the hwan/berserk pips, and 0x303D is the only packet on the
// wire that carries max HP/MP (neither CHARACTER_DATA nor the bar update do).
// Layouts verified against skrillax's silkroad-protocol (vSRO 1.188).

/// [`EntityBarsUpdate::source`] display hints.
pub const BARS_SOURCE_DAMAGE: u16 = 0x01;
/// What an ailment took off [V capture, peer vSRO].
pub const BARS_SOURCE_AILMENT: u16 = 0x02;
pub const BARS_SOURCE_REGEN: u16 = 0x10;
pub const BARS_SOURCE_LEVEL_UP: u16 = 0x80;
/// The ailments changed: a burn began or ended [V capture, peer vSRO].
pub const BARS_SOURCE_BAD_STATUS: u16 = 0x100;
/// What the guard of a town takes off a murderer [F OpenVSRO, e404152d5].
pub const BARS_SOURCE_GUARD: u16 = 0x400;

/// [`EntityBarsUpdate::flag`] bits — the body carries one block per set bit.
pub const BARS_FLAG_HP: u8 = 0x01;
pub const BARS_FLAG_MP: u8 = 0x02;
pub const BARS_FLAG_BAD_STATUS: u8 = 0x04;
/// A `u16` of UNKNOWN meaning; carried uninterpreted so the tail stays aligned.
pub const BARS_FLAG_UNKNOWN16: u8 = 0x08;

/// Which [`EntityBarsUpdate::bad_status`] bits carry a trailing `u8` level.
///
/// [V original handler]: the original reads one level byte per
/// set bit that also lies in this mask. The
/// level-less bits are exactly the six elemental/DoT states plus Petrify —
/// which is independent corroboration of the SPEC bit ORDER in [`BadStatus`],
/// since two unrelated artifacts have to agree for that partition to line up.
pub const BAD_STATUS_LEVELED: u32 = 0x017F_EFC0;

/// 0x3057 — server → client vitals update for one entity. Values are absolute,
/// not deltas.
///
/// **`flag` is a BITMASK, not an enum** [V original handler]: the original runs
/// four independent bit tests in this order: `0x01` HP
/// u32, `0x02` MP u32, `0x08` u16, `0x04` bad-status `u32` mask followed by
/// `popcount(mask & `[`BAD_STATUS_LEVELED`]`)` level bytes.
///
/// This corrects an earlier enum reading (xBot `SRTypes.cs`: HP=1, MP=2,
/// HPMP=3, BadStatus=4, EntityHPMP=5) which happened to round-trip because
/// `flag=5` = `HP|BAD_STATUS` carries two u32s, exactly like `flag=3`'s
/// HP+MP — so the shapes are indistinguishable by LENGTH, only by MEANING.
/// The capture decides it, and it now decides against the enum:
///
/// - `packet_dump/0x3057.log` grew to 870 bodies and **`flag=0x04` now
///   occurs** (`b1640200 0301 04 08000000`) — a value the enum reading calls
///   BadStatus-with-no-HP but which the old code left entirely unparsed. Its
///   body is 11 bytes with **no** trailing level byte, which is precisely what
///   [`BAD_STATUS_LEVELED`] predicts for bit 3 — so that RE-derived rule is now
///   capture-confirmed too.
/// - Its uid `0x000264b1` is a **monster** (in the 0x3019 spawn stream, yields
///   EXP on death), and the mask `0x8` is Burn. For the next 7 s every
///   `flag=05` body for that uid carries `08000000` in the trailing u32 while
///   its HP drains to 0 — i.e. the burn ticking. Under the enum reading that
///   monster was reported as having **MP = 8**.
/// - Every other `flag=05` body in the corpus carries `0` there. As "no bad
///   status" that is unremarkable; as "MP" it was an unexplained constant the
///   old doc comment had to hedge about.
///
/// Body lengths corroborate the bitmask exactly: 11 bytes for flags 1/2/4
/// (one block) and 15 for 3/5 (two blocks), matching the corpus census.
///
/// Decoded by hand rather than by the derive: the level tail's length is a
/// popcount of a value read earlier in the same body, which `#[sro_packet]`
/// has no way to express.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct EntityBarsUpdate {
    pub unique_id: u32,
    /// What changed since the last one, a bit each ([`BARS_SOURCE_DAMAGE`] and
    /// the others): `0x12` is a burn and a recovery in one [V capture, peer vSRO].
    pub source: u16,
    pub flag: u8,
    pub hp: Option<u32>,
    pub mp: Option<u32>,
    /// The `0x08` block — meaning UNKNOWN, carried so the tail stays aligned.
    pub unknown16: Option<u16>,
    /// Abnormal-state bitmask ([`BadStatus`]), when `flag & 0x04`.
    pub bad_status: Option<u32>,
    /// One level per set [`BAD_STATUS_LEVELED`] bit, in bit order.
    pub bad_status_levels: Vec<u8>,
}

impl EntityBarsUpdate {
    /// The ailment mask, or 0 when this update carries no bad-status block.
    ///
    /// `None` means "this packet said nothing about ailments", which is NOT the
    /// same as "no ailments" — only a `flag & 0x04` body clears them.
    pub fn bad_status(&self) -> Option<BadStatus> {
        self.bad_status.map(BadStatus)
    }
}

impl TryFrom<Bytes> for EntityBarsUpdate {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut r = Reader::new(&value);
        let unique_id = r.u32()?;
        let source = r.u16()?;
        let flag = r.u8()?;
        // Order is the binary's, not the bit order: 0x08 is read BEFORE 0x04.
        let hp = (flag & BARS_FLAG_HP != 0).then(|| r.u32()).transpose()?;
        let mp = (flag & BARS_FLAG_MP != 0).then(|| r.u32()).transpose()?;
        let unknown16 = (flag & BARS_FLAG_UNKNOWN16 != 0)
            .then(|| r.u16())
            .transpose()?;
        let bad_status = (flag & BARS_FLAG_BAD_STATUS != 0)
            .then(|| r.u32())
            .transpose()?;
        let mut bad_status_levels = Vec::new();
        if let Some(mask) = bad_status {
            // A short/absent tail is tolerated rather than fatal: the level
            // rule is RE-derived and only its no-level case is capture-proven,
            // so a body that ends early yields fewer levels instead of losing
            // the mask that names the ailments.
            for _ in 0..(mask & BAD_STATUS_LEVELED).count_ones() {
                match r.u8() {
                    Ok(level) => bad_status_levels.push(level),
                    Err(_) => break,
                }
            }
        }
        Ok(EntityBarsUpdate {
            unique_id,
            source,
            flag,
            hp,
            mp,
            unknown16,
            bad_status,
            bad_status_levels,
        })
    }
}

impl From<EntityBarsUpdate> for Bytes {
    fn from(p: EntityBarsUpdate) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u32_le(p.unique_id);
        buf.put_u16_le(p.source);
        buf.put_u8(p.flag);
        if let Some(hp) = p.hp {
            buf.put_u32_le(hp);
        }
        if let Some(mp) = p.mp {
            buf.put_u32_le(mp);
        }
        if let Some(unknown) = p.unknown16 {
            buf.put_u16_le(unknown);
        }
        if let Some(mask) = p.bad_status {
            buf.put_u32_le(mask);
        }
        for level in &p.bad_status_levels {
            buf.put_u8(*level);
        }
        buf.freeze()
    }
}

impl ByteSize for EntityBarsUpdate {
    fn byte_size(&self) -> usize {
        7 + self.hp.map_or(0, |_| 4)
            + self.mp.map_or(0, |_| 4)
            + self.unknown16.map_or(0, |_| 2)
            + self.bad_status.map_or(0, |_| 4)
            + self.bad_status_levels.len()
    }
}

/// 0x3201 — server → client: what is left of the arrows or bolts the character shoots
/// [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AmmoLeft {
    pub count: u16,
}

/// 0x3058 — server → client: what an ailment took off `unique_id`, for the
/// number over its head. It goes to the character that brought the ailment,
/// whatever it has selected, and to a character that suffers one
/// [F OpenVSRO, e404152d5]. 34 bodies of a burn: 24, 26 and 6 [V capture, peer
/// vSRO].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AilmentDamage {
    pub unique_id: u32,
    pub damage: u32,
}

/// 0x30D1 — server → client: the falcon of an archer strikes
/// [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct FalconStrike {
    /// The buff that called it, as its 0xB0BD names it.
    pub instance: u32,
    pub target: u32,
    /// What the target loses, with [`FalconStrike::KILLS`] if it dies of it.
    pub damage: u16,
}

impl FalconStrike {
    pub const KILLS: u16 = 0x8000;
}

/// The 0x3057 abnormal-state bitmask.
///
/// **The bit → ailment mapping is `[U]`, SPEC-derived**, from ducksoup's
/// `GlobalEnums.cs`. Only **Burn (`0x8`) is capture-confirmed** —
/// see the [`EntityBarsUpdate`] doc. The ordering is independently corroborated
/// by [`BAD_STATUS_LEVELED`], whose level-less bits land exactly on the six
/// elemental/DoT states plus Petrify; that agreement between the RE'd read rule
/// and the SPEC enum is why the order is trusted enough to act on, but no
/// individual name below except Burn should be called verified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BadStatus(pub u32);

/// The ailments [`BadStatus`] can name, in bit order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ailment {
    Freezing,
    Frostbite,
    ElectricShock,
    Burn,
    Poison,
    Zombie,
    Sleep,
    Bind,
    Dull,
    Fear,
    ShortSight,
    Bleed,
    Petrify,
    Darkness,
    Stun,
    Disease,
    Confusion,
    Decay,
    Weaken,
    Impotent,
    Division,
    Panic,
    Combustion,
    TimeBomb,
}

impl Ailment {
    /// Every ailment, in bit order.
    pub const ALL: [Ailment; 24] = [
        Ailment::Freezing,
        Ailment::Frostbite,
        Ailment::ElectricShock,
        Ailment::Burn,
        Ailment::Poison,
        Ailment::Zombie,
        Ailment::Sleep,
        Ailment::Bind,
        Ailment::Dull,
        Ailment::Fear,
        Ailment::ShortSight,
        Ailment::Bleed,
        Ailment::Petrify,
        Ailment::Darkness,
        Ailment::Stun,
        Ailment::Disease,
        Ailment::Confusion,
        Ailment::Decay,
        Ailment::Weaken,
        Ailment::Impotent,
        Ailment::Division,
        Ailment::Panic,
        Ailment::Combustion,
        Ailment::TimeBomb,
    ];

    /// This ailment's mask bit.
    pub fn bit(self) -> u32 {
        match self {
            // No ailment has bit 23 [F OpenVSRO, e404152d5].
            Ailment::TimeBomb => 1 << 24,
            _ => 1 << self as u32,
        }
    }

    /// The authored HUD icon for this ailment, under `icon/StateOdd/`.
    ///
    /// **Every name is a real file**, enumerated from the user's `Media.pk2`,
    /// and this set is what raises confidence in the SPEC bit ORDER from
    /// "plausible" to "well corroborated": all bits below pair to a distinct
    /// authored icon, and those from Decay on are so in the original
    /// client [F OpenVSRO, e404152d5]. Three independent artifacts — the enum, the RE'd
    /// [`BAD_STATUS_LEVELED`] partition, and this icon set — agree.
    ///
    /// Names are given lowercase because `bevy_pk2` lowercases every path as
    /// it indexes the archive, so that is what a lookup must use — the
    /// archive's own mixed casing (`S_Burn_Icon.ddj` beside
    /// `s_bleeding_icon.ddj`) never reaches us.
    pub fn icon_name(self) -> &'static str {
        match self {
            Ailment::Freezing => "s_freeze_icon",
            Ailment::Frostbite => "s_frostbite_icon",
            Ailment::ElectricShock => "s_electricshock_icon",
            Ailment::Burn => "s_burn_icon",
            Ailment::Poison => "s_poisoning_icon",
            Ailment::Zombie => "s_zombi_icon",
            Ailment::Sleep => "s_sleep_icon",
            Ailment::Bind => "s_root_icon",
            Ailment::Dull => "s_blunting_icon",
            Ailment::Fear => "s_fear_icon",
            Ailment::ShortSight => "s_myopia_icon",
            Ailment::Bleed => "s_bleeding_icon",
            Ailment::Petrify => "s_stonecurse_icon",
            Ailment::Darkness => "s_dark_icon",
            Ailment::Stun => "s_stun_icon",
            Ailment::Disease => "s_disease_icon",
            Ailment::Confusion => "s_confusion_icon",
            Ailment::Decay => "s_decay_icon",
            Ailment::Weaken => "s_weakness_icon",
            Ailment::Impotent => "s_powerless_icon",
            Ailment::Division => "s_dissociation_icon",
            Ailment::Panic => "s_panic_icon",
            Ailment::Combustion => "s_combustion_icon",
            Ailment::TimeBomb => "s_incubation_icon",
        }
    }
}

impl BadStatus {
    /// Whether any ailment is set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether `ailment` is set.
    pub fn has(self, ailment: Ailment) -> bool {
        self.0 & ailment.bit() != 0
    }

    /// The ailments this mask names. Bits beyond [`Ailment::ALL`] are ignored
    /// rather than guessed at — the SPEC enum runs out before `u32` does.
    pub fn ailments(self) -> impl Iterator<Item = Ailment> {
        Ailment::ALL.into_iter().filter(move |a| self.has(*a))
    }
}

/// 0x304E — server → client points update for the local player (no unique id).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum CharacterPointsUpdate {
    #[sro_packet(value = 1)]
    Gold { amount: u64, display: u8 },
    #[sro_packet(value = 2)]
    Sp { amount: u32, display: u8 },
    #[sro_packet(value = 3)]
    StatPoints { amount: u16 },
    /// `amount` is the hwan/berserk gauge fill (0–5).
    #[sro_packet(value = 4)]
    Berserk { amount: u8, source: u32 },
    /// Kind 16 carries one `u32` `[V original handler]`: the points that a quest of the war for
    /// the shrines earned the character, which the client shows as a message
    /// [F OpenVSRO, e404152d5].
    #[sro_packet(value = 16)]
    Kind16 { value: u32 },
    /// Every other kind (5 and 17 among them): the original reads nothing
    /// after the kind `[V original handler]`.
    #[sro_packet(other)]
    Other { kind: u8 },
}

/// 0x303D — server → client recomputed combat stats for the local player (no
/// unique id), sent after the self-spawn stream and on any stat change. The
/// only source of max HP/MP.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CharacterStatsUpdate {
    pub phys_attack_min: u32,
    pub phys_attack_max: u32,
    pub mag_attack_min: u32,
    pub mag_attack_max: u32,
    pub phys_defense: u16,
    pub mag_defense: u16,
    pub hit_rate: u16,
    pub parry_rate: u16,
    pub max_hp: u32,
    pub max_mp: u32,
    pub strength: u16,
    pub intelligence: u16,
}

// --- Misc captured world-join server pushes (EXPERIMENTAL) ------------------
//
// Four small S→C pushes seen in a single live world-join capture against the
// maintainer's own vSRO 1.188 server (2026-08-07; see
// PR #179). Bodies were decoded from the
// pre-deserialization bytes in packet_dump/ and cross-referenced against the
// go-sro opcode filter and skrillax's silkroad-protocol. Only empty-list
// branches were observed for the two roster/cooldown packets, so their entry
// shapes are UNVERIFIED and kept as best-effort targets — the empty case (the
// only captured one) round-trips exactly.

/// 0x3153 — SERVER_AGENT_SILK_UPDATE: account silk balances (Joymax premium
/// currency). Three u32 balances, little-endian. Capture-VERIFIED: the 12-byte
/// body `F4 CB 9A 3B 50 C3 00 00 00 00 00 00` decodes to own 1,000,000,500 /
/// gift 50,000 / point 0 on the admin test account. The own/gift/point label
/// order follows the skrillax/SilkroadDoc convention (not on-wire labelled).
/// Confidence: HIGH.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SilkUpdate {
    /// Regular (purchased) silk.
    pub own: u32,
    /// Gift / premium silk.
    pub gift: u32,
    /// Silk points.
    pub point: u32,
}

/// 0x3809 — SERVER_AGENT_ENVIRONMENT_WEATHER_UPDATE: the weather where the
/// character is, on world-enter and whenever it changes. All 4722 captured
/// bodies were 2 bytes, of the types 1 and 2 [V capture, peer vSRO].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct WeatherUpdate {
    /// One of [`WEATHER_CLEAR`], [`WEATHER_RAIN`] and [`WEATHER_SNOW`].
    pub weather_type: u8,
    /// How much of it there is; at most 200 in the captures.
    pub intensity: u8,
}

/// What the types of [`WeatherUpdate`] mean [F OpenVSRO, e404152d5].
pub const WEATHER_CLEAR: u8 = 1;
pub const WEATHER_RAIN: u8 = 2;
pub const WEATHER_SNOW: u8 = 3;

/// 0x34BA — server → client: an event of the whole server began or is over
/// `[F OpenVSRO, e404152d5: CNetProcessIn::OnEventState]`. The original client knows
/// its events by `eventdata.txt`, which has none in the user's data, and only does
/// something for [`SNOW_EVENT`]. No capture has it.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct ServerEventUpdate {
    pub event: u32,
    /// 1 while it runs, 0 when it is over.
    pub state: u8,
}

/// It snows everywhere as long as this event runs.
pub const SNOW_EVENT: u32 = 1;

/// 0x3077 — CharacterFinished: how long the items and the skills that a
/// character used before it came into the world still wait, in two
/// count-prefixed lists. The original keeps the waits of five minutes and more
/// for this [F OpenVSRO, e404152d5]. The captured body was `00 00`, both lists
/// empty; the name is ours.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CharacterFinished {
    pub item_cooldown_count: u8,
    #[sro_packet(list_type = "by-size-field", size_field = "item_cooldown_count")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub item_cooldowns: Vec<Cooldown>,
    pub skill_cooldown_count: u8,
    #[sro_packet(list_type = "by-size-field", size_field = "skill_cooldown_count")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub skill_cooldowns: Vec<Cooldown>,
}

/// An item or a skill that still waits, and the milliseconds that are left
/// [F OpenVSRO, e404152d5]. No capture has one.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct Cooldown {
    pub ref_id: u32,
    pub cooldown: u32,
}

// --- Entity selection (0x7045/0xB045) ---------------------------------------

/// 0x7045 — client → server "select this entity" (the click target of the
/// world-scene selection). The server answers with [`SelectEntityResponse`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SelectEntityRequest {
    pub unique_id: u32,
}

/// 0xB045 — server → client answer to [`SelectEntityRequest`].
///
/// After the `result`/`unique_id` header the body depends on the *target's*
/// type, which is not encoded in the packet — so the tail stays raw and the
/// consumer interprets it against what it knows the entity to be. Per go-sro's
/// `select_entity.go`:
///   * monster: `u8` (=1), `u32` current HP (go-sro hardcodes 0), `u8`, `u8`
///   * player:  `u32`, `u8` trader lvl, `u8` hunter lvl, `u8` thief lvl, `u8`;
///     the vSRO server sends `01 05 04`, 10 of 10 [V capture, peer vSRO]: a count
///     and option 5 as of a monster, and the job state, which is 4 without the
///     suit of a job. In the suit of one it is the job, and a `u8` level in it
///     follows [F OpenVSRO, e404152d5] ([`SelectEntityResponse::player`]). Who
///     clicks on itself gets the header alone ([`SelectEntityResponse::oneself`]).
///   * NPC:     go-sro never sends the response at all (handler bug).
///
/// **The monster tail is mandatory, and the original client proves it.** On
/// 2026-11-06 a stub answered a real selection with just `result` + `unique_id`
/// — five bytes — and `sro_client.exe` v1.188 failed its own read check on
/// 0xB045 one second later: five bytes written, five read, one more wanted.
/// So the header alone is a short
/// read, and the earlier phrasing — that this packet is "optional enrichment,
/// never a gate" — holds only for *not sending it at all* (the NPC case), never
/// for sending a truncated one.
///
/// The monster tail's seven bytes are corroborated by traffic: across every
/// captured `0xB045` in the corpus, **292 frames are 12 bytes** (5 + 7), every
/// monster one ends `01 05`, and the HP word carries real values — 54, 108,
/// 249, 2062 — not go-sro's hardcoded zero.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct SelectEntityResponse {
    /// 1 = ok, 2 = refused, and the tail is the reason then ([`Self::refused`]).
    pub result: u8,
    /// Echo of the selected unique id (0 on failure).
    pub unique_id: u32,
    /// Raw type-dependent remainder, see above.
    pub tail: Bytes,
}

/// Why a click picks nobody ([`SelectEntityResponse::refused`]) [F OpenVSRO, e404152d5]: there is
/// no such object, or the character cannot aim at it.
pub const SELECT_NO_TARGET: u16 = 3;
/// It is hidden from the character.
pub const SELECT_HIDDEN: u16 = 0;
/// It is a structure of a fortress that is open, destroyed or not built.
pub const SELECT_VACANT: u16 = 0x6008;

impl SelectEntityResponse {
    /// The answer to a click that picks nobody. The original's client reads the two bytes of the
    /// reason, and lets its player click on no NPC while it waits for an answer
    /// [F OpenVSRO, e404152d5].
    pub fn refused(reason: u16) -> Self {
        SelectEntityResponse {
            result: 2,
            unique_id: 0,
            tail: Bytes::copy_from_slice(&reason.to_le_bytes()),
        }
    }

    /// The answer to a click on a player. `job` is the job state it is shown at: 4 without
    /// the suit of a job, else the job (1 trader, 2 thief, 3 hunter) and then `level` is how
    /// far it came in it [F OpenVSRO, e404152d5].
    pub fn player(unique_id: u32, job: u8, level: Option<u8>) -> Self {
        let mut tail = vec![1, 5, job];
        tail.extend(level);
        SelectEntityResponse {
            result: 1,
            unique_id,
            tail: tail.into(),
        }
    }

    /// The answer to a click on one's own character: the header alone. The original has
    /// nothing to say of it, and its client reads no more [F OpenVSRO, e404152d5].
    pub fn oneself(unique_id: u32) -> Self {
        SelectEntityResponse {
            result: 1,
            unique_id,
            tail: Bytes::new(),
        }
    }

    /// The job and the level in it of a selected player in the suit of one
    /// ([`Self::player`]); `None` for one without a suit.
    pub fn player_job(&self) -> Option<(Job, u8)> {
        if self.result != 1 {
            return None;
        }
        let [options, rest @ ..] = &self.tail[..] else {
            return None;
        };
        let [job, level] = rest.get(usize::from(*options)..)? else {
            return None;
        };
        Some((Job::from_wire(*job)?, *level))
    }

    /// Interpret the tail as the monster shape and return the current HP, if
    /// the shape matches and the server filled it in (go-sro sends 0 = unknown).
    pub fn monster_hp(&self) -> Option<u32> {
        if self.result != 1 || self.tail.len() < 5 || self.tail[0] != 1 {
            return None;
        }
        let hp = u32::from_le_bytes(self.tail[1..5].try_into().unwrap());
        (hp > 0).then_some(hp)
    }

    /// What an NPC offers the character. Its tail starts with an empty vital mask
    /// and the count of its options [V original handler].
    pub fn talk_options(&self) -> &[u8] {
        match &self.tail[..] {
            [0, count, rest @ ..] if self.result == 1 => {
                rest.get(..usize::from(*count)).unwrap_or_default()
            }
            _ => &[],
        }
    }

    /// The same of a gate building, whose tail starts with the count right away. `ahead` is how
    /// many bytes this gate tells before that, as for [`Self::gate_ways`].
    pub fn gate_services(&self, ahead: usize) -> &[u8] {
        match self.tail.get(ahead..) {
            Some([count, rest @ ..]) if self.result == 1 => {
                rest.get(..usize::from(*count)).unwrap_or_default()
            }
            _ => &[],
        }
    }

    /// The option of a winch that moves a gate of a fortress [F OpenVSRO, e404152d5].
    pub const WINCH: u8 = 0x1F;

    /// The state of the gate that a winch moves, as in the spawn of the gate. It comes right
    /// behind the options [F OpenVSRO, e404152d5].
    pub fn gate_state(&self) -> Option<u16> {
        let options = self.talk_options();
        let behind = self.tail.get(2 + options.len()..)?;
        let state = behind
            .first_chunk()
            .filter(|_| options.contains(&Self::WINCH))?;
        Some(u16::from_le_bytes(*state))
    }

    /// The option of the manager of the Battle Arena [F OpenVSRO, e404152d5].
    pub const ARENA: u8 = 0x21;

    /// What the manager of the arena says of its rounds, one byte behind its options
    /// [F OpenVSRO, e404152d5]. `None` for any other NPC.
    pub fn arena(&self) -> Option<ArenaOffer> {
        let options = self.talk_options();
        let behind = self.tail.get(3 + options.len()..)?;
        let word = behind
            .first_chunk()
            .filter(|_| options.contains(&Self::ARENA))?;
        Some(ArenaOffer::from_word(u16::from_le_bytes(*word)))
    }

    /// What the NPC has of Capture the Flag. A winch has nothing of it.
    pub fn flag_war(&self) -> Option<FlagWarOffer> {
        let options = self.talk_options();
        let is_npc = self.tail.first() == Some(&0) && !options.contains(&Self::WINCH);
        let byte = self.tail.get(2 + options.len()).filter(|_| is_npc)?;
        FlagWarOffer::from_byte(*byte)
    }

    /// The tax in percent of the fortress that the NPC belongs to, one byte behind its options
    /// [F OpenVSRO, e404152d5]. `None` for an NPC of no fortress.
    pub fn npc_tax_percent(&self) -> Option<i16> {
        let options = self.talk_options();
        let others = [Self::WINCH, Self::ARENA];
        let is_other = others.iter().any(|other| options.contains(other));
        if self.tail.first() != Some(&0) || is_other {
            return None;
        }
        match self.tail.get(2 + options.len()..)? {
            [0, low, high] | [0, low, high, _, _, _] => Some(i16::from_le_bytes([*low, *high])),
            _ => None,
        }
    }

    /// The same of a teleport gate, whose answer starts with the count of its services and has
    /// the tax right behind them [F OpenVSRO, e404152d5]. Only for a gate in a fortress's town:
    /// another one that leads somewhere has its places there.
    pub fn gate_tax_percent(&self) -> Option<i16> {
        let services = usize::from(*self.tail.first()?);
        let tax = self.tail.get(1 + services..)?.first_chunk()?;
        (self.result == 1).then_some(i16::from_le_bytes(*tax))
    }

    /// How many safe trades a trader began today, and how many it may have on a day. An NPC
    /// that trades between the towns tells a trader so last, behind the two bytes of one in a
    /// fortress's town [F OpenVSRO, e404152d5].
    pub fn safe_trades(&self) -> Option<(u8, u8)> {
        let behind = 3 + self.talk_options().len();
        match self.tail.get(behind..)? {
            [0, most, begun] | [_, _, 0, most, begun] => Some((*begun, *most)),
            _ => None,
        }
    }

    /// What a gate of the desert told before its options, if it is one ([`DesertGateUsers`]).
    pub fn desert_gate_users(&self) -> Option<DesertGateUsers> {
        let users = DesertGateUsers::read(&self.tail).ok();
        users.filter(|_| self.result == 1)
    }

    /// The ways of a gate that says itself where it leads, in the order of its lines. `ahead` is
    /// how many bytes this gate tells before its services, and `taxed` whether it stands in the
    /// town of a fortress [F OpenVSRO, e404152d5].
    pub fn gate_ways(&self, ahead: usize, taxed: bool) -> Vec<GateWay> {
        let read = || {
            let mut tail = Cursor::new(&self.tail, "ways of a gate");
            tail.take(ahead)?;
            let services = tail.u8()?;
            tail.take(usize::from(services) + if taxed { 2 } else { 0 })?;
            let ways = tail.u8()?;
            let ways = (0..ways).map(|_| GateWay::read(&mut tail));
            ways.collect::<Result<_, SerializationError>>()
        };
        match self.result {
            1 => read().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// What the gate of Seth told before its options, if it is that ([`SethGateUsers`]).
    pub fn seth_gate_users(&self) -> Option<SethGateUsers> {
        let users = SethGateUsers::read(&self.tail).ok();
        users.filter(|_| self.result == 1)
    }

    /// How many of the Pharaoh's tombs are open to the player, which the gate to them told before
    /// its options, if it is that [F OpenVSRO, e404152d5].
    pub fn open_tombs(&self) -> Option<u8> {
        let open = self.tail.first().filter(|_| self.result == 1);
        open.copied()
    }
}

/// Where a way of a gate leads, as the gate names it [F OpenVSRO, e404152d5].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GateWay {
    /// The place that the character came from.
    LastPlace,
    /// The key of the text that names it.
    Named(String),
    /// A point in this region.
    Region(u16),
}

impl GateWay {
    fn read(tail: &mut Cursor) -> Result<Self, SerializationError> {
        match tail.u8()? {
            0 => Ok(Self::LastPlace),
            1 => Ok(Self::Named(tail.string()?)),
            2 => {
                let region = tail.u16()?;
                tail.take(12)?;
                Ok(Self::Region(region))
            }
            kind => Err(SerializationError::UnknownVariation(kind.into(), "GateWay")),
        }
    }
}

/// How many players of each side of the war for the shrines of Egypt are in the hall and the
/// temples, counted by the guild they belong to and not by the suit they wear. The gates of
/// the desert (the one of the traders and hunters and the one of the thieves) tell it in front
/// of their options [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesertGateUsers {
    /// The traders and the hunters.
    pub hunter_side: u16,
    /// The thieves.
    pub thief_side: u16,
}

impl DesertGateUsers {
    fn read(tail: &[u8]) -> Result<Self, SerializationError> {
        let mut c = Cursor::new(tail, "desert gate");
        Ok(DesertGateUsers {
            hunter_side: c.u16()?,
            thief_side: c.u16()?,
        })
    }

    /// Puts them at the start of the tail of a selected gate, in front of its options.
    pub fn write(&self, tail: &mut BytesMut) {
        tail.put_u16_le(self.hunter_side);
        tail.put_u16_le(self.thief_side);
    }
}

/// How many players are in the first copy of the temple of Seth, and how many may be in a copy
/// of it. Its gate tells it in front of its options [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SethGateUsers {
    pub inside: u8,
    pub room: u8,
}

impl SethGateUsers {
    fn read(tail: &[u8]) -> Result<Self, SerializationError> {
        let mut c = Cursor::new(tail, "gate of Seth");
        Ok(SethGateUsers {
            inside: c.u8()?,
            room: c.u8()?,
        })
    }

    /// Puts them at the start of the tail of a selected gate, in front of its options.
    pub fn write(&self, tail: &mut BytesMut) {
        tail.put_u8(self.inside);
        tail.put_u8(self.room);
    }
}

impl TryFrom<Bytes> for SelectEntityResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let unique_id = if result == 1 { r.u32()? } else { 0 };
        Ok(SelectEntityResponse {
            result,
            unique_id,
            tail: value.slice(r.pos..),
        })
    }
}

impl From<SelectEntityResponse> for Bytes {
    fn from(p: SelectEntityResponse) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.result);
        if p.result == 1 {
            buf.put_u32_le(p.unique_id);
        }
        buf.extend_from_slice(&p.tail);
        buf.freeze()
    }
}

// --- Object action (0x7074/0xB074, 0xB070/0xB071) ---------------------------
//
// The attack / skill-cast exchange. The request starts a *server-driven*
// action loop (the server paths the character into range and repeats basic
// attacks until a Cancel or the target dies); each swing/cast arrives as a
// 0xB070 [`ObjectActionUpdate`] carrying the per-target damage list — the
// 0xB074 ack itself is only accept/reject. Layouts follow skrillax's
// `combat.rs` (reverse-engineered from vSRO 1.188 captures) adjusted to our
// own dumps: our server omits skrillax's extra u32 before `target` (every
// `packet_dump/0xb070.log` line is 20 bytes), and the 0xB074 ack is the
// 2-byte `phase code` shape documented on [`ObjectActionResponse`]. Both
// still decode tolerantly into an `Unknown { result, tail }` fallback for
// unrecognized shapes — consumers must treat those as log-only.

/// 0x7074 — client → server object action: a leading flag byte selects
/// execute (1, followed by an [`ActionCommand`]) or cancel (2, empty).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ObjectActionRequest {
    #[sro_packet(value = 1)]
    Execute(ActionCommand),
    #[sro_packet(value = 2)]
    Cancel,
}

/// The action selector inside [`ObjectActionRequest::Execute`].
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ActionCommand {
    #[sro_packet(value = 1)]
    Attack(ActionTarget),
    #[sro_packet(value = 2)]
    Pickup(ActionTarget),
    /// "Trace" — follow the target until it is out of range or the player
    /// moves. The same envelope as `Attack` and `Pickup` with discriminant 3:
    /// the original's own frame is `0x7074 01 03 01 <u32 uid>`
    /// [V original builder]. No separate
    /// opcode and no separate ack — whatever `0xB074`/`0xB070` say about an
    /// attack they say about this.
    #[sro_packet(value = 3)]
    Trace(ActionTarget),
    #[sro_packet(value = 4)]
    CastSkill {
        ref_skill_id: u32,
        target: ActionTarget,
    },
    /// The buff of this skill that runs on the sender is to end; no target
    /// [F OpenVSRO, e404152d5; skrillax, 881ab28fd].
    #[sro_packet(value = 5)]
    CancelBuff {
        ref_skill_id: u32,
        instance: LinkInstance,
    },
}

/// Which link (`'lnks'`) of a skill is to end, by the instance it has at the sender, before
/// the `00` of no target that is all there is for any other buff [F OpenVSRO, e404152d5].
/// Only the length tells the two apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkInstance(pub Option<u32>);

impl Deserialize for LinkInstance {
    fn read_from<T: Read + ReadBytesExt>(reader: &mut T) -> Result<Self, SerializationError> {
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest)?;
        match rest[..] {
            [0] => Ok(Self(None)),
            [a, b, c, d, 0] => Ok(Self(Some(u32::from_le_bytes([a, b, c, d])))),
            _ => Err(SerializationError::UnknownVariation(
                rest.len(),
                "LinkInstance",
            )),
        }
    }
}

impl Serialize for LinkInstance {
    fn serialize_to(&self, buf: &mut BytesMut) {
        if let Some(instance) = self.0 {
            buf.put_u32_le(instance);
        }
        buf.put_u8(0);
    }
}

impl ByteSize for LinkInstance {
    fn byte_size(&self) -> usize {
        if self.0.is_some() {
            5
        } else {
            1
        }
    }
}

/// Target selector: a flag byte, then the unique id when targeting an entity.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub enum ActionTarget {
    #[sro_packet(value = 0)]
    None,
    #[sro_packet(value = 1)]
    Entity { unique_id: u32 },
    /// A place on the ground [F OpenVSRO, e404152d5]; none was captured.
    #[sro_packet(value = 2)]
    Ground { place: HitPosition },
}

/// Action error codes seen in [`ObjectActionResponse`] / [`ObjectActionUpdate`]
/// failures (vSRO 1.188 via skrillax's `PerformActionError`).
///
/// ⚠️ These are **not** the codes this server sends. The original reads the
/// failure field as a `u16` and hands it straight to its message-box helper
/// [V original handler], and our own captures carry
/// `0x3006`, `0x3010` (0xB070) and `0x4004` (0xB074) — string/notice ids, not
/// small ordinals. The low byte of `0x3006` coinciding with `0x06` here is
/// suggestive but **UNVERIFIED**; nothing maps the two encodings yet, so these
/// two constants stay as the skrillax reference and no code compares against
/// them. Resolving read: the client's message-id table for the id passed as
/// `0xffdbc99b`'s format argument.
pub const ACTION_ERROR_INVALID_TARGET: u16 = 0x06;
pub const ACTION_ERROR_INVALID_DISTANCE: u16 = 0x07;

// --- GM commands (0x7010 / 0xB010) -----------------------------------------

/// 0x7010 — client → server GM command: a **u16 LE sub-command selector**,
/// then per-command **typed** args. Only the account-privileged commands the
/// server honours do anything; a normal account gets a failure [`GmResponse`].
/// The variants bear the words of the original's console.
///
/// The original binds each command *name* to its own builder in a registry,
/// and each builder writes its fields individually,
/// one sized write at a time [V original builder]. There is no generic
/// "`u16` + ASCII message" envelope — xBot's `SendGMCommand` writes one, but
/// that is a bot-side helper, not this client, and the builder census
/// agrees: 34 distinct 0x7010 builders, every one `{u16 sub_id, …typed args}`.
///
/// The two toggles carry no args; the server flips the state and echoes it back
/// as a 0x30BF body-state update rather than in the ack.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum GmCommand {
    /// `/finduser` (0x01) — where the character `name` is. This and the other
    /// commands without a note of their own are `[F OpenVSRO, e404152d5]`.
    FindUser { name: String },
    /// `/gotown` (0x02) — the GM goes to its return point.
    GoTown,
    /// `/totown` (0x03) — the character `name` goes to its return point.
    ToTown { name: String },
    /// `/worldstatus` (0x04) — how many players, others and items there are.
    WorldStatus,
    /// `/stat` (0x05) — the level and the values of the character `name`.
    Stat { name: String },
    /// `/loadmonster` (0x06) — spawn `count` of `ref_id` at the caller.
    /// 8-byte body `{u16, u32, u8, u8}` [V original builder].
    ///
    /// This sub-id is why [`GmCommand::MakeItem`] must not use it: 0x06 was
    /// wrongly assigned to MakeItem here (a skrillax-derived `[U]` guess), so
    /// every "make item" we sent was a *monster spawn* one byte short of its
    /// own layout.
    LoadMonster { ref_id: u32, count: u8, rarity: u8 },
    /// `/makeitem` (0x07) — lay an item on the ground beside the GM, 7-byte body
    /// `{u16, u32, u8}` [V original builder]. A vSRO server answered each of four
    /// with a 0x3015 at the GM's place and no 0xB034 [V capture, peer vSRO].
    ///
    /// `value` stays a neutral name because the one byte means two different
    /// things by item class. The original parses argument 2 with
    /// `swscanf("%d")`, truncates it to its low byte and sends it for both —
    /// clamped to `[1, MaxStack]` when the row is stackable (`TypeID2 == 3`),
    /// passed through untouched for equipment.
    ///
    /// The server's reading was `[U]` here until a live test settled it
    /// (2026-08-18): for **equipment it is the enchantment level**, and for a
    /// stackable it is the quantity — which is what the client's own two-branch
    /// clamp already implied. It is a *request*, not a guarantee: a sent `255`
    /// came back as `+8`, where `[F OpenVSRO, e404152d5]` has 12 at most.
    ///
    /// `ref_id` is resolved client-side: the original looks argument 1 up in
    /// the item ref-object table by codename and puts the resulting u32 on the
    /// wire, so a codename never reaches the server.
    MakeItem { ref_id: u32, value: u8 },
    /// `/movetouser` (0x08) — the GM goes to where the character `name` is.
    MoveToUser { name: String },
    /// `/zoe` **and** `/zoe2` (0x0C) — spawn `count` of a monster. Both
    /// builders write the 7-byte body `{u16,u32,u8}` [V original builder].
    ///
    /// **Both commands emit this one sub-id.** `Zoe2` is not a distinct packet:
    /// it is a client-side batching wrapper that splits a large count into
    /// chunks of 200 and paces them, and every chunk is an ordinary `0x000C`.
    /// So the 34 recovered 0x7010 builders cover only 33 distinct sub-ids.
    ///
    /// The monster is named by codename and resolved client-side against the
    /// same unified ref-object map `MakeItem` uses; the gate is `TypeID 1/2/1`
    /// (character / NPC / monster) where `MakeItem`'s is `TypeID1 == 3`.
    ///
    /// The server kills each at once, as by a hit of the GM
    /// `[F OpenVSRO, e404152d5]`.
    Zoe { ref_id: u32, count: u8 },
    /// `/ban` (0x0D) — ends the connection of the character `name`. Its account
    /// is not barred.
    Ban { name: String },
    /// `/invisible` (0x0E) — toggle GM invisibility, 2-byte body
    /// [V original builder], and the only sub-command we have ever captured
    /// (`packet_dump/c2s/0x7010.log`).
    Invisible,
    /// `/invincible` (0x0F) — toggle GM invincibility, 2-byte body
    /// [V original builder].
    Invincible,
    /// `/posto` and `/wp` (0x10) — the GM goes to a place.
    PosTo { to: GmPlace },
    /// `/recalluser` (0x11) — the character `name` comes to a place, or to where
    /// the GM is.
    RecallUser { name: String, to: Option<GmPlace> },
    /// `/mobkill` (0x14) — the monster `unique_id` dies, by a hit of the GM or, if
    /// the low byte of `silent` is not 0, by nobody's. The client writes a u16,
    /// of which the server reads that byte.
    MobKill { unique_id: u32, silent: u16 },
    /// Any other command, unread.
    Other { command: u16, args: Bytes },
}

/// A place a [`GmCommand`] names, in the world `world`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GmPlace {
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub world: u16,
}

impl GmCommand {
    /// The u16 sub-command selector. Sourced from the original's own command
    /// registry, not from a bot table — see the variant docs.
    pub fn code(&self) -> u16 {
        match self {
            GmCommand::FindUser { .. } => 0x01,
            GmCommand::GoTown => 0x02,
            GmCommand::ToTown { .. } => 0x03,
            GmCommand::WorldStatus => 0x04,
            GmCommand::Stat { .. } => 0x05,
            GmCommand::LoadMonster { .. } => 0x06,
            GmCommand::MakeItem { .. } => 0x07,
            GmCommand::MoveToUser { .. } => 0x08,
            GmCommand::Zoe { .. } => 0x0C,
            GmCommand::Ban { .. } => 0x0D,
            GmCommand::Invisible => 0x0E,
            GmCommand::Invincible => 0x0F,
            GmCommand::PosTo { .. } => 0x10,
            GmCommand::RecallUser { .. } => 0x11,
            GmCommand::MobKill { .. } => 0x14,
            GmCommand::Other { command, .. } => *command,
        }
    }
}

impl TryFrom<Bytes> for GmCommand {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut r = Cursor::new(&value, "GmCommand");
        Ok(match r.u16()? {
            0x01 => GmCommand::FindUser { name: r.string()? },
            0x02 => GmCommand::GoTown,
            0x03 => GmCommand::ToTown { name: r.string()? },
            0x04 => GmCommand::WorldStatus,
            0x05 => GmCommand::Stat { name: r.string()? },
            0x06 => GmCommand::LoadMonster {
                ref_id: r.u32()?,
                count: r.u8()?,
                rarity: r.u8()?,
            },
            0x07 => GmCommand::MakeItem {
                ref_id: r.u32()?,
                value: r.u8()?,
            },
            0x08 => GmCommand::MoveToUser { name: r.string()? },
            0x0C => GmCommand::Zoe {
                ref_id: r.u32()?,
                count: r.u8()?,
            },
            0x0D => GmCommand::Ban { name: r.string()? },
            0x0E => GmCommand::Invisible,
            0x0F => GmCommand::Invincible,
            0x10 => GmCommand::PosTo {
                to: gm_place(&mut r)?,
            },
            0x11 => {
                let name = r.string()?;
                let named = !r.at_end();
                let to = named.then(|| gm_place(&mut r)).transpose()?;
                GmCommand::RecallUser { name, to }
            }
            0x14 => GmCommand::MobKill {
                unique_id: r.u32()?,
                silent: r.u16()?,
            },
            command => GmCommand::Other {
                command,
                args: value.slice(r.pos..),
            },
        })
    }
}

fn gm_place(r: &mut Cursor) -> Result<GmPlace, SerializationError> {
    Ok(GmPlace {
        region: r.u16()?,
        x: f32::from_bits(r.u32()?),
        y: f32::from_bits(r.u32()?),
        z: f32::from_bits(r.u32()?),
        world: r.u16()?,
    })
}

fn put_gm_place(buf: &mut BytesMut, place: GmPlace) {
    buf.put_u16_le(place.region);
    buf.put_f32_le(place.x);
    buf.put_f32_le(place.y);
    buf.put_f32_le(place.z);
    buf.put_u16_le(place.world);
}

impl From<GmCommand> for Bytes {
    fn from(p: GmCommand) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u16_le(p.code());
        match p {
            GmCommand::FindUser { name }
            | GmCommand::ToTown { name }
            | GmCommand::Stat { name }
            | GmCommand::MoveToUser { name }
            | GmCommand::Ban { name } => put_string(&mut buf, &name),
            GmCommand::LoadMonster {
                ref_id,
                count,
                rarity,
            } => {
                buf.put_u32_le(ref_id);
                buf.put_u8(count);
                buf.put_u8(rarity);
            }
            GmCommand::MakeItem { ref_id, value } => {
                buf.put_u32_le(ref_id);
                buf.put_u8(value);
            }
            GmCommand::Zoe { ref_id, count } => {
                buf.put_u32_le(ref_id);
                buf.put_u8(count);
            }
            GmCommand::PosTo { to } => put_gm_place(&mut buf, to),
            GmCommand::RecallUser { name, to } => {
                put_string(&mut buf, &name);
                if let Some(to) = to {
                    put_gm_place(&mut buf, to);
                }
            }
            GmCommand::MobKill { unique_id, silent } => {
                buf.put_u32_le(unique_id);
                buf.put_u16_le(silent);
            }
            GmCommand::Other { args, .. } => buf.extend_from_slice(&args),
            GmCommand::GoTown
            | GmCommand::WorldStatus
            | GmCommand::Invisible
            | GmCommand::Invincible => {}
        }
        buf.freeze()
    }
}

/// 0xB010 — server → client GM command result ([V original handler]).
///
/// `result` is 1 = ok / 2 = fail. The `u16` after it echoes the request's
/// sub-command on success. On failure it is a code ([`gm_error`]) or, for some
/// commands (0x06, 0x0C and 0x20 among them), the sub-command here too
/// `[F OpenVSRO, e404152d5]`: a vSRO server answered command 0x0B with
/// `02 05 00` [V capture, peer vSRO].
///
/// What follows is a [`GmReport`]. Only a handful of ids carry one, and neither
/// [`GmCommand::MakeItem`] nor [`GmCommand::LoadMonster`] is among them — for
/// those the whole body is the 3-byte head.
///
/// Confirmed against our own capture: every body in `packet_dump/0xb010.log`
/// is `01 0e 00` — ok, echoing the `/invisible` we sent.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct GmResponse {
    pub result: u8,
    /// The [`GmCommand::code`] this answers, or after a failure one of
    /// [`gm_error`]; 0, and not written, for a `result` other than ok and fail.
    pub gm_command_id: u16,
    pub report: GmReport,
}

/// What a GM command that succeeded found out `[F OpenVSRO, e404152d5]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GmReport {
    /// To 0x01 where the character is, and to 0x05 its values. The original
    /// client shows the first and reads nothing of the second.
    Line(String),
    /// To 0x04, how many there are: characters, other figures, and items on
    /// the ground, of which the original server always says 0.
    Counts {
        characters: u32,
        others: u32,
        items: u32,
    },
    /// Behind any other number, still raw: a name for 0x19 and 0x1A, and
    /// nothing for the most.
    Other(Bytes),
}

impl Default for GmReport {
    fn default() -> Self {
        GmReport::Other(Bytes::new())
    }
}

impl GmResponse {
    pub fn is_success(&self) -> bool {
        self.result == GM_RESULT_OK
    }
}

/// `result` values the original branches on; anything else reads nothing.
pub const GM_RESULT_OK: u8 = 1;
pub const GM_RESULT_FAIL: u8 = 2;

/// Why a GM command failed `[F OpenVSRO, e404152d5]`. The original client has a
/// text for [`gm_error::NO_COMMAND`] and none for the others.
pub mod gm_error {
    /// Nobody carries this command out.
    pub const NO_COMMAND: u16 = 5;
    /// The place cannot be reached.
    pub const PLACE: u16 = 0x1402;
    /// The account may not.
    pub const NOT_ALLOWED: u16 = 0x1403;
    /// The character is not in the game.
    pub const NOBODY: u16 = 0x1404;
    /// The body is in a state that the command cannot change.
    pub const BODY_STATE: u16 = 0x1405;
}

impl TryFrom<Bytes> for GmResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        // The original reads the echo on the ok and fail arms alike, and reads
        // nothing at all for any other `result` — so there a body that stops
        // here is legal, and the encoder writes no echo either.
        let gm_command_id = match result {
            GM_RESULT_OK | GM_RESULT_FAIL => r.u16().unwrap_or(0),
            _ => 0,
        };
        let rest = value.slice(r.pos.min(value.len())..);
        let mut r = Cursor::new(&rest, "GmReport");
        let report = match (result, gm_command_id) {
            (GM_RESULT_OK, 0x01 | 0x05) => GmReport::Line(r.string()?),
            (GM_RESULT_OK, 0x04) => GmReport::Counts {
                characters: r.u32()?,
                others: r.u32()?,
                items: r.u32()?,
            },
            _ => GmReport::Other(rest),
        };
        Ok(GmResponse {
            result,
            gm_command_id,
            report,
        })
    }
}

impl From<GmResponse> for Bytes {
    fn from(p: GmResponse) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.result);
        if matches!(p.result, GM_RESULT_OK | GM_RESULT_FAIL) {
            buf.put_u16_le(p.gm_command_id);
        }
        match p.report {
            GmReport::Line(line) => put_string(&mut buf, &line),
            GmReport::Counts {
                characters,
                others,
                items,
            } => {
                buf.put_u32_le(characters);
                buf.put_u32_le(others);
                buf.put_u32_le(items);
            }
            GmReport::Other(rest) => buf.extend_from_slice(&rest),
        }
        buf.freeze()
    }
}

/// 0xB074 — server → client ack for [`ObjectActionRequest`], three bodies by
/// the leading byte. The second byte is the length of the server's action
/// queue, not a code `[V original server]`: the server runs one action per
/// character and keeps at most one waiting behind it, a newer request
/// replacing the waiting one.
/// - `01 <n>` — the request was accepted: with `n` 1 it runs now, with `n` 2
///   it waits behind the running action, and the server starts it itself.
/// - `02 <n>` — an action ended or was cancelled, `n` left: `02 01` means the
///   waiting action has just started.
/// - `03 <n> <error u16>` — refused with a message; the original client shows
///   `error` through its message box.
///
/// Over `packet_dump/0xb074.log` (2026-08-06): `01 01`×703, `02 00`×693,
/// `01 02`×150, `02 01`×134, `01 00`×6, `03 xx 04 40`×20. Reading `01 02` as a
/// refusal made the client send a queued action again once the running one
/// ended — when the server had just started it.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ObjectActionResponse {
    /// `01 <n>` — accepted; see [`Self::is_queued`].
    Started { queue_len: u8 },
    /// `02 <n>` — an action ended; `queue_len` are left.
    Ended { queue_len: u8 },
    /// `03 <n> <error u16>` — refused with a message box; `error` is the
    /// original's notice id, not a small ordinal (see `ACTION_ERROR_*`).
    Failed { queue_len: u8, error: u16 },
    /// Anything else — kept raw, log-only.
    Unknown { result: u8, tail: Bytes },
}

impl ObjectActionResponse {
    /// An accepted request that waits behind the running action. The server
    /// starts it when that one ends and says so with `02 <n>` — sending it
    /// again would run it twice.
    pub fn is_queued(&self) -> bool {
        matches!(self, ObjectActionResponse::Started { queue_len } if *queue_len >= 2)
    }
}

impl TryFrom<Bytes> for ObjectActionResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<ObjectActionResponse> {
            match result {
                1 => Some(ObjectActionResponse::Started {
                    queue_len: r.u8().ok()?,
                }),
                2 => Some(ObjectActionResponse::Ended {
                    queue_len: r.u8().ok()?,
                }),
                3 => Some(ObjectActionResponse::Failed {
                    queue_len: r.u8().ok()?,
                    error: r.u16().ok()?,
                }),
                _ => None,
            }
        })()
        // A typed read that leaves bytes over means we guessed the wrong
        // shape — fall back to raw rather than silently dropping data.
        .filter(|_| r.pos == value.len());
        Ok(parsed.unwrap_or_else(|| ObjectActionResponse::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<ObjectActionResponse> for Bytes {
    fn from(p: ObjectActionResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            ObjectActionResponse::Started { queue_len } => {
                buf.put_u8(1);
                buf.put_u8(queue_len);
            }
            ObjectActionResponse::Ended { queue_len } => {
                buf.put_u8(2);
                buf.put_u8(queue_len);
            }
            ObjectActionResponse::Failed { queue_len, error } => {
                buf.put_u8(3);
                buf.put_u8(queue_len);
                buf.put_u16_le(error);
            }
            ObjectActionResponse::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

/// One damage value inside a [`SkillPartDamage`] hit.
///
/// The `kind` byte is kept **raw**. The server resolves an outcome enum
/// internally (1 hit / 2 miss / 4 crit / 5 block / 6 parry / 8 defense)
/// whose numbering is NOT the numbering
/// of this wire byte — on the wire, `2` is the critical marker. Only `1` and
/// `2` have ever been captured (169 hit records), so any other value
/// is an outcome we have never seen: collapsing it to a bool would rewrite it
/// as an ordinary hit on the way back out.
///
/// Both fields come out of a single packed little-endian `u32`
/// [V original handler]: the low byte is this `kind` (the original's
/// "damage state"), the upper **24 bits** are the amount. Reading the byte
/// and then a full `u32` agrees only while the following unnamed field is
/// zero, which it is in every capture we hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageValue {
    /// Wire `kind` byte: 1 = standard, 2 = critical, either with 4 in berserk,
    /// 1 with 0x10 for a hit that only brings states, other = UNKNOWN outcome.
    pub kind: u8,
    /// 24-bit on the wire; values above `0xFF_FFFF` cannot be encoded.
    pub amount: u32,
}

impl DamageValue {
    /// Wire kind for an ordinary hit.
    pub const KIND_NORMAL: u8 = 1;
    /// Wire kind for a critical hit ([U]: skrillax `combat.rs`, and the only
    /// non-1 value in our captures).
    pub const KIND_CRITICAL: u8 = 2;
    /// Joins either of the two when the attacker is in berserk
    /// `[F OpenVSRO, e404152d5]`.
    pub const BERSERK: u8 = 4;
    /// Joins the ordinary one of a skill that deals no damage but brings states
    /// `[F OpenVSRO, e404152d5]`.
    pub const STATES_ALONE: u8 = 0x10;

    pub fn is_critical(&self) -> bool {
        self.kind & !Self::BERSERK == Self::KIND_CRITICAL
    }

    /// True for a `kind` that is neither an ordinary nor a critical hit — an
    /// outcome the presentation layer must treat as log-only rather than as
    /// a plain hit.
    pub fn is_unknown_kind(&self) -> bool {
        let kind = self.kind & !(Self::BERSERK | Self::STATES_ALONE);
        !matches!(kind, Self::KIND_NORMAL | Self::KIND_CRITICAL)
    }
}

/// Where a hit of arm 4 or 5 throws its target [V original handler], or a skill brings who
/// casts it: a region id and the whole units of the place in it [F OpenVSRO, e404152d5].
/// No capture has one yet.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitPosition {
    pub region: u16,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// The payload of one hit record, selected by `flags & 0x7F`.
///
/// The original switches on `flags & 0x7f` over four listed arms plus a
/// catch-all [V original handler], not a set of bit tests: arms 0 and 7 are
/// 9 bytes, arms 4 and 5 are 23, and every other value reads nothing at all.
/// A bit test on `0x08` agrees with the catch-all only by luck and reads
/// arms 4/5 fourteen bytes short, desynchronising the rest of the packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitEffect {
    /// Arm 0 — plain damage: the packed damage word and `states`, the mask of what the hit
    /// brought upon its target, as [`BadStatus`] has them [F OpenVSRO, e404152d5] (zero
    /// in all 145 captured `0xb070` lines).
    Damage { value: DamageValue, states: u32 },
    /// Arms 4 and 5 — arm 0 plus where the target slides to
    /// [V original handler]: [`HIT_ARM_DOWN`] and [`HIT_ARM_BACK`].
    Displaced {
        arm: u8,
        value: DamageValue,
        states: u32,
        pos: HitPosition,
    },
    /// Arm 7 — the wall that the target holds took the hit: how much, how much it still
    /// takes and how much it took when it was new [F OpenVSRO, e404152d5]. Here 0x80 says
    /// that it broke, and the original clears it as a killing blow [V original handler].
    Walled {
        value: DamageValue,
        left: u16,
        holds: u16,
    },
    /// Any other arm: the record is the flag byte alone, no damage is read
    /// and the original zeroes its damage field.
    NoPayload { arm: u8 },
}

/// One hit against one entity: the `0x80` bit of the flag byte plus the arm
/// payload it selects. The original keeps exactly this split — `0x80` goes to
/// a separate bool [V original handler] while `flags & 0x7F`
/// drives the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillPartDamage {
    /// Wire bit `0x80`. Kept verbatim even on arm 7, where the original
    /// discards it after reading, so the byte round-trips.
    pub killing_blow: bool,
    pub effect: HitEffect,
}

impl SkillPartDamage {
    /// An ordinary arm-0 hit — the shape practically every captured record
    /// takes.
    pub fn hit(value: DamageValue) -> Self {
        SkillPartDamage {
            killing_blow: false,
            effect: HitEffect::Damage { value, states: 0 },
        }
    }

    /// An arm-0 hit that killed the target.
    pub fn killing_blow(value: DamageValue) -> Self {
        SkillPartDamage {
            killing_blow: true,
            effect: HitEffect::Damage { value, states: 0 },
        }
    }

    pub fn value(&self) -> Option<DamageValue> {
        match self.effect {
            HitEffect::Damage { value, .. }
            | HitEffect::Displaced { value, .. }
            | HitEffect::Walled { value, .. } => Some(value),
            HitEffect::NoPayload { .. } => None,
        }
    }

    /// This hit was **avoided by the defender**: [`HIT_ARM_AVOIDED`], the arm
    /// that carries no damage word at all.
    pub fn is_avoided(&self) -> bool {
        matches!(
            self.effect,
            HitEffect::NoPayload {
                arm: HIT_ARM_AVOIDED
            }
        )
    }

    /// Whether it was to bring states alone and brought none, for its target resists them
    /// [F OpenVSRO, e404152d5].
    pub fn is_resisted(&self) -> bool {
        match self.effect {
            HitEffect::Damage { value, states } | HitEffect::Displaced { value, states, .. } => {
                value.kind & DamageValue::STATES_ALONE != 0 && states == 0
            }
            HitEffect::Walled { .. } | HitEffect::NoPayload { .. } => false,
        }
    }
}

/// Hit arm 2 — **the defender took no damage**. The record is the flag byte
/// alone; the original reads no damage word and zeroes its damage field
/// [V original handler].
///
/// `[V]` from the whole of `packet_dump/0xb070.log` (1121 lines, 987 hit
/// records): 95 arm-2 records, **every one of them on a player-class defender**
/// (the local character plus four party members) and never once on a monster,
/// appearing independently in either instance slot of a two-instance monster
/// skill — `0,0` ×82, `0,2` ×31, `2,0` ×29, i.e. a per-hit roll at ~25%, not a
/// tail filler. Contrast [`HIT_ARM_DEAD_TARGET`].
///
/// **Which** avoidance it is stays `[U]`. The original's internal resolver enum
/// numbers `2 = MISS`, `5 = BLOCK`, `6 = PARRY`, `8 = defense`,
/// but that enum is not this wire byte's numbering
/// — the wire carries no discriminator and no
/// amount, so miss, parry and block are indistinguishable here. The client
/// presents it as BLOCK.
pub const HIT_ARM_AVOIDED: u8 = 2;

/// Hit arm 4 — the hit knocked its target down, which then lies until its client lets it get
/// up by itself [F OpenVSRO, e404152d5].
pub const HIT_ARM_DOWN: u8 = 4;

/// Hit arm 5 — the hit pushed its target back, which stays on its feet
/// [F OpenVSRO, e404152d5].
pub const HIT_ARM_BACK: u8 = 5;

/// Hit arm 8 — **no hit: the target was already dead**, or an earlier hit of the
/// blow knocked it down [F OpenVSRO, e404152d5]. Also payload-less.
///
/// `[V]` from the same dump: 28 records, **28 of 28** the second instance of a
/// two-instance basic attack whose *first* instance carried the `0x80` killing
/// blow. Unlike [`HIT_ARM_AVOIDED`] it never appears in the first slot and
/// never on a contested roll, so it is a filler, not an outcome, and it
/// correctly produces no popup.
pub const HIT_ARM_DEAD_TARGET: u8 = 8;

/// Damage dealt to a single target entity by one action instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerEntityDamage {
    /// Unique id of the entity taking the damage.
    pub target: u32,
    /// One entry per damage instance (count = [`DamageContent::instance_count`],
    /// no per-entity prefix on the wire).
    pub hits: Vec<SkillPartDamage>,
}

/// The damage block of an attack-kind [`ObjectActionUpdate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamageContent {
    /// Hits per entity (multi-hit skills; 1 for basic attacks).
    pub instance_count: u8,
    /// u8-count-prefixed list of damaged entities.
    pub entities: Vec<PerEntityDamage>,
}

/// What kind of action a 0xB070 update describes. On the wire that is a byte of bits, and what
/// each of them brings follows in this order: 1 damage, 8 and 2 a place [F OpenVSRO, e404152d5].
#[derive(Clone, Debug, PartialEq)]
pub enum ActionKind {
    /// Self-casts / buffs — no damage payload observed.
    None,
    /// The cast of a skill with `'fitp'` begins: it goes the way its caster looks from now on, not
    /// after its target. No bit says so, but that way follows them, as the angle in radians
    /// from x to z [F OpenVSRO, e404152d5].
    Ahead { angle: f32 },
    /// A swing/cast that dealt damage; `None` damage = swing without payload.
    Attack { damage: Option<DamageContent> },
    /// Who casts it comes to another place: it `runs` there (8), faster than anyone walks, or is
    /// there at once (2). Before that it may have hit (1) [F OpenVSRO, e404152d5].
    Leap {
        to: HitPosition,
        runs: bool,
        damage: Option<DamageContent>,
    },
}

impl ActionKind {
    /// What it dealt, if it says so.
    pub fn damage(&self) -> Option<&DamageContent> {
        match self {
            Self::Attack { damage } | Self::Leap { damage, .. } => damage.as_ref(),
            Self::None | Self::Ahead { .. } => None,
        }
    }

    fn parse(r: &mut Reader, len: usize) -> Option<Self> {
        let bits = r.u8().ok()?;
        let damage = if bits & 1 != 0 && r.pos < len {
            Some(ObjectActionUpdate::parse_damage(r)?)
        } else {
            None
        };
        Some(match bits {
            0 => Self::None,
            1 => Self::Attack { damage },
            2 | 3 | 8 | 9 => Self::Leap {
                to: ObjectActionUpdate::parse_place(r)?,
                runs: bits & 8 != 0,
                damage,
            },
            _ => return None,
        })
    }
}

/// 0xB070 — server → client: one action instance executes (a basic-attack
/// swing or skill cast). This is where per-hit damage arrives; the matching
/// [`SkillEnd`] later echoes `instance`.
///
/// Layout = skrillax's `PerformActionUpdate` minus its `unknown_4` u32: our
/// live captures (`packet_dump/0xb070.log`, all 20 bytes, e.g.
/// `01 0030 c6980000 90890500 27060000 00000000 00` = self-buff, target 0,
/// kind none) only fit without it. The all-zero tail can't fully disambiguate
/// the two layouts — re-adding the u32 before `target` is the first thing to
/// try if real attack captures land in [`Self::Unknown`].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ObjectActionUpdate {
    Success {
        /// Observed 0x3000 in captures (skrillax: 0x3002 | 0x3000).
        unknown: u16,
        /// Ref skill id (basic attacks use the weapon's base-attack skill).
        skill_id: u32,
        /// Unique id of the acting entity.
        source: u32,
        /// Cast-instance counter, echoed by [`SkillEnd`].
        instance: u32,
        /// Unique id of the primary target (0 for self-casts).
        target: u32,
        kind: ActionKind,
    },
    /// `02 <error u16>` — the action failed and the original pops a message
    /// box. The handler's non-success branch is a single 2-byte read followed
    /// by the message-box call [V original handler], so the tail
    /// is exactly one `u16` — which is why the captured `02 06 30` / `02 10 30`
    /// used to fall into `Unknown` against the old 1-byte model (#232).
    Failure { error: u16 },
    /// Any shape the typed parse doesn't fit — kept raw, log-only.
    Unknown { result: u8, tail: Bytes },
}

impl ObjectActionUpdate {
    /// Parse the post-`result` body of the success shape; any error or
    /// leftover bytes reject the whole typed read (→ `Unknown`).
    fn parse_success(value: &Bytes) -> Option<ObjectActionUpdate> {
        let mut r = Reader::new(value);
        let _ = r.u8().ok()?; // result, already known == 1
        let unknown = r.u16().ok()?;
        let skill_id = r.u32().ok()?;
        let source = r.u32().ok()?;
        let instance = r.u32().ok()?;
        let target = r.u32().ok()?;
        let kind = match ActionKind::parse(&mut r, value.len())? {
            ActionKind::None if r.pos < value.len() => ActionKind::Ahead {
                angle: r.f32().ok()?,
            },
            kind => kind,
        };
        (r.pos == value.len()).then_some(ObjectActionUpdate::Success {
            unknown,
            skill_id,
            source,
            instance,
            target,
            kind,
        })
    }

    fn parse_damage(r: &mut Reader) -> Option<DamageContent> {
        let instance_count = r.u8().ok()?;
        let entity_count = r.u8().ok()?;
        let mut entities = Vec::with_capacity(entity_count as usize);
        for _ in 0..entity_count {
            let target = r.u32().ok()?;
            let mut hits = Vec::with_capacity(instance_count as usize);
            for _ in 0..instance_count {
                hits.push(Self::parse_hit(r)?);
            }
            entities.push(PerEntityDamage { target, hits });
        }
        Some(DamageContent {
            instance_count,
            entities,
        })
    }

    /// One hit record [V original handler]. The flag byte splits into a
    /// killing-blow bit (`0x80`) and an arm selector (`flags & 0x7F`) whose
    /// arms have four different lengths.
    fn parse_hit(r: &mut Reader) -> Option<SkillPartDamage> {
        let flags = r.u8().ok()?;
        let arm = flags & 0x7F;
        let effect = match arm {
            0 => HitEffect::Damage {
                value: Self::parse_damage_word(r)?,
                states: r.u32().ok()?,
            },
            4 | 5 => {
                let value = Self::parse_damage_word(r)?;
                let states = r.u32().ok()?;
                HitEffect::Displaced {
                    arm,
                    value,
                    states,
                    pos: Self::parse_place(r)?,
                }
            }
            7 => HitEffect::Walled {
                value: Self::parse_damage_word(r)?,
                left: r.u16().ok()?,
                holds: r.u16().ok()?,
            },
            _ => HitEffect::NoPayload { arm },
        };
        Some(SkillPartDamage {
            killing_blow: flags & 0x80 != 0,
            effect,
        })
    }

    /// The packed damage word: `u8 damage state | u24 amount`, LE.
    fn parse_damage_word(r: &mut Reader) -> Option<DamageValue> {
        let word = r.u32().ok()?;
        Some(DamageValue {
            kind: (word & 0xFF) as u8,
            amount: word >> 8,
        })
    }

    fn parse_place(r: &mut Reader) -> Option<HitPosition> {
        Some(HitPosition {
            region: r.u16().ok()?,
            x: r.i32().ok()?,
            y: r.i32().ok()?,
            z: r.i32().ok()?,
        })
    }
}

/// Encode one hit record — the inverse of `ObjectActionUpdate::parse_hit`.
fn write_hit(buf: &mut BytesMut, hit: &SkillPartDamage) {
    let arm = match hit.effect {
        HitEffect::Damage { .. } => 0,
        HitEffect::Displaced { arm, .. } | HitEffect::NoPayload { arm } => arm & 0x7F,
        HitEffect::Walled { .. } => 7,
    };
    buf.put_u8(arm | if hit.killing_blow { 0x80 } else { 0 });
    let word = |v: &DamageValue| (v.amount & 0x00FF_FFFF) << 8 | v.kind as u32;
    match &hit.effect {
        HitEffect::Damage { value, states } => {
            buf.put_u32_le(word(value));
            buf.put_u32_le(*states);
        }
        HitEffect::Displaced {
            value, states, pos, ..
        } => {
            buf.put_u32_le(word(value));
            buf.put_u32_le(*states);
            pos.serialize_to(buf);
        }
        HitEffect::Walled { value, left, holds } => {
            buf.put_u32_le(word(value));
            buf.put_u16_le(*left);
            buf.put_u16_le(*holds);
        }
        HitEffect::NoPayload { .. } => {}
    }
}

/// Encode an [`ActionKind`] + optional damage block — the shared tail of
/// [`ObjectActionUpdate`] and [`SkillEnd`].
fn write_action_kind(buf: &mut BytesMut, kind: &ActionKind) {
    match kind {
        ActionKind::None => buf.put_u8(0),
        ActionKind::Ahead { angle } => {
            buf.put_u8(0);
            buf.put_f32_le(*angle);
        }
        ActionKind::Leap { to, runs, damage } => {
            let place = if *runs { 8 } else { 2 };
            buf.put_u8(place | u8::from(damage.is_some()));
            if let Some(damage) = damage {
                write_damage(buf, damage);
            }
            to.serialize_to(buf);
        }
        ActionKind::Attack { damage } => {
            buf.put_u8(1);
            if let Some(damage) = damage {
                write_damage(buf, damage);
            }
        }
    }
}

/// Encode a damage block — the inverse of `ObjectActionUpdate::parse_damage`.
fn write_damage(buf: &mut BytesMut, damage: &DamageContent) {
    buf.put_u8(damage.instance_count);
    buf.put_u8(damage.entities.len() as u8);
    for entity in &damage.entities {
        buf.put_u32_le(entity.target);
        for hit in &entity.hits {
            write_hit(buf, hit);
        }
    }
}

impl TryFrom<Bytes> for ObjectActionUpdate {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = match result {
            1 => ObjectActionUpdate::parse_success(&value),
            2 => match r.u16() {
                Ok(error) if r.pos == value.len() => Some(ObjectActionUpdate::Failure { error }),
                _ => None,
            },
            _ => None,
        };
        Ok(parsed.unwrap_or_else(|| ObjectActionUpdate::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<ObjectActionUpdate> for Bytes {
    fn from(p: ObjectActionUpdate) -> Self {
        let mut buf = BytesMut::new();
        match p {
            ObjectActionUpdate::Success {
                unknown,
                skill_id,
                source,
                instance,
                target,
                kind,
            } => {
                buf.put_u8(1);
                buf.put_u16_le(unknown);
                buf.put_u32_le(skill_id);
                buf.put_u32_le(source);
                buf.put_u32_le(instance);
                buf.put_u32_le(target);
                write_action_kind(&mut buf, &kind);
            }
            ObjectActionUpdate::Failure { error } => {
                buf.put_u8(2);
                buf.put_u16_le(error);
            }
            ObjectActionUpdate::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

/// 0xB071 — server → client: the cast instance ends. Capture-verified vSRO
/// 1.188: `01 <instance u32> <target u32> <kind u8> [DamageContent]` — the
/// same trailing layout as [`ObjectActionUpdate`]. This server delivers
/// TARGETED SKILL DAMAGE here (~0.5 s after the kind-None 0xB070 cast
/// start, roughly the visual hit moment); the 10-byte majority shape is the
/// same layout with target 0, kind 0 (self-buffs / auto-attack ends). A cast
/// that fails at its end is `02 <error u16> <instance u32>` [F OpenVSRO,
/// e404152d5]; none was captured. Anything else lands in [`Self::Unknown`]
/// raw.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum SkillEnd {
    Success {
        /// Echoes the [`ObjectActionUpdate`] cast-instance counter.
        instance: u32,
        /// Unique id of the damaged/affected entity, 0 when none.
        target: u32,
        kind: ActionKind,
    },
    Failure {
        error: u16,
        /// As in [`Self::Success`].
        instance: u32,
    },
    Unknown {
        result: u8,
        tail: Bytes,
    },
}

impl TryFrom<Bytes> for SkillEnd {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<SkillEnd> {
            if result == 2 {
                let (error, instance) = (r.u16().ok()?, r.u32().ok()?);
                return Some(SkillEnd::Failure { error, instance });
            }
            if result != 1 {
                return None;
            }
            let instance = r.u32().ok()?;
            let target = r.u32().ok()?;
            let kind = ActionKind::parse(&mut r, value.len())?;
            Some(SkillEnd::Success {
                instance,
                target,
                kind,
            })
        })()
        // leftover bytes = wrong shape guess; keep raw rather than misread
        .filter(|_| r.pos == value.len());
        Ok(parsed.unwrap_or_else(|| SkillEnd::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<SkillEnd> for Bytes {
    fn from(p: SkillEnd) -> Self {
        let mut buf = BytesMut::new();
        match p {
            SkillEnd::Success {
                instance,
                target,
                kind,
            } => {
                buf.put_u8(1);
                buf.put_u32_le(instance);
                buf.put_u32_le(target);
                write_action_kind(&mut buf, &kind);
            }
            SkillEnd::Failure { error, instance } => {
                buf.put_u8(2);
                buf.put_u16_le(error);
                buf.put_u32_le(instance);
            }
            SkillEnd::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

// --- Skill / mastery learning (0x70A1/0x70A2) -------------------------------
//
// Skill/mastery learning. No longer EXPERIMENTAL (#125, 2026-08-15): the two
// requests are read off the original's builders [V original builder] and
// both acks are capture-dated (2026-08-05). Only the ERROR
// shapes stay assumed — no capture has produced a non-`01` result, so those
// paths keep their bytes raw and warn.

/// 0x70A1 — client → server "learn this skill" (AGENT_SKILL_LEARN) (the skilldata ref id of the
/// next rung of the ladder).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SkillLearnRequest {
    pub ref_skill_id: u32,
}

/// 0xB0A1 — server → client ack for [`SkillLearnRequest`].
///
/// Capture-verified on vSRO 1.188: `01 <ref_skill_id u32>` — the ack is the
/// ONLY learn notification (no character-data refresh follows), so the
/// client applies it to the skill book directly. Error shape assumed
/// `02 <code u16>` by analogy with other acks (uncaptured); anything else
/// lands in [`Self::Unknown`] raw.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum SkillLearnResponse {
    Success { ref_skill_id: u32 },
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

impl TryFrom<Bytes> for SkillLearnResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<SkillLearnResponse> {
            match result {
                1 => Some(SkillLearnResponse::Success {
                    ref_skill_id: r.u32().ok()?,
                }),
                2 => Some(SkillLearnResponse::Failure(r.u16().ok()?)),
                _ => None,
            }
        })()
        // leftover bytes = wrong shape guess; keep raw rather than misread
        .filter(|_| r.pos == value.len());
        Ok(parsed.unwrap_or_else(|| SkillLearnResponse::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<SkillLearnResponse> for Bytes {
    fn from(p: SkillLearnResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            SkillLearnResponse::Success { ref_skill_id } => {
                buf.put_u8(1);
                buf.put_u32_le(ref_skill_id);
            }
            SkillLearnResponse::Failure(code) => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
            SkillLearnResponse::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

/// 0x70A2 — client → server "raise this mastery" (AGENT_SKILL_MASTERY_LEARN) by `amount` levels (the
/// vanilla client always sends 1).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MasteryLearnRequest {
    pub mastery_id: u32,
    pub amount: u8,
}

/// 0xB0A2 — server → client ack for [`MasteryLearnRequest`].
///
/// Capture-verified on vSRO 1.188: `01 <mastery_id u32> <new_level u8>`
/// (e.g. `01 01010000 05` = Bicheon raised to 5). Error shape assumed
/// `02 <code u16>` (uncaptured); anything else lands in [`Self::Unknown`].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum MasteryLearnResponse {
    Success { mastery_id: u32, new_level: u8 },
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

impl TryFrom<Bytes> for MasteryLearnResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<MasteryLearnResponse> {
            match result {
                1 => Some(MasteryLearnResponse::Success {
                    mastery_id: r.u32().ok()?,
                    new_level: r.u8().ok()?,
                }),
                2 => Some(MasteryLearnResponse::Failure(r.u16().ok()?)),
                _ => None,
            }
        })()
        .filter(|_| r.pos == value.len());
        Ok(parsed.unwrap_or_else(|| MasteryLearnResponse::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<MasteryLearnResponse> for Bytes {
    fn from(p: MasteryLearnResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            MasteryLearnResponse::Success {
                mastery_id,
                new_level,
            } => {
                buf.put_u8(1);
                buf.put_u32_le(mastery_id);
                buf.put_u8(new_level);
            }
            MasteryLearnResponse::Failure(code) => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
            MasteryLearnResponse::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

// --- Server notice push (0x300C) --------------------------------------------
//
// The discriminator is **one u16**, not `u8 type` + `u8 unk01`. The original's
// handler [V original handler] does a single read and then switches on
// its low 16 bits over eighteen `0x0Cxx` labels; xBot's second "unk01"
// byte is simply that u16's high byte, constant `0x0C` in every sample — which
// is why it looked like a stable but meaningless field. The capture pins it:
// `05 0c 43 95 00 00` is six bytes, so u16 `0x0C05` + u32 ref id, and a u32
// discriminator would leave two bytes and read the id as 0.
//
// What follows each of them is [F OpenVSRO, e404152d5]; `0x0C05` and `0x0C18` are
// captured besides. A code whose fields do not fill the body falls through to `Raw`
// rather than being misread, and so does every other code: most of them come alone.

/// `0x0C05` — a unique monster appeared.
pub const NOTICE_UNIQUE_APPEARED: u16 = 0x0C05;
/// `0x0C06` — a unique monster was killed.
pub const NOTICE_UNIQUE_KILLED: u16 = 0x0C06;
/// `0x0C14` — the Roc goes berserk.
pub const NOTICE_ROC_RAGES: u16 = 0x0C14;
/// `0x0C15` — the Roc leaves.
pub const NOTICE_ROC_LEAVES: u16 = 0x0C15;
/// `0x0C16` — a text of the user's data.
pub const NOTICE_TEXT: u16 = 0x0C16;
/// `0x0C17` — a shrine of the war of the job guilds opens soon.
pub const NOTICE_SHRINE_SOON: u16 = 0x0C17;
/// `0x0C18` — it opens for one side of the jobs.
pub const NOTICE_SHRINE_OPENS: u16 = 0x0C18;
/// `0x0C19` — whom it is open for now, which the original shows without a word.
pub const NOTICE_SHRINE_SIDE: u16 = 0x0C19;
/// `0x0C1A` — the copy of a world that one is in ends soon.
pub const NOTICE_WORLD_ENDS: u16 = 0x0C1A;
/// `0x0C1B` — the leader of the party chose a world.
pub const NOTICE_WORLD_CHOSEN: u16 = 0x0C1B;
/// `0x0C1C` — a text of the user's data, and where it goes.
pub const NOTICE_TEXT_AT: u16 = 0x0C1C;

/// 0x300C — server → client notice push.
///
/// The three shrines go by 0 to 2. Whom one is open for, its `side`, is 0 nobody, 1 the
/// traders and the hunters, 2 the thieves and 3 all of them.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum NoticeUpdate {
    /// [`NOTICE_UNIQUE_APPEARED`] — `ref_id` is a ref-data object id, not a
    /// model id: the original hands it to the ref-data
    /// lookup. Capture-verified: `05 0c 43 95 00 00` → 38211.
    UniqueAppeared { ref_id: u32 },
    /// [`NOTICE_UNIQUE_KILLED`] — same lookup plus the killer's name.
    UniqueKilled { ref_id: u32, player: String },
    /// [`NOTICE_ROC_RAGES`] — in how many minutes, 0 for now and 0xFF for once more.
    RocRages { minutes: u8 },
    /// [`NOTICE_ROC_LEAVES`] — in how many minutes.
    RocLeaves { minutes: u8 },
    /// [`NOTICE_TEXT`]
    Text { key: String },
    /// [`NOTICE_SHRINE_SOON`] — in how many minutes it opens.
    ShrineSoon { shrine: u8, minutes: u8 },
    /// [`NOTICE_SHRINE_OPENS`] — the first two shrines have `times`, the third has none
    /// (`18 0c 02 03`, packet_dump/0x300c.log).
    ShrineOpens {
        shrine: u8,
        side: u8,
        times: Option<ShrineTimes>,
    },
    /// [`NOTICE_SHRINE_SIDE`]
    ShrineSide { shrine: u8, side: u8 },
    /// [`NOTICE_WORLD_ENDS`] — in how many minutes.
    WorldEnds { minutes: u8 },
    /// [`NOTICE_WORLD_CHOSEN`] — its number in `gameworlddata.txt`.
    WorldChosen { world: u16 },
    /// [`NOTICE_TEXT_AT`] — `place` is 1 for a toast and 2 for the system messages.
    TextAt { place: u8, key: String },
    /// Any other code — kept whole, code included.
    Raw { code: u16, tail: Bytes },
}

/// Since when a shrine counts for its side and when it opens, each by month, day, hour and
/// minute.
#[derive(Serialize, Deserialize, ByteSize, Clone, Copy, Debug, PartialEq)]
pub struct ShrineTimes {
    pub since: [u8; 4],
    pub opens: [u8; 4],
}

impl NoticeUpdate {
    /// The wire code this notice carries.
    pub fn code(&self) -> u16 {
        match self {
            NoticeUpdate::UniqueAppeared { .. } => NOTICE_UNIQUE_APPEARED,
            NoticeUpdate::UniqueKilled { .. } => NOTICE_UNIQUE_KILLED,
            NoticeUpdate::RocRages { .. } => NOTICE_ROC_RAGES,
            NoticeUpdate::RocLeaves { .. } => NOTICE_ROC_LEAVES,
            NoticeUpdate::Text { .. } => NOTICE_TEXT,
            NoticeUpdate::ShrineSoon { .. } => NOTICE_SHRINE_SOON,
            NoticeUpdate::ShrineOpens { .. } => NOTICE_SHRINE_OPENS,
            NoticeUpdate::ShrineSide { .. } => NOTICE_SHRINE_SIDE,
            NoticeUpdate::WorldEnds { .. } => NOTICE_WORLD_ENDS,
            NoticeUpdate::WorldChosen { .. } => NOTICE_WORLD_CHOSEN,
            NoticeUpdate::TextAt { .. } => NOTICE_TEXT_AT,
            NoticeUpdate::Raw { code, .. } => *code,
        }
    }

    /// What follows `code`, or `None` for a code without fields of its own.
    fn read(code: u16, c: &mut Cursor) -> Result<Option<Self>, SerializationError> {
        Ok(Some(match code {
            NOTICE_UNIQUE_APPEARED => NoticeUpdate::UniqueAppeared { ref_id: c.u32()? },
            NOTICE_UNIQUE_KILLED => NoticeUpdate::UniqueKilled {
                ref_id: c.u32()?,
                player: c.string()?,
            },
            NOTICE_ROC_RAGES => NoticeUpdate::RocRages { minutes: c.u8()? },
            NOTICE_ROC_LEAVES => NoticeUpdate::RocLeaves { minutes: c.u8()? },
            NOTICE_TEXT => NoticeUpdate::Text { key: c.string()? },
            NOTICE_SHRINE_SOON => NoticeUpdate::ShrineSoon {
                shrine: c.u8()?,
                minutes: c.u8()?,
            },
            NOTICE_SHRINE_OPENS => {
                let (shrine, side) = (c.u8()?, c.u8()?);
                let times = match c.at_end() {
                    true => None,
                    false => Some(ShrineTimes {
                        since: c.take(4)?.try_into().unwrap(),
                        opens: c.take(4)?.try_into().unwrap(),
                    }),
                };
                NoticeUpdate::ShrineOpens {
                    shrine,
                    side,
                    times,
                }
            }
            NOTICE_SHRINE_SIDE => NoticeUpdate::ShrineSide {
                shrine: c.u8()?,
                side: c.u8()?,
            },
            NOTICE_WORLD_ENDS => NoticeUpdate::WorldEnds { minutes: c.u8()? },
            NOTICE_WORLD_CHOSEN => NoticeUpdate::WorldChosen { world: c.u16()? },
            NOTICE_TEXT_AT => NoticeUpdate::TextAt {
                place: c.u8()?,
                key: c.string()?,
            },
            _ => return Ok(None),
        }))
    }
}

impl TryFrom<Bytes> for NoticeUpdate {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut c = Cursor::new(&value, "notice");
        let code = c.u16()?;
        let known = NoticeUpdate::read(code, &mut c).ok().flatten();
        Ok(known
            .filter(|_| c.at_end())
            .unwrap_or_else(|| NoticeUpdate::Raw {
                code,
                tail: value.slice(2..),
            }))
    }
}

impl From<NoticeUpdate> for Bytes {
    fn from(p: NoticeUpdate) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u16_le(p.code());
        match p {
            NoticeUpdate::UniqueAppeared { ref_id } => buf.put_u32_le(ref_id),
            NoticeUpdate::UniqueKilled { ref_id, player } => {
                buf.put_u32_le(ref_id);
                put_string(&mut buf, &player);
            }
            NoticeUpdate::RocRages { minutes }
            | NoticeUpdate::RocLeaves { minutes }
            | NoticeUpdate::WorldEnds { minutes } => buf.put_u8(minutes),
            NoticeUpdate::Text { key } => put_string(&mut buf, &key),
            NoticeUpdate::ShrineSoon { shrine, minutes } => {
                buf.extend_from_slice(&[shrine, minutes]);
            }
            NoticeUpdate::ShrineOpens {
                shrine,
                side,
                times,
            } => {
                buf.extend_from_slice(&[shrine, side]);
                if let Some(ShrineTimes { since, opens }) = times {
                    buf.extend_from_slice(&since);
                    buf.extend_from_slice(&opens);
                }
            }
            NoticeUpdate::ShrineSide { shrine, side } => buf.extend_from_slice(&[shrine, side]),
            NoticeUpdate::WorldChosen { world } => buf.put_u16_le(world),
            NoticeUpdate::TextAt { place, key } => {
                buf.put_u8(place);
                put_string(&mut buf, &key);
            }
            NoticeUpdate::Raw { tail, .. } => buf.extend_from_slice(&tail),
        }
        buf.freeze()
    }
}

// --- Mastery / skill level-DOWN (0x7202/0x7203, 0xB202/0xB203) --------------
//
// Both responses are [V original handler] and both requests [V original builder]:
// the original builds the requests when a reset item is used, and they
// are not the level-UP siblings' shapes (see each request).
//
// The response enums reuse the level-UP shapes verbatim, including the
// `pos == len` guard: a shape that does not consume the body exactly falls
// through to `Unknown` raw instead of being misread. A failure is `02 <code u16>`
// [F OpenVSRO, e404152d5].

/// 0x3204 — server → client: the character has potions that take skills back, and the
/// dealer it asked for that lets it. The client opens its window for them
/// `[F OpenVSRO, e404152d5]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SkillWithdrawalOffer;

/// 0x7202 — client → server "lower this skill", sent when a skill-reset item is
/// used: the item's ref id, the skill, and the level it drops to (its current
/// level minus the levels chosen) `[V original builder]`. It used to be a lone
/// skill id mirrored from [`SkillLearnRequest`], five bytes short.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SkillLevelDownRequest {
    pub ref_item_id: u32,
    pub ref_skill_id: u32,
    pub new_level: u8,
}

/// 0xB202 — server → client ack for [`SkillLevelDownRequest`].
///
/// `01 <new_skill_id u32>` on success — a level-down returns the id of the skill at
/// its new, lower level, or of the one that is forgotten [F OpenVSRO, e404152d5].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum MasterySkillLevelDownResponse {
    Success { new_skill_id: u32 },
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

impl TryFrom<Bytes> for MasterySkillLevelDownResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<MasterySkillLevelDownResponse> {
            match result {
                1 => Some(MasterySkillLevelDownResponse::Success {
                    new_skill_id: r.u32().ok()?,
                }),
                2 => Some(MasterySkillLevelDownResponse::Failure(r.u16().ok()?)),
                _ => None,
            }
        })()
        .filter(|_| r.pos == value.len());
        Ok(
            parsed.unwrap_or_else(|| MasterySkillLevelDownResponse::Unknown {
                result,
                tail: value.slice(1..),
            }),
        )
    }
}

impl From<MasterySkillLevelDownResponse> for Bytes {
    fn from(p: MasterySkillLevelDownResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            MasterySkillLevelDownResponse::Success { new_skill_id } => {
                buf.put_u8(1);
                buf.put_u32_le(new_skill_id);
            }
            MasterySkillLevelDownResponse::Failure(code) => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
            MasterySkillLevelDownResponse::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

/// 0x7203 — client → server "lower this mastery", the same shape as
/// [`SkillLevelDownRequest`]: the reset item's ref id, the mastery, and its new
/// level `[V original builder]`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct MasteryLevelDownRequest {
    pub ref_item_id: u32,
    pub mastery_id: u32,
    pub new_level: u8,
}

/// 0xB203 — server → client ack for [`MasteryLevelDownRequest`].
///
/// `01 <mastery_id u32> <new_level u8>` on success — the exact mirror of
/// [`MasteryLearnResponse`].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum MasteryLevelDownResponse {
    Success { mastery_id: u32, new_level: u8 },
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

impl TryFrom<Bytes> for MasteryLevelDownResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<MasteryLevelDownResponse> {
            match result {
                1 => Some(MasteryLevelDownResponse::Success {
                    mastery_id: r.u32().ok()?,
                    new_level: r.u8().ok()?,
                }),
                2 => Some(MasteryLevelDownResponse::Failure(r.u16().ok()?)),
                _ => None,
            }
        })()
        .filter(|_| r.pos == value.len());
        Ok(parsed.unwrap_or_else(|| MasteryLevelDownResponse::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<MasteryLevelDownResponse> for Bytes {
    fn from(p: MasteryLevelDownResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            MasteryLevelDownResponse::Success {
                mastery_id,
                new_level,
            } => {
                buf.put_u8(1);
                buf.put_u32_le(mastery_id);
                buf.put_u8(new_level);
            }
            MasteryLevelDownResponse::Failure(code) => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
            MasteryLevelDownResponse::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

// --- Stat point allocation (0x7050/0x7051) ----------------------------------
//
// Capture-VERIFIED on vSRO 1.188 (2026-08-06): empty 0x7050 requests ack
// `01` on success and `02 7406` when the wallet is empty.
// The stat-point balance and the new STR/INT arrive
// separately (0x304E StatPoints, 0x303D stats refresh), so
// the acks carry no payload on success. 0x7051 (INT) shares the shape but
// is uncaptured.

/// 0x7050 — client → server "spend one stat point on strength".
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct IncreaseStrRequest;

/// 0x7051 — client → server "spend one stat point on intelligence".
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct IncreaseIntRequest;

/// 0xB050 — server → client ack for [`IncreaseStrRequest`]. Assumed `01` on
/// success and `02 <code u16>` on error by analogy with the other acks;
/// anything else lands in [`Self::Unknown`] raw.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum IncreaseStrResponse {
    Success,
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

/// 0xB051 — server → client ack for [`IncreaseIntRequest`] (same shape as
/// [`IncreaseStrResponse`]).
#[derive(Message, Clone, Debug, PartialEq)]
pub enum IncreaseIntResponse {
    Success,
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

macro_rules! stat_ack_wire {
    ($name:ident) => {
        impl TryFrom<Bytes> for $name {
            type Error = SerializationError;
            fn try_from(value: Bytes) -> Result<Self, Self::Error> {
                let mut r = Reader::new(&value);
                let result = r.u8()?;
                let parsed = (|| -> Option<$name> {
                    match result {
                        1 => Some($name::Success),
                        2 => Some($name::Failure(r.u16().ok()?)),
                        _ => None,
                    }
                })()
                // leftover bytes = wrong shape guess; keep raw rather than misread
                .filter(|_| r.pos == value.len());
                Ok(parsed.unwrap_or_else(|| $name::Unknown {
                    result,
                    tail: value.slice(1..),
                }))
            }
        }

        impl From<$name> for Bytes {
            fn from(p: $name) -> Self {
                let mut buf = BytesMut::new();
                match p {
                    $name::Success => buf.put_u8(1),
                    $name::Failure(code) => {
                        buf.put_u8(2);
                        buf.put_u16_le(code);
                    }
                    $name::Unknown { result, tail } => {
                        buf.put_u8(result);
                        buf.extend_from_slice(&tail);
                    }
                }
                buf.freeze()
            }
        }
    };
}

stat_ack_wire!(IncreaseStrResponse);
stat_ack_wire!(IncreaseIntResponse);

// --- NPC talk (0x7046/0xB046, 0x704B/0xB04B) --------------------------------
//
// The vSRO server acks a talk with `01` and the echoed talk option, refuses it
// with `02 0500` (out of range or not selected) or `02 0b1c` (a talk is
// already open; closing it first clears that), and acks the close with a bare
// `01` [V capture, peer vSRO].

/// 0x7046 — client → server "start talking to this NPC" (flag 1 = open the
/// talk dialog).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct TalkRequest {
    pub unique_id: u32,
    pub talk_flag: u8,
}

/// Talk option 0x0C, the one whose success carries a byte more.
pub const TALK_OPTION_WITH_EXTRA: u8 = 0x0C;

/// 0xB046 — server → client answer to [`TalkRequest`], read as the original
/// reads it [V original handler]: result 1 is followed by the talk option and,
/// for option 0x0C only, one byte more; result 2 by a u16 code; any other
/// result by nothing. The dialog itself is not in this answer. The extra byte
/// is 1 while the special goods (3-3-8-2) are on sale, else 0: the original
/// server sends its flag of that sale [F OpenVSRO, e404152d5].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum TalkResponse {
    Success { talk_id: u8, extra: Option<u8> },
    Failure(u16),
    Other(u8),
}

impl TryFrom<Bytes> for TalkResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        Ok(match r.u8()? {
            1 => {
                let talk_id = r.u8()?;
                let extra = match talk_id {
                    TALK_OPTION_WITH_EXTRA => Some(r.u8()?),
                    _ => None,
                };
                TalkResponse::Success { talk_id, extra }
            }
            2 => TalkResponse::Failure(r.u16()?),
            result => TalkResponse::Other(result),
        })
    }
}

impl From<TalkResponse> for Bytes {
    fn from(p: TalkResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            TalkResponse::Success { talk_id, extra } => {
                buf.put_u8(1);
                buf.put_u8(talk_id);
                if let Some(extra) = extra {
                    buf.put_u8(extra);
                }
            }
            TalkResponse::Failure(code) => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
            TalkResponse::Other(result) => buf.put_u8(result),
        }
        buf.freeze()
    }
}

/// 0x7059 — client → server "make this teleporter my recall point"
/// (`DesignateRecall`). A single u32, verified from the original's builder.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct TeleportRecallRequest {
    pub teleport_unique_id: u32,
}

/// 0xB059 — server → client answer to [`TeleportRecallRequest`]: `01` alone
/// when the recall point is set, else `02` and a u16 code. The original client
/// reads a code after any result but 1 [V original handler], and the original
/// server writes exactly these two forms [V original server]. No capture holds
/// one.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum TeleportRecallResponse {
    Success,
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

stat_ack_wire!(TeleportRecallResponse);

/// 0x705A — client → server "teleport me via this teleporter": the
/// teleporter's unique id and a kind, then a u32 for kind 2 (the teleportdata
/// id of the destination) and a u8 for kinds 3 and 5; any other kind carries
/// nothing more [V original builder]. The original client sent kind 1 as
/// these 5 bytes alone, `0900000001` [V capture, peer original client]. The
/// byte of kind 3 picks one of the places that a gate lists when it is selected
/// (0xB045), that of kind 5 a saved point [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct TeleportRequest {
    pub npc_unique_id: u32,
    pub kind: u8,
    #[sro_packet(when = "kind == 2")]
    pub destination_id: Option<u32>,
    #[sro_packet(when = "kind == 3 || kind == 5")]
    pub extra: Option<u8>,
}

/// 0xB05A — server → client ack for [`TeleportRequest`]. `01` is success; the
/// original client does nothing with it `[V original handler]`.
///
/// `02 <u16>` is a status, not only a refusal: the original server ends its
/// 0x705A handler with it on the success path too, so `02 01 00` accompanies a
/// successful teleport — seen 2026-08-07, then `01` and the 0x34B5 reset
/// `[V capture, peer vSRO]` — and every other code is a refusal. The original
/// client shows a code through its error texts where it has one, and has none
/// for 1 `[V original handler]`.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum TeleportResponse {
    /// `01`.
    Success,
    /// `02 <code u16>`: 1 accompanies success, any other code refuses.
    Status { code: u16 },
    /// Anything else — kept raw, log-only.
    Unknown { result: u8, tail: Bytes },
}

impl TryFrom<Bytes> for TeleportResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let mut r = Reader::new(&value);
        let result = r.u8()?;
        let parsed = (|| -> Option<TeleportResponse> {
            match result {
                1 => Some(TeleportResponse::Success),
                2 => Some(TeleportResponse::Status {
                    code: r.u16().ok()?,
                }),
                _ => None,
            }
        })()
        .filter(|_| r.pos == value.len());
        Ok(parsed.unwrap_or_else(|| TeleportResponse::Unknown {
            result,
            tail: value.slice(1..),
        }))
    }
}

impl From<TeleportResponse> for Bytes {
    fn from(p: TeleportResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            TeleportResponse::Success => buf.put_u8(1),
            TeleportResponse::Status { code } => {
                buf.put_u8(2);
                buf.put_u16_le(code);
            }
            TeleportResponse::Unknown { result, tail } => {
                buf.put_u8(result);
                buf.extend_from_slice(&tail);
            }
        }
        buf.freeze()
    }
}

/// 0x705B — client → server "abort the cast I am in the middle of". Empty body.
///
/// The cancel behind `GDR_DI_CANCEL`, the button on the cast/delay gauge.
/// `[V original builder]`: the original builds it in two places, both times
/// opening 0x705B with no payload, and the surrounding UI strings are
/// `UIIT_STT_TRANSITION_CANCEL` (the button) and
/// `UIIT_MSG_TRANSITION_CANCEL_RESULT` (the ack's message).
///
/// ⚠️ **vSRO never writes the [`TransitionCastingCancelResponse`]**, so a
/// go-sro-derived server is expected to ignore this. Do not read silence as a
/// malformed request — read it as an unimplemented one. Distinct from
/// [`ObjectActionRequest::Cancel`] (`0x7074`, byte `02`), which aborts the
/// object-action loop and has no bearing on a `0x704C` item cast.
#[derive(Message, Clone, Debug, Default)]
pub struct TransitionCastingCancelRequest;

empty_packet!(TransitionCastingCancelRequest);

/// 0xB05B — server → client: result of [`TransitionCastingCancelRequest`].
///
/// `[V original handler]`: `result == 1` is bare and
/// shows `UIIT_MSG_TRANSITION_CANCEL_RESULT`; `result == 2` carries a `u16` the
/// original reads but never displays. Same shape as [`LogoutCancelResponse`],
/// which is the other "cancel a pending countdown" pair. The original's server
/// sends the second alone, with 6 when there was nothing to cancel: that a cast
/// ends is told by the state of who cast it [F OpenVSRO, e404152d5].
///
/// Unobserved in any capture of ours — see the request's note.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct TransitionCastingCancelResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error: Option<u16>,
}

/// 0x704B — client → server "close the talk session with this NPC".
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CloseTalkRequest {
    pub unique_id: u32,
}

/// 0xB04B — server → client ack for [`CloseTalkRequest`]: `01`, or `02` and a
/// u16 code [V original handler].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum CloseTalkResponse {
    Success,
    Failure(u16),
    Unknown { result: u8, tail: Bytes },
}

stat_ack_wire!(CloseTalkResponse);

/// [`EntityStateUpdate::kind`]: the entity's life state changed.
pub const STATE_KIND_LIFE: u8 = 0;
/// [`EntityStateUpdate::kind`]: the entity's motion state changed.
pub const STATE_KIND_MOTION: u8 = 1;
/// [`EntityStateUpdate::kind`]: the entity's body state changed (invisibility,
/// invincibility, stealth, berserk — skrillax `UpdatedState::Body`).
pub const STATE_KIND_BODY: u8 = 4;
/// [`EntityStateUpdate::kind`]: the character has another
/// [`Mark`](crate::agent::murder::Mark) [F OpenVSRO, e404152d5].
pub const STATE_KIND_MURDER: u8 = 7;
/// Life-state values (kind 0).
pub const LIFE_STATE_ALIVE: u8 = 1;
pub const LIFE_STATE_DEAD: u8 = 2;

/// Motion-state values (kind 1), from live 0x30BF captures: monsters toggling
/// their wander gait send `2` when they start strolling and `3` when they run
/// (`packet_dump/0x30bf.log`: 15 walk vs 41 run lines in one session). The
/// same byte is the `motion_state` of every spawn/state block.
pub const MOTION_STATE_WALK: u8 = 2;
pub const MOTION_STATE_RUN: u8 = 3;
/// The character stands up, or stands [F OpenVSRO, e404152d5].
pub const MOTION_STATE_STAND: u8 = 0;
/// The character sits down, or sits [F OpenVSRO, e404152d5].
pub const MOTION_STATE_SIT: u8 = 4;

/// A state kind the census found on the wire but no source names: a clean 1/0
/// toggle that appears **only on the local player's uid** (16 of the 120
/// `packet_dump/0x30bf.log` bodies), goes `1` when a fight starts, and whose
/// `→ 0` transition lands in the same millisecond as a death in 6 of 8 cases —
/// i.e. at every captured death. Read as the in-combat flag the spawn record
/// also carries; `[S meaning from timing]`.
pub const STATE_KIND_COMBAT: u8 = 8;

/// Body-state values (kind 4), from skrillax's `BodyState`. The three that
/// hide the entity are grouped in [`body_state_is_invisible`].
pub const BODY_STATE_NONE: u8 = 0;
/// The minute the five points of the gauge buy (0x70A7) `[F OpenVSRO,
/// e404152d5]`. No capture of a vSRO server has it.
pub const BODY_STATE_BERSERK: u8 = 1;
/// How long a berserk lasts. No packet says it `[F OpenVSRO, e404152d5]`.
pub const BERSERK_SECONDS: u32 = 60;
/// Post-resurrect invulnerability (skrillax: `Untouchable`). All three captured
/// revives set it in the same millisecond as life→alive and clear it after
/// 6.13–6.29 s; it occurs nowhere else in the capture.
pub const BODY_STATE_UNTOUCHABLE: u8 = 2;
pub const BODY_STATE_GM_INVINCIBLE: u8 = 3;
pub const BODY_STATE_GM_INVISIBLE: u8 = 4;
pub const BODY_STATE_STEALTH: u8 = 6;
pub const BODY_STATE_INVISIBLE: u8 = 7;

/// 0xB0BD — server → client: a buff landed on an entity. The original reads
/// the target, the skill and the buff's instance id, then up to three more
/// fields that the skill's skilldata row decides [V original handler]: an u8
/// when one of its params Param2..Param50 is `efta`, an u32 when one is
/// `getv` followed by `RPBU`, `STDU` or `DTDR`, and an u32 when one is
/// `hitm`, in that order. Without the skill row a reader cannot tell them
/// apart, so they are kept as they came. The vSRO server sends none for the
/// skill 39110 it self-casts on every join (`packet_dump/0xb0bd.log`, 12-byte
/// bodies) [V capture, peer vSRO]. No duration on the wire — the client
/// derives it from skilldata's `'dura'` param.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct BuffAdd {
    /// Unique id of the entity the buff applies to.
    pub unique_id: u32,
    pub ref_skill_id: u32,
    /// Instance id echoed by the (assumed) 0xB072 removal.
    pub buff_instance_id: u32,
    /// The skill-dependent fields behind the instance id, as they came.
    pub skill_fields: Bytes,
}

impl TryFrom<Bytes> for BuffAdd {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        Ok(BuffAdd {
            unique_id: r.u32()?,
            ref_skill_id: r.u32()?,
            buff_instance_id: r.u32()?,
            skill_fields: value.slice(r.pos..),
        })
    }
}

impl From<BuffAdd> for Bytes {
    fn from(p: BuffAdd) -> Self {
        let mut buf = BytesMut::with_capacity(12 + p.skill_fields.len());
        buf.put_u32_le(p.unique_id);
        buf.put_u32_le(p.ref_skill_id);
        buf.put_u32_le(p.buff_instance_id);
        buf.extend_from_slice(&p.skill_fields);
        buf.freeze()
    }
}

/// 0xB0BD's counterpart, 0xB072 — buffs removed by instance id. The leading
/// byte is a **COUNT, not a result**: the body is a list.
///
/// Read from the original's handler [V original handler]: it takes one byte,
/// then counts that byte down to zero, so it
/// consumes exactly that many u32 ids, resolving each to its ref skill id
/// locally. The server writer agrees [V original server]: it derives the
/// byte from the size of a vector
/// and writes one u32 per element, while the five single-removal writers
/// hard-code it to 1.
///
/// Every captured line so far is a one-element list (`packet_dump/0xb072.log`,
/// 6 lines 2026-08-11/2026-08-15, e.g. `01 8c030000`) — which is exactly why the
/// earlier "result byte" reading survived: a single-removal capture cannot tell
/// `{result:1, id}` from `{count:1, [id]}`. The decompile can, so a multi-removal
/// push no longer loses every id but the first.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct BuffRemove {
    /// Instance ids to drop, in wire order (count-prefixed, never empty in practice).
    pub buff_instance_ids: Vec<u32>,
}

impl TryFrom<Bytes> for BuffRemove {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let count = r.u8()?;
        let mut buff_instance_ids = Vec::with_capacity(count as usize);
        for _ in 0..count {
            buff_instance_ids.push(r.u32()?);
        }
        Ok(BuffRemove { buff_instance_ids })
    }
}

impl From<BuffRemove> for Bytes {
    fn from(p: BuffRemove) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.buff_instance_ids.len() as u8);
        for id in &p.buff_instance_ids {
            buf.put_u32_le(*id);
        }
        buf.freeze()
    }
}

/// 0xB0BE — server → client: a link the character cast runs from here, to it alone.
/// Its partner has the buff itself, told with 0xB0BD; this end has an instance of its
/// own, which its 0xB072 names. The original's client reads a `u32` more for a skill
/// with `'getv'` RPBU or STDU, which its server never writes [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct LinkAdd {
    pub ref_skill_id: u32,
    pub buff_instance_id: u32,
    pub partner: u32,
    pub partner_name: String,
}

/// 0xB0BC — server → client: what a skill does to a character besides its own frames,
/// told to who sees the character. A leading `u8` selects the body [F OpenVSRO,
/// e404152d5].
#[derive(Message, Clone, Debug, PartialEq)]
pub enum SkillEvent {
    /// `1`: `target` lost the `damage` of each hit, a part of what `ref_skill_id` dealt
    /// to another.
    Damage {
        ref_skill_id: u32,
        killing_blow: bool,
        target: u32,
        damage: Vec<u32>,
    },
    /// `2`: the hits that `ref_skill_id` of `source` deals at one of its turns, long after
    /// its cast.
    Pulse {
        source: u32,
        ref_skill_id: u32,
        damage: DamageContent,
    },
    /// `3`: the hits that a skill deals from `object`, which it laid on the ground. A client
    /// that does not know that skips them.
    Object { object: u32, damage: DamageContent },
    /// `4`: the time bomb on `target` went off, which lost so much.
    Explosion {
        killing_blow: bool,
        target: u32,
        damage: u16,
    },
    /// A body that is not read here, whole.
    Other { kind: u8, body: Bytes },
}

impl SkillEvent {
    const DAMAGE: u8 = 1;
    const PULSE: u8 = 2;
    const OBJECT: u8 = 3;
    const EXPLOSION: u8 = 4;
    const KILLING_BLOW: u8 = 0x80;

    fn flags(killing_blow: bool) -> u8 {
        if killing_blow {
            Self::KILLING_BLOW
        } else {
            0
        }
    }
}

impl TryFrom<Bytes> for SkillEvent {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let kind = r.u8()?;
        if kind == Self::PULSE {
            let (source, ref_skill_id) = (r.u32()?, r.u32()?);
            if let Some(damage) = ObjectActionUpdate::parse_damage(&mut r) {
                return Ok(SkillEvent::Pulse {
                    source,
                    ref_skill_id,
                    damage,
                });
            }
        }
        if kind == Self::OBJECT {
            let object = r.u32()?;
            if let Some(damage) = ObjectActionUpdate::parse_damage(&mut r) {
                return Ok(SkillEvent::Object { object, damage });
            }
        }
        if kind == Self::EXPLOSION {
            return Ok(SkillEvent::Explosion {
                killing_blow: r.u8()? & Self::KILLING_BLOW != 0,
                target: r.u32()?,
                damage: r.u16()?,
            });
        }
        if kind != Self::DAMAGE {
            let body = value.slice(1..);
            return Ok(SkillEvent::Other { kind, body });
        }
        let ref_skill_id = r.u32()?;
        let killing_blow = r.u8()? & Self::KILLING_BLOW != 0;
        let target = r.u32()?;
        let hits = r.u8()?;
        let amount = |_| Ok(u32::from(r.u16()?) | u32::from(r.u8()?) << 16);
        let damage = (0..hits)
            .map(amount)
            .collect::<Result<_, SerializationError>>()?;
        Ok(SkillEvent::Damage {
            ref_skill_id,
            killing_blow,
            target,
            damage,
        })
    }
}

impl From<SkillEvent> for Bytes {
    fn from(p: SkillEvent) -> Self {
        let mut buf = BytesMut::new();
        match p {
            SkillEvent::Damage {
                ref_skill_id,
                killing_blow,
                target,
                damage,
            } => {
                buf.put_u8(SkillEvent::DAMAGE);
                buf.put_u32_le(ref_skill_id);
                buf.put_u8(SkillEvent::flags(killing_blow));
                buf.put_u32_le(target);
                buf.put_u8(damage.len() as u8);
                for amount in damage {
                    buf.put_uint_le(amount.into(), 3);
                }
            }
            SkillEvent::Pulse {
                source,
                ref_skill_id,
                damage,
            } => {
                buf.put_u8(SkillEvent::PULSE);
                buf.put_u32_le(source);
                buf.put_u32_le(ref_skill_id);
                write_damage(&mut buf, &damage);
            }
            SkillEvent::Object { object, damage } => {
                buf.put_u8(SkillEvent::OBJECT);
                buf.put_u32_le(object);
                write_damage(&mut buf, &damage);
            }
            SkillEvent::Explosion {
                killing_blow,
                target,
                damage,
            } => {
                buf.put_u8(SkillEvent::EXPLOSION);
                buf.put_u8(SkillEvent::flags(killing_blow));
                buf.put_u32_le(target);
                buf.put_u16_le(damage);
            }
            SkillEvent::Other { kind, body } => {
                buf.put_u8(kind);
                buf.put_slice(&body);
            }
        }
        buf.freeze()
    }
}

/// [`BuffRemainTime::Own`]: the refresh names no entity.
pub const BUFF_REMAIN_TIME_OWN: u8 = 0;
/// [`BuffRemainTime::Entity`]: the refresh names the entity it applies to.
pub const BUFF_REMAIN_TIME_ENTITY: u8 = 8;

/// 0x3206 — server → client: the remaining time of a running buff. A leading
/// `u8` selects the body.
///
/// A sub-type we do not know, and a known one whose fields do not end on the
/// last byte of the body, are both kept whole rather than half-read: the width
/// of a body we have never seen is not ours to assume.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum BuffRemainTime {
    /// A buff on the player's own character, which the refresh therefore does
    /// not have to name.
    Own {
        /// The instance id [`BuffAdd`] announced the buff under.
        buff_instance_id: u32,
        /// Time left on the buff. It runs down with time spent in the game, not
        /// with the clock, and the server keeps it to whole seconds. A consumer
        /// that shows it must say so.
        remaining_play_ms: u32,
    },
    /// The same for a buff on a pet, which its owner alone is told: as the potion of growth
    /// starts, and as the pet comes up with one [F OpenVSRO, e404152d5]. No capture shows it.
    Entity {
        unique_id: u32,
        buff_instance_id: u32,
        remaining_ms: u32,
    },
    /// Kept as it arrived, so nothing downstream reads a field that is not there.
    Unknown { raw: Bytes },
}

impl TryFrom<Bytes> for BuffRemainTime {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        // A body without the selector byte is not a sub-type we can keep.
        let sub = r.u8()?;
        let rest = value.len() - 1;
        match (sub, rest) {
            (BUFF_REMAIN_TIME_OWN, 8) => Ok(BuffRemainTime::Own {
                buff_instance_id: r.u32()?,
                remaining_play_ms: r.u32()?,
            }),
            (BUFF_REMAIN_TIME_ENTITY, 12) => Ok(BuffRemainTime::Entity {
                unique_id: r.u32()?,
                buff_instance_id: r.u32()?,
                remaining_ms: r.u32()?,
            }),
            _ => Ok(BuffRemainTime::Unknown { raw: value }),
        }
    }
}

impl From<BuffRemainTime> for Bytes {
    fn from(p: BuffRemainTime) -> Self {
        let mut buf = BytesMut::new();
        match p {
            BuffRemainTime::Own {
                buff_instance_id,
                remaining_play_ms,
            } => {
                buf.put_u8(BUFF_REMAIN_TIME_OWN);
                buf.put_u32_le(buff_instance_id);
                buf.put_u32_le(remaining_play_ms);
            }
            BuffRemainTime::Entity {
                unique_id,
                buff_instance_id,
                remaining_ms,
            } => {
                buf.put_u8(BUFF_REMAIN_TIME_ENTITY);
                buf.put_u32_le(unique_id);
                buf.put_u32_le(buff_instance_id);
                buf.put_u32_le(remaining_ms);
            }
            BuffRemainTime::Unknown { raw } => return raw,
        }
        buf.freeze()
    }
}

/// 0x704F — client → server: the character's own posture and gait, one byte.
///
/// The action window's two toggle slots send it (`actionwnddata.txt` 1000
/// `UIIT_CTL_TOG_SIT_STAND_TT`, 1001 `UIIT_CTL_TOG_RUN_WALK_TT`). Its builder
/// opens the packet and writes a single byte [V original builder].
///
/// Value evidence, separated by how strong it is:
/// - `4` sit/stand toggle — **[V capture, peer original client]**, 7 frames of the
///   1.188 client in our recording (`dump/S1-alchemy`, `dump/S2-progress`,
///   2026-09-29). Every one of those seven is `04`.
/// - `2` walk and `3` run — **[F OpenVSRO, e404152d5]**, whose server takes them
///   as [`MOTION_STATE_WALK`] and [`MOTION_STATE_RUN`]. Two one-byte `02` frames
///   are in two other `c2s/0x704f.log` copies whose capture session is not
///   documented; `03` is in no frame in any dump tree on this machine.
///
/// One byte total: there is no sub-command and no target. A toggle carries no
/// state because the server owns it — the client asks, and the server tells
/// whoever sees the character with [`EntityStateUpdate`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct CharacterActionRequest {
    pub action: u8,
}

/// [`CharacterActionRequest::action`]: switch to walking. Same encoding as the
/// movement-state byte the server reports back ([`MOTION_STATE_WALK`]).
pub const CHARACTER_ACTION_WALK: u8 = MOTION_STATE_WALK;
/// [`CharacterActionRequest::action`]: switch to running ([`MOTION_STATE_RUN`]).
pub const CHARACTER_ACTION_RUN: u8 = MOTION_STATE_RUN;
/// [`CharacterActionRequest::action`]: toggle sitting/standing. Unlike the two
/// above this is a *toggle*, not a state — the capture shows the same `04` for
/// sitting down and for getting up.
pub const CHARACTER_ACTION_SIT_STAND: u8 = 4;

impl CharacterActionRequest {
    /// Toggle between sitting and standing.
    pub fn sit_stand() -> Self {
        Self {
            action: CHARACTER_ACTION_SIT_STAND,
        }
    }

    /// Ask for walking or running. `walking` is the state being *asked for*,
    /// not the one being left.
    pub fn gait(walking: bool) -> Self {
        Self {
            action: if walking {
                CHARACTER_ACTION_WALK
            } else {
                CHARACTER_ACTION_RUN
            },
        }
    }
}

/// 0x3091 — client → server: play an emote. **One byte, the emote code.**
///
/// The original's builder opens the packet and writes a single byte
/// [V original builder]. The action window's seven emote
/// slots are its only caller (`actionwnddata.txt` 4000..=4006).
///
/// Direction caveat, the same one [`GetUpRequest`] carries: 0x3091 sits in the
/// 0x3xxx range this repo otherwise treats as S→C. It really does travel both
/// ways, and **with two different bodies** — the builder writes this one byte,
/// the client's own handler reads [`EmoteUpdate`]. That is why the registry
/// binds one type per direction: one type for both would decode another
/// character's emote as a one-byte request, reading the first byte of their
/// entity id as the code and dropping the rest.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EmoteRequest {
    pub emote: u8,
}

/// 0x3091 — server → client: a character plays an emote. Entity first, then
/// the same code [`EmoteRequest`] carries.
///
/// **No frame of this exists in any dump tree here** — `0x3091` has no capture
/// in either direction. The original client registers a handler for it in its
/// first dispatch table [V original handler], and the server writes these two
/// fields to everybody around, the character's own client too
/// [F OpenVSRO, e404152d5].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EmoteUpdate {
    pub unique_id: u32,
    pub emote: u8,
}

/// `actionwnddata.txt` command id → the 0x3091 code that plays it, decompiled
/// arm by arm from the seven callers of the builder above.
///
/// **The wire order is not the slot order** — laugh is 6, pokun is 1, joy is 3.
/// Reading `4000 + n` off the icon row, which is what the window's layout
/// invites, would send five of the seven wrong.
pub const EMOTE_CODES: [(u32, u8); 7] = [
    (4000, 0), // 인사 greeting
    (4001, 6), // 웃음 laugh
    (4002, 1), // 포권 pokun
    (4003, 5), // 네 yes
    (4004, 2), // 돌진 rush
    (4005, 3), // 아자 joy
    (4006, 4), // 아니오 no
];

impl EmoteRequest {
    /// The emote an `actionwnddata.txt` command id plays, if it is one.
    pub fn for_command(command_id: u32) -> Option<Self> {
        EMOTE_CODES
            .iter()
            .find(|(id, _)| *id == command_id)
            .map(|(_, emote)| Self { emote: *emote })
    }
}

/// 0x70A7 — client → server: the hwan (jahwan / berserk) activation request.
///
/// One byte. The original's builder writes exactly one: it opens the packet
/// and writes the byte its caller handed it [V original builder].
///
/// **The value is now measured, not inferred.** Eleven captured frames across
/// four dump trees, every one of them the single byte `01` — including two
/// from the **original** 1.188 client through the proxy chain
/// (`capture-orig/dump/S2-progress`, 2026-09-29) and three from a dedicated
/// berserk capture session (`proxy-berserk`, 2026-10-02). Earlier notes marked
/// this `[U]` with skrillax as the only source for `1 = berserk`; that is
/// superseded — the original sends it.
///
/// What stays `[U]` is the *value space*: the corpus has no caller of
/// that builder, so nothing bounds the byte from above, and every captured
/// frame is an activation. A second hwan verb, if one exists, has never been
/// seen.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct HwanActionRequest {
    pub action: u8,
}

/// Activate berserk. `[V capture, peer original client]`: the only value in
/// all eleven captured 0x70A7 frames, two of them from the original client itself.
pub const HWAN_ACTION_BERSERK: u8 = 1;

impl HwanActionRequest {
    pub fn berserk() -> Self {
        HwanActionRequest {
            action: HWAN_ACTION_BERSERK,
        }
    }
}

/// 0xB0A7 — the server's answer to 0x70A7.
///
/// The handler [V original handler] reads one byte, and **only when it
/// is not `1`** reads a `u16` and hands it to the message box
/// as its code. So the error code is conditional, not a
/// fixed trailer: a success body is a single byte.
///
/// The conditional shape is confirmed by traffic: six captured frames across
/// three dump trees, every one of them the three bytes `02 03 00` — `result =
/// 2`, so the `u16` follows, and it is `3`.
///
/// Two things that measurement does **not** settle. The answers all come from
/// **skrillax**, our test server, not from a vSRO one, so `3` is its refusal
/// code. The original's are 1 for fewer than five points, 3 in berserk, 4 while
/// untouchable and 5 while transformed `[F OpenVSRO, e404152d5]`. And no
/// captured `0xB0A7` carries `result = 1`: the original tells a success only by
/// what changes `[F OpenVSRO, e404152d5]`, so that arm — a one-byte body — is
/// still only the handler's reading. Unlike the action codes in
/// [`ObjectActionUpdate`]'s note (`0x3006`, `0x4004`: string ids), these are
/// small ordinals.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct HwanActionResponse {
    pub result: u8,
    #[sro_packet(when = "result != 1")]
    pub error_code: Option<u16>,
}

impl HwanActionResponse {
    pub fn is_success(&self) -> bool {
        self.result == 1
    }
}

/// 0x30DF — server → client HWANLEVEL: an entity's hwan level changed.
///
/// The handler [V original handler] reads a `u32` and a `u8`, then resolves
/// the `u32` through the object registry
/// before applying the byte — so the `u32` is a unique id and the `u8` is the
/// level.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct HwanLevelUpdate {
    pub unique_id: u32,
    pub level: u8,
}

/// Whether a body-state value renders the entity invisible (GM invisible,
/// player invisible, or stealth).
pub fn body_state_is_invisible(body_state: u8) -> bool {
    matches!(
        body_state,
        BODY_STATE_GM_INVISIBLE | BODY_STATE_INVISIBLE | BODY_STATE_STEALTH
    )
}

/// 0x30BF — server → client entity state change. Verified against live vSRO
/// 1.188 captures: `kind` 0 = life state (1 alive, **2 dead — arrives when a
/// monster dies, before its despawn**), `kind` 1 = motion state (2 walk,
/// 3 run — monsters toggling their wander gait). `kind` 4 = body state
/// (invisibility/invincibility/stealth), which the GM `/invisible` toggle
/// produces for the acting entity.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityStateUpdate {
    pub unique_id: u32,
    pub kind: u8,
    pub value: u8,
    /// Body state 1 only: one byte more `[V original handler]`, 1 if a member
    /// of its party is near and in berserk as well and both have a hwan level
    /// `[F OpenVSRO, e404152d5]`.
    #[sro_packet(when = "kind == STATE_KIND_BODY && value == 1")]
    pub unk_u8_00: Option<u8>,
}

impl EntityStateUpdate {
    /// The entity just died (life state → dead).
    pub fn is_death(&self) -> bool {
        self.kind == STATE_KIND_LIFE && self.value == LIFE_STATE_DEAD
    }

    /// It is in berserk united with a member of its party ([`Self::unk_u8_00`]).
    pub fn is_united(&self) -> bool {
        self.unk_u8_00 == Some(1)
    }

    /// The entity just revived (life state → alive) — the local player's
    /// respawn/get-up signal (#143). SPEC-derived: a live capture must confirm
    /// the server sends this to the reviving player itself.
    pub fn is_revive(&self) -> bool {
        self.kind == STATE_KIND_LIFE && self.value == LIFE_STATE_ALIVE
    }

    /// `Some(is_invisible)` when this is a body-state update, else `None`.
    pub fn body_invisibility(&self) -> Option<bool> {
        (self.kind == STATE_KIND_BODY).then(|| body_state_is_invisible(self.value))
    }

    /// The raw body-state value when this is a body-state update, else `None`.
    ///
    /// [`Self::body_invisibility`] collapses the value to a yes/no, which is
    /// all your own body needs. Drawing *another* character needs the value
    /// itself, because GM invisibility and stealth are shown differently.
    pub fn body_state_value(&self) -> Option<u8> {
        (self.kind == STATE_KIND_BODY).then_some(self.value)
    }

    /// `Some(is_walking)` when this is a motion-state update naming a gait,
    /// else `None`. Only the two observed gaits answer: an unknown motion
    /// value must not be guessed into "running" and silently pick an
    /// animation.
    pub fn motion_walking(&self) -> Option<bool> {
        if self.kind != STATE_KIND_MOTION {
            return None;
        }
        match self.value {
            MOTION_STATE_WALK => Some(true),
            MOTION_STATE_RUN => Some(false),
            _ => None,
        }
    }

    /// Whether the character sits from now on, `None` if the update leaves that
    /// open. Another gait does not get up who sits [F OpenVSRO, e404152d5].
    pub fn motion_sits(&self) -> Option<bool> {
        match (self.kind, self.value) {
            (STATE_KIND_MOTION, MOTION_STATE_SIT) => Some(true),
            (STATE_KIND_MOTION, MOTION_STATE_STAND) => Some(false),
            _ => None,
        }
    }
}

/// 0x3053 — client → server CLIENT_CHARACTER_AUTORESURRECTION: the death
/// window's resurrect request. Carries a single option byte selecting the
/// resurrect mode. The old empty-body model was flagged SPEC-derived pending a
/// selector check; the xBot 1.188 source settles it — `ResurrectAtPresentPoint`
/// writes exactly `WriteByte(2)` (vSRO xBot `PacketBuilder.cs:498-503`), so the
/// body is one option byte, not empty.
///
/// Two option values are now sourced:
///
/// - `2` [V] present resurrection point — xBot `PacketBuilder.cs:498-503`. The
///   server takes it only up to a level ([`Self::PRESENT_POINT_UP_TO`]) and after a
///   death in free battle; else it does not answer.
/// - `1` [U] return to the designated resurrection point (town) — the vSRO
///   clientless bot "Vsro Multi Tool" answers the post-death `0x30D2` push with
///   `new Packet(0x3053); WriteUInt8(1)` under the comment *"ress pvp or back
///   to town if dead"* (`tools/Vsro Multi Tool/Clientless_login/Agent.cs:135-141`).
///   Single source, behavioural rather than symbolic, hence [U] — but it
///   is the only always-available option, and it is what the present-point value
///   is not: `packet_dump/c2s/0x3053.log` shows five `02` sends on 2026-08-15
///   at 10:50:00–10:50:11 that the live server answered with *nothing*.
///
/// The "wait for other player's help" case sends no packet at all (it is the
/// server's default: stay dead), so it has no option byte.
///
/// Direction caveat: 0x3053 sits in the 0x3xxx range this repo otherwise treats
/// as S→C, but death/resurrect is the documented C→S exception (two independent
/// sources agree).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, Default, PartialEq)]
pub struct GetUpRequest {
    pub option: u8,
}

impl GetUpRequest {
    /// Return to the designated resurrection point / town (value `1`).
    pub const RETURN_TO_TOWN: u8 = 1;

    /// Free resurrect at the present resurrection point (xBot value `2`).
    pub const PRESENT_POINT: u8 = 2;

    /// The highest level a character may ever have reached to be raised at the
    /// present point [F OpenVSRO, e404152d5].
    pub const PRESENT_POINT_UP_TO: u8 = 10;

    /// Resurrect at the designated resurrection point (the town return): the
    /// option a dead character always has, whatever its level.
    pub fn return_to_town() -> Self {
        Self {
            option: Self::RETURN_TO_TOWN,
        }
    }

    /// The evidence-confirmed free resurrect (present resurrection point).
    pub fn present_point() -> Self {
        Self {
            option: Self::PRESENT_POINT,
        }
    }
}

/// 0x3054 — server → client: the entity leveled up (play the level-up
/// effect on it). Verified against a live capture: bare unique id.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct EntityLevelUp {
    pub unique_id: u32,
}

/// 0x3011 — server → client: the local character died (drives the death
/// window / respawn UI). One byte, witnessed twice over: the original reads
/// exactly one byte and stops, and all three `packet_dump/0x3011.log` samples
/// are a single `04`.
///
/// The byte is the kind of the death: 1 at one's job, 2 in free battle, 3 by a
/// character, 4 by a monster, 5 by a hostile guild, 6 in a fortress war
/// [F OpenVSRO, e404152d5]; only `0x04` is captured.
/// It is **not** the `LifeState` discriminator carried by spawn/state-update
/// — do not conflate the two.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct CharacterDied {
    pub death_cause: u8,
}

impl CharacterDied {
    /// By nobody who is still there.
    pub const NOBODY: u8 = 0;
    /// By a foe of its job, a robber too.
    pub const JOB: u8 = 1;
    /// In a fight of capes, in an arena or in a flag world.
    pub const FREE_BATTLE: u8 = 2;
    /// By another character that was no enemy of its.
    pub const CHARACTER: u8 = 3;
    pub const MONSTER: u8 = 4;
    /// By a member of a guild that is at war with its own.
    pub const GUILD_WAR: u8 = 5;
    /// In a fortress while there is war for it, by whomever.
    pub const FORTRESS_WAR: u8 = 6;
}

/// 0x30D2 — server → client: the local character's state board, 32 slots.
/// The original reads a u32 mask, then for each set bit, lowest first, the
/// slot's u32, u16 and u16 [V original handler]. The vSRO server sent it
/// empty, `00000000`, 0.02 s before its one captured teleport and 0.05 to
/// 0.22 s after each of 7 deaths: 11 of 11 frames empty
/// [V capture, peer vSRO]. A slot is an abnormal state the character has, at the
/// bit of its mask in 0x3057 [F OpenVSRO, e404152d5].
#[derive(Message, Clone, Debug, Default, PartialEq)]
pub struct StateBoard {
    /// The filled slots, in slot order.
    pub slots: Vec<StateSlot>,
}

/// A filled slot of the [`StateBoard`]: its index (0 to 31), how long the state lasts
/// and how much of that is over, in tenths of a second, and its strength
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateSlot {
    pub index: u8,
    pub lasts: u32,
    pub elapsed: u16,
    pub strength: u16,
}

impl TryFrom<Bytes> for StateBoard {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let mask = r.u32()?;
        let mut slots = Vec::new();
        for index in (0..32u8).filter(|i| mask & (1 << i) != 0) {
            let slot = StateSlot {
                index,
                lasts: r.u32()?,
                elapsed: r.u16()?,
                strength: r.u16()?,
            };
            slots.push(slot);
        }
        Ok(StateBoard { slots })
    }
}

impl From<StateBoard> for Bytes {
    fn from(p: StateBoard) -> Self {
        let mut slots = p.slots;
        slots.sort_by_key(|slot| slot.index);
        let mask = slots.iter().fold(0u32, |mask, slot| mask | 1 << slot.index);
        let mut buf = BytesMut::new();
        buf.put_u32_le(mask);
        for slot in slots {
            buf.put_u32_le(slot.lasts);
            buf.put_u16_le(slot.elapsed);
            buf.put_u16_le(slot.strength);
        }
        buf.freeze()
    }
}

/// 0x304D — server → client: a dropped item's owner-lock has expired, so
/// anyone may pick it up now. Body is the drop entity's unique id.
///
/// The original client lets a grab pet go for it again `[F OpenVSRO, e404152d5]`.
/// All 2130 captured frames are these four bytes, and 2129 of them name an item
/// that fell 29.85 to 30.14 s before [V capture, peer vSRO].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct DropUnlocked {
    pub unique_id: u32,
}

/// 0x3056 — server → client experience delta: a gain from a kill, or the
/// negative EXP penalty charged on death (see [`Self::experience`]). The
/// original reads `u32 i64 u64 u8:flags`, then a u32 when the low nibble of
/// the flags is 1 and two when the high nibble is 1, and last the free stat
/// points as a u16 when the gain takes the character past a level by the
/// client's own leveldata [V original handler]. That last condition is the
/// client's, so a frame shows it only by its length: the u16 is read when
/// exactly two bytes are left. The vSRO server sends 21 bytes, or 23 on a
/// level-up, with flags 0 in all 147 captured frames [V capture, peer vSRO].
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ReceiveExperience {
    /// Unique id of the entity that provided the experience.
    pub exp_origin: u32,
    /// Experience delta — **signed**: a kill grants a positive value, death
    /// charges the EXP penalty as a negative one (`packet_dump/0x3056.log`
    /// carries `5df3ffffffffffff` = −3235 on both captured deaths, with
    /// `exp_origin` set to the dying player's own uid).
    pub experience: i64,
    /// Skill-experience points gained (400 sp-exp = 1 SP).
    pub sp_exp: u64,
    /// Which of the two optional parts follow: low nibble 1 for
    /// [`Self::cumulated`], high nibble 1 for [`Self::accumulated`].
    pub flags: u8,
    pub cumulated: Option<u32>,
    /// A character id and a size.
    pub accumulated: Option<(u32, u32)>,
    /// The character's free stat points, present only when this gain caused
    /// a level-up — not the new level, as skrillax names it; the captured
    /// values are 3×(level−1). The client applies it to the stat-point wallet
    /// (`character_info::model::on_experience_stat_points`), since the
    /// reference vSRO never sends a 0x304E `StatPoints` refresh.
    pub stat_points: Option<u16>,
}

impl TryFrom<Bytes> for ReceiveExperience {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let exp_origin = r.u32()?;
        let experience = r.i64()?;
        let sp_exp = r.u64()?;
        let flags = r.u8()?;
        let cumulated = ((flags & 0x0F) == 1).then(|| r.u32()).transpose()?;
        let accumulated = if (flags & 0xF0) == 0x10 {
            Some((r.u32()?, r.u32()?))
        } else {
            None
        };
        let stat_points = match value.len() - r.pos {
            0 => None,
            2 => Some(r.u16()?),
            _ => {
                return Err(SerializationError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "0x3056: neither nothing nor the u16 of stat points left",
                )));
            }
        };
        Ok(ReceiveExperience {
            exp_origin,
            experience,
            sp_exp,
            flags,
            cumulated,
            accumulated,
            stat_points,
        })
    }
}

impl From<ReceiveExperience> for Bytes {
    fn from(p: ReceiveExperience) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u32_le(p.exp_origin);
        buf.put_i64_le(p.experience);
        buf.put_u64_le(p.sp_exp);
        buf.put_u8(p.flags);
        if let Some(cumulated) = p.cumulated {
            buf.put_u32_le(cumulated);
        }
        if let Some((character, size)) = p.accumulated {
            buf.put_u32_le(character);
            buf.put_u32_le(size);
        }
        if let Some(points) = p.stat_points {
            buf.put_u16_le(points);
        }
        buf.freeze()
    }
}

// --- Invite / petition popup (0x3080) --------------------------------------

/// `SRTypes.PlayerPetition` — which invite the 0x3080 popup is for.
pub const PETITION_EXCHANGE: u8 = 1;
pub const PETITION_PARTY_CREATION: u8 = 2;
pub const PETITION_PARTY_INVITATION: u8 = 3;
pub const PETITION_RESURRECTION: u8 = 4;
pub const PETITION_GUILD: u8 = 5;
pub const PETITION_UNION: u8 = 6;
/// Into the world that the quest of a party has for itself [F OpenVSRO, e404152d5].
pub const PETITION_INSTANCE: u8 = 7;
/// As 4, but who says yes stands up in the form of a beast [F OpenVSRO, e404152d5].
pub const PETITION_REBIRTH: u8 = 8;
pub const PETITION_ACADEMY: u8 = 9;
/// [F OpenVSRO, e404152d5]
pub const PETITION_GUILD_WAR: u8 = 10;

/// `SRParty.Setup` flags carried by the two party petitions.
pub const PARTY_SETUP_EXP_SHARED: u8 = 1;
pub const PARTY_SETUP_ITEM_SHARED: u8 = 2;
pub const PARTY_SETUP_ANYONE_CAN_INVITE: u8 = 4;

/// 0x3080 — server → client (`SERVER_PLAYER_PETITION_REQUEST`): the popup on
/// the invitee. One opcode serves the party, exchange, guild, academy and
/// resurrection invites, keyed by the leading type byte. The answer goes back
/// on the same opcode with a body of its own, [`InviteResponse`].
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InvitePetition {
    /// One of the `PETITION_*` constants.
    pub petition: u8,
    /// UNKNOWN whether this is a spawn id or a petition token
    /// — it is echoed by nothing, so the server
    /// correlates the answer by session either way.
    pub unique_id: u32,
    /// Party petitions only (`PARTY_CREATION`/`PARTY_INVITATION`): the
    /// `PARTY_SETUP_*` flags. Capacity is 8 when `EXP_SHARED` is set, else 4.
    pub setup: Option<u8>,
    /// Academy petitions only: a string `[V original handler]`; what it names
    /// is [U].
    pub academy_text: Option<String>,
    /// Guild war petitions only: the guild that declares the war, and its terms
    /// [F OpenVSRO, e404152d5].
    pub war: Option<GuildWarStartRequest>,
    /// Instance petitions only.
    pub instance: Option<InstanceOrder>,
}

/// What an [`InvitePetition`] into an instance adds: the order with which the original's
/// server had the world opened, whole. The original's client reads it and uses nothing of it
/// [F OpenVSRO, e404152d5].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceOrder {
    /// The character id of who goes there first.
    pub leader: u32,
    /// Who else may go there: 6 for the `members`, and what is meant by another kind.
    pub kind: u8,
    pub subject: u32,
    /// 2 if they are asked.
    pub entry: u8,
    /// UNKNOWN, 1 for the quest of a party.
    pub unk_u8_0d: u8,
    /// How many milliseconds the world is open, and how many after everybody left it.
    pub open: u32,
    pub empty: u32,
    /// The character ids of who may go there, the leader among them.
    pub members: Vec<u32>,
}

impl InstanceOrder {
    fn read(r: &mut Reader) -> Result<Self, SerializationError> {
        Ok(Self {
            leader: r.u32()?,
            kind: r.u8()?,
            subject: r.u32()?,
            entry: r.u8()?,
            unk_u8_0d: r.u8()?,
            open: r.u32()?,
            empty: r.u32()?,
            members: (0..r.u16()?).map(|_| r.u32()).collect::<Result<_, _>>()?,
        })
    }

    fn write(&self, buf: &mut BytesMut) {
        buf.put_u32_le(self.leader);
        buf.put_u8(self.kind);
        buf.put_u32_le(self.subject);
        buf.put_u8(self.entry);
        buf.put_u8(self.unk_u8_0d);
        buf.put_u32_le(self.open);
        buf.put_u32_le(self.empty);
        buf.put_u16_le(self.members.len() as u16);
        for member in &self.members {
            buf.put_u32_le(*member);
        }
    }
}

impl InvitePetition {
    /// What every kind says. A party, an academy, a war and an instance say more.
    pub fn new(petition: u8, unique_id: u32) -> Self {
        Self {
            petition,
            unique_id,
            setup: None,
            academy_text: None,
            war: None,
            instance: None,
        }
    }

    pub fn is_party(&self) -> bool {
        matches!(
            self.petition,
            PETITION_PARTY_CREATION | PETITION_PARTY_INVITATION
        )
    }
}

/// The party error a party petition is declined with: when the player's
/// options refuse it, the original answers a creation invite (type 2) with
/// `02 0C 2C` and a join invite (type 3) with `02 17 2C` [V original handler];
/// its error table names the two codes CREATE_PARTY_REFUSED and
/// JOIN_PARTY_REFUSED. That the box's own decline sends the same is [U]: which
/// builder the box calls is not read.
pub const PARTY_CREATION_REFUSED: u16 = 0x2C0C;
/// See [`PARTY_CREATION_REFUSED`].
pub const PARTY_JOIN_REFUSED: u16 = 0x2C17;

/// 0x3080 — client → server (`CLIENT_PLAYER_INVITATION_RESPONSE`): the
/// invitee's answer to an [`InvitePetition`], as the original's server reads it
/// [F OpenVSRO, 3fd41c714]: a result byte, then after a 1 the answer byte, kept
/// raw, and after any other a code. What the answer byte means is the
/// question's. The wire carries no echoed id or type — the server correlates
/// by session.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteResponse {
    /// `01` and the answer byte.
    Answer(u8),
    /// Any other result byte and a code.
    Refusal { result: u8, code: u16 },
}

impl InviteResponse {
    /// The client's yes, `01 01`.
    pub const ACCEPT: Self = Self::Answer(1);
    /// The client's no where the invitation is not a party's, `01 00`.
    pub const DECLINE: Self = Self::Answer(0);

    /// The client's no to a party: `02` and a party error code,
    /// [`PARTY_CREATION_REFUSED`] or [`PARTY_JOIN_REFUSED`].
    pub const fn decline_party(code: u16) -> Self {
        Self::Refusal { result: 2, code }
    }
}

impl TryFrom<Bytes> for InvitePetition {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        let petition = r.u8()?;
        let unique_id = r.u32()?;
        let mut invite = InvitePetition::new(petition, unique_id);
        // the setup byte is party-only; tolerate its absence rather than fail
        if invite.is_party() {
            invite.setup = r.u8().ok();
        }
        if petition == PETITION_ACADEMY {
            let len = r.u16()? as usize;
            invite.academy_text = Some(String::from_utf8_lossy(r.take(len)?).into_owned());
        }
        if petition == PETITION_GUILD_WAR {
            invite.war = Some(GuildWarStartRequest::read_from(&mut &value[r.pos..])?);
        }
        if petition == PETITION_INSTANCE {
            invite.instance = Some(InstanceOrder::read(&mut r)?);
        }
        Ok(invite)
    }
}

impl From<InvitePetition> for Bytes {
    fn from(p: InvitePetition) -> Self {
        let mut buf = BytesMut::new();
        buf.put_u8(p.petition);
        buf.put_u32_le(p.unique_id);
        if let Some(setup) = p.setup {
            buf.put_u8(setup);
        }
        if let Some(text) = p.academy_text {
            buf.put_u16_le(text.len() as u16);
            buf.extend_from_slice(text.as_bytes());
        }
        if let Some(war) = p.war {
            war.serialize_to(&mut buf);
        }
        if let Some(order) = p.instance {
            order.write(&mut buf);
        }
        buf.freeze()
    }
}

impl TryFrom<Bytes> for InviteResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        let mut r = Reader::new(&value);
        Ok(match r.u8()? {
            1 => InviteResponse::Answer(r.u8()?),
            result => InviteResponse::Refusal {
                result,
                code: r.u16()?,
            },
        })
    }
}

impl From<InviteResponse> for Bytes {
    fn from(p: InviteResponse) -> Self {
        let mut buf = BytesMut::new();
        match p {
            InviteResponse::Answer(answer) => buf.extend_from_slice(&[0x01, answer]),
            InviteResponse::Refusal { result, code } => {
                buf.put_u8(result);
                buf.put_u16_le(code);
            }
        }
        buf.freeze()
    }
}

/// 0x7081 — ask to exchange with an entity; the server answers the target with
/// a 0x3080 petition. The party (0x7062), guild (0x70F3) and academy (0x7472)
/// funnels carry the same single-`u32` body.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ExchangeInviteRequest {
    pub unique_id: u32,
}

/// 0x7062 — invite an entity to the party.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PartyInviteRequest {
    pub unique_id: u32,
}

/// 0x70F3 — invite an entity to the guild.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct GuildInviteRequest {
    pub unique_id: u32,
}

/// 0x7472 — invite an entity to the academy.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct AcademyInviteRequest {
    pub unique_id: u32,
}

/// 0xB081 — the inviter's answer to [`ExchangeInviteRequest`].
///
/// `01 <u32 uid>` means the target accepted and the trade is open: a vSRO
/// server tells the inviter this way and never with 0x3085, which only the
/// target gets — five accepted trades, 2026-08-19 to 2026-09-18, each with the
/// inviter's `0xB081 01 <target>` and the target's `0x3085 <inviter>` within
/// 4 ms `[V capture, peer vSRO]`. Before the answer the inviter hears nothing.
///
/// The tail is **selected by the result byte**, which is why this is not a
/// plain derive: `result == 1` carries the uid, `2` a `u16` error code, and
/// any other result nothing `[V original handler]`. Reading both as one fixed
/// 5-byte body made every *refused* invite fail to decode — a 3-byte body is
/// short, not malformed.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum ExchangeInviteResponse {
    /// The target accepted; the trade window opens on this, not on 0x3085.
    Accepted { unique_id: u32 },
    /// The server refused. The code is carried verbatim: no source names its
    /// value space, so interpreting it here would be an invented table.
    Refused { error: u16 },
    /// Any other result, which carries nothing more.
    Other(u8),
}

impl TryFrom<Bytes> for ExchangeInviteResponse {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, SerializationError> {
        let short = || {
            SerializationError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "0xB081 body too short",
            ))
        };
        match *value.first().ok_or_else(short)? {
            EXCHANGE_INVITE_RAISED => {
                let uid = value.get(1..5).ok_or_else(short)?;
                Ok(ExchangeInviteResponse::Accepted {
                    unique_id: u32::from_le_bytes(uid.try_into().unwrap()),
                })
            }
            EXCHANGE_INVITE_REFUSED => {
                let code = value.get(1..3).ok_or_else(short)?;
                Ok(ExchangeInviteResponse::Refused {
                    error: u16::from_le_bytes(code.try_into().unwrap()),
                })
            }
            other => Ok(ExchangeInviteResponse::Other(other)),
        }
    }
}

impl From<ExchangeInviteResponse> for Bytes {
    fn from(p: ExchangeInviteResponse) -> Self {
        let mut buf = bytes::BytesMut::new();
        match p {
            ExchangeInviteResponse::Accepted { unique_id } => {
                bytes::BufMut::put_u8(&mut buf, EXCHANGE_INVITE_RAISED);
                bytes::BufMut::put_u32_le(&mut buf, unique_id);
            }
            ExchangeInviteResponse::Refused { error } => {
                bytes::BufMut::put_u8(&mut buf, EXCHANGE_INVITE_REFUSED);
                bytes::BufMut::put_u16_le(&mut buf, error);
            }
            ExchangeInviteResponse::Other(result) => bytes::BufMut::put_u8(&mut buf, result),
        }
        buf.freeze()
    }
}

/// `result` values of [`ExchangeInviteResponse`]: 1 carries the target's uid,
/// 2 an error code.
pub const EXCHANGE_INVITE_RAISED: u8 = 1;
pub const EXCHANGE_INVITE_REFUSED: u8 = 2;

// --- Logout (0x7005/0xB005/0x7006/0xB006/0x300A) ---------------------------

/// Logout mode sent in [`LogoutRequest`].
pub const LOGOUT_MODE_EXIT: u8 = 1;
pub const LOGOUT_MODE_RESTART: u8 = 2;
/// Logout error codes (in [`LogoutResponse::error`]).
pub const LOGOUT_ERROR_IN_BATTLE: u16 = 0x801;
pub const LOGOUT_ERROR_IN_TELEPORT: u16 = 0x802;

/// 0x7005 — client → server: begin logout. `mode` is [`LOGOUT_MODE_EXIT`] or
/// [`LOGOUT_MODE_RESTART`].
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct LogoutRequest {
    pub mode: u8,
}

/// 0xB005 — server → client: logout accepted (result 1, with a countdown and
/// the echoed mode) or rejected (result 2, with an error code).
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct LogoutResponse {
    pub result: u8,
    #[sro_packet(when = "result == 1")]
    pub countdown: Option<u8>,
    #[sro_packet(when = "result == 1")]
    pub mode: Option<u8>,
    #[sro_packet(when = "result == 2")]
    pub error: Option<u16>,
}

/// 0x7006 — client → server: cancel a pending logout. Empty body.
#[derive(Message, Clone, Debug, Default)]
pub struct LogoutCancelRequest;

/// 0xB006 — server → client: result of a cancel request.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct LogoutCancelResponse {
    pub result: u8,
    #[sro_packet(when = "result == 2")]
    pub error: Option<u16>,
}

/// 0x300A — server → client: the logout countdown elapsed; perform the
/// exit/restart now. Empty body.
#[derive(Message, Clone, Debug, Default)]
pub struct LogoutSuccess;

empty_packet!(LogoutCancelRequest);
empty_packet!(LogoutSuccess);

// --- Group entity spawn/despawn (0x3017 begin / 0x3019 data / 0x3018 end) ----
//
// After the self-spawn stream, the agent server streams every *other* nearby
// entity (remote players, NPCs, monsters, item drops) as a batch: a
// `GroupEntitySpawnBegin` marker (spawn vs despawn + entity count), one or more
// `GroupEntitySpawnData` packets that together carry all `count` records, then a
// `GroupEntitySpawnEnd` marker. (0x3018 is the empty end and 0x3019 the data —
// verified against a live capture.) The per-record layout is version- and
// itemdata-dependent (a player's equipment list writes an extra byte only for
// equipment items), the same reason `CharacterDataBody` is a raw passthrough, so
// the data packet is carried unparsed and decoded in the client where itemdata
// lives (see `packets/src/agent/entity_spawn.rs`).

/// [`GroupEntitySpawnBegin::kind`]: this batch adds entities.
pub const GROUP_SPAWN: u8 = 1;
/// [`GroupEntitySpawnBegin::kind`]: this batch removes entities.
pub const GROUP_DESPAWN: u8 = 2;

/// 0x3017 — start of a group spawn/despawn batch. `kind` is [`GROUP_SPAWN`] or
/// [`GROUP_DESPAWN`]; `count` is the number of records in the following
/// [`GroupEntitySpawnData`]. (Some servers append trailing "unknown" fields;
/// they are ignored on decode.)
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct GroupEntitySpawnBegin {
    pub kind: u8,
    pub count: u16,
}

/// 0x3019 — one part of a group's payload [V original handler]: the parts,
/// joined, are its `count` records (per [`GroupEntitySpawnBegin`]), and a record
/// may straddle two parts. For a spawn each record is a full entity; for a
/// despawn each record is a bare `u32` unique id. Carried unparsed; the client
/// decodes it with itemdata (see `packets/src/agent/entity_spawn.rs`).
#[derive(Message, Clone, Debug)]
pub struct GroupEntitySpawnData {
    pub raw: Bytes,
}

/// 0x3018 — end of a group spawn/despawn batch. Empty body.
#[derive(Message, Clone, Debug, Default)]
pub struct GroupEntitySpawnEnd;

/// 0x3015 — a single entity entering view outside a group batch (monster
/// respawn, a player walking into range). The body is exactly one
/// [`GroupEntitySpawnData`] spawn record (ref id + type-dependent data), so it
/// is carried unparsed for the same reason: decoding needs the client's
/// itemdata tables.
#[derive(Message, Clone, Debug)]
pub struct SingleEntitySpawn {
    pub raw: Bytes,
}

/// 0x3016 — a single entity leaving view.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct SingleEntityDespawn {
    pub unique_id: u32,
}

impl TryFrom<Bytes> for SingleEntitySpawn {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        Ok(SingleEntitySpawn { raw: value })
    }
}

impl From<SingleEntitySpawn> for Bytes {
    fn from(value: SingleEntitySpawn) -> Self {
        value.raw
    }
}

impl TryFrom<Bytes> for GroupEntitySpawnData {
    type Error = SerializationError;
    fn try_from(value: Bytes) -> Result<Self, Self::Error> {
        Ok(GroupEntitySpawnData { raw: value })
    }
}

impl From<GroupEntitySpawnData> for Bytes {
    fn from(value: GroupEntitySpawnData) -> Self {
        value.raw
    }
}

empty_packet!(GroupEntitySpawnEnd);

#[cfg(test)]
mod test {
    use super::*;
    use crate::agent::barena::{ArenaGame, ArenaKind};

    /// 0xB046 in the original's shapes: a success echoes the option, and only
    /// option 0x0C carries a byte more; a refusal is a u16; any other result
    /// is the byte alone. Each frame reads to its end and writes back as read.
    #[test]
    fn a_talk_answer_reads_as_the_original_reads_it() {
        for (body, want) in [
            (
                &[0x01, 0x01][..],
                TalkResponse::Success {
                    talk_id: 1,
                    extra: None,
                },
            ),
            (
                &[0x01, 0x0C, 0x00][..],
                TalkResponse::Success {
                    talk_id: 0x0C,
                    extra: Some(0),
                },
            ),
            (&[0x02, 0x00, 0x05][..], TalkResponse::Failure(0x0500)),
            (&[0x03][..], TalkResponse::Other(3)),
        ] {
            let read = TalkResponse::try_from(Bytes::copy_from_slice(body)).unwrap();
            assert_eq!(read, want, "{body:02x?}");
            let back: Bytes = read.into();
            assert_eq!(back.as_ref(), body);
        }
        // option 0x0C without its byte is short, as the original would read past it
        assert!(TalkResponse::try_from(Bytes::from_static(&[0x01, 0x0C])).is_err());
    }

    #[test]
    fn celestial_position_roundtrips() {
        let packet = CelestialPosition {
            unique_id: 0x0A0B0C0D,
            day: 15,
            hour: 13,
            minute: 42,
        };
        let bytes: Bytes = packet.clone().into();
        // u32 LE + u16 LE + u8 + u8
        assert_eq!(&bytes[..], &[0x0D, 0x0C, 0x0B, 0x0A, 0x0F, 0x00, 13, 42]);
        let decoded: CelestialPosition = bytes.try_into().unwrap();
        assert_eq!(decoded.unique_id, packet.unique_id);
        assert_eq!(decoded.day, 15);
        assert_eq!(decoded.hour, 13);
        assert_eq!(decoded.minute, 42);
    }

    /// #213: `0x34BE` was captured six times and never decoded. It is the
    /// real-world server clock packed into one `u32`, per the handler
    /// [V original handler]. Fixture = every line of
    /// `packet_dump/0x34be.log` (2026-08-10), which is what proves the layout:
    /// the decoded minute/second track the dump's own timestamps exactly, ten
    /// minutes apart, across an hour rollover.
    #[test]
    fn server_time_decodes_the_captured_clock_pushes() {
        let captured: [(&[u8; 4], (u16, u8, u8, u8, u8, u8)); 6] = [
            (b"\x1a\xaa\xd5\x59", (2026, 8, 10, 11, 29, 22)),
            (b"\x1a\xaa\x75\x5a", (2026, 8, 10, 11, 39, 22)),
            (b"\x1a\xaa\x15\x5b", (2026, 8, 10, 11, 49, 22)),
            (b"\x1a\xaa\xb5\x5b", (2026, 8, 10, 11, 59, 22)),
            (b"\x1a\x2a\x96\x58", (2026, 8, 10, 12, 9, 22)),
            (b"\x1a\x2a\x36\x59", (2026, 8, 10, 12, 19, 22)),
        ];

        for (wire, (year, month, day, hour, minute, second)) in captured {
            let bytes = Bytes::copy_from_slice(wire);
            let decoded: ServerTime = bytes.clone().try_into().unwrap();
            assert_eq!(
                (
                    decoded.year(),
                    decoded.month(),
                    decoded.day(),
                    decoded.hour(),
                    decoded.minute(),
                    decoded.second()
                ),
                (year, month, day, hour, minute, second),
                "sample {wire:02x?}"
            );
            let back: Bytes = decoded.into();
            assert_eq!(back, bytes, "round-trip {wire:02x?}");
        }
    }

    #[test]
    fn select_entity_response_roundtrips_and_reads_mob_hp() {
        // go-sro mob shape: result=1, unique id, then u8(1) u32(hp) u8 u8.
        let wire = Bytes::from_static(&[1, 0x39, 0x30, 0, 0, 1, 0xA0, 0x0F, 0, 0, 1, 5]);
        let decoded: SelectEntityResponse = wire.clone().try_into().unwrap();
        assert_eq!(decoded.result, 1);
        assert_eq!(decoded.unique_id, 12345);
        assert_eq!(decoded.monster_hp(), Some(4000));
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // go-sro sends hp=0 (stub) — must read as "unknown", not "dead".
        let stub = Bytes::from_static(&[1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 1, 5]);
        let decoded: SelectEntityResponse = stub.try_into().unwrap();
        assert_eq!(decoded.monster_hp(), None);

        // failure shape: result=0 + error byte, no unique id.
        let fail = Bytes::from_static(&[0, 0]);
        let decoded: SelectEntityResponse = fail.try_into().unwrap();
        assert_eq!(decoded.result, 0);
        assert_eq!(decoded.unique_id, 0);
        assert_eq!(decoded.monster_hp(), None);
    }

    /// Witness: the answer of a vSRO server to a click on a merchant
    /// (`0xb045.log`, 2026-08-11), which offers trade and talk.
    #[test]
    fn a_selected_npc_says_what_it_offers() {
        let wire = Bytes::from_static(&[1, 0xF3, 0, 0, 0, 0, 2, 1, 2, 0, 0, 0]);
        let npc: SelectEntityResponse = wire.try_into().unwrap();
        assert_eq!(npc.talk_options(), [1, 2]);
        assert_eq!(npc.safe_trades(), None);

        let monster = Bytes::from_static(&[1, 0x39, 0x30, 0, 0, 1, 0xA0, 0x0F, 0, 0, 1, 5]);
        let monster: SelectEntityResponse = monster.try_into().unwrap();
        assert!(monster.talk_options().is_empty());
        assert_eq!(monster.safe_trades(), None);

        // and to one on the gate of Jangan
        let gate = Bytes::from_static(&[1, 0x0C, 0, 0, 0, 2, 7, 8, 0, 0]);
        let gate: SelectEntityResponse = gate.try_into().unwrap();
        assert_eq!(gate.gate_services(0), [7, 8]);
        assert!(gate.talk_options().is_empty());

        for of_town in [&[][..], &[0, 0]] {
            let tail = [&[0, 2, 1, 12, 0][..], of_town, &[0, 8, 3]].concat();
            let to_trader = SelectEntityResponse {
                result: 1,
                unique_id: 7,
                tail: tail.into(),
            };
            assert_eq!(to_trader.safe_trades(), Some((3, 8)));
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_selected_winch_says_how_its_gate_is() {
        let answer = |tail: &'static [u8]| SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: Bytes::from_static(tail),
        };
        let winch = answer(&[0, 1, 0x1F, 2, 0, 0]);
        assert_eq!(winch.talk_options(), [SelectEntityResponse::WINCH]);
        assert_eq!(winch.gate_state(), Some(2));
        assert_eq!(answer(&[0, 1, 0x18, 0, 0, 0]).gate_state(), None);
        assert_eq!(answer(&[0, 1, 0x1F, 2]).gate_state(), None);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn the_manager_of_the_arena_says_what_one_can_register_for() {
        let answer = |tail: &'static [u8]| SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: Bytes::from_static(tail),
        };
        let kind = ArenaKind::Guild;
        let games = ArenaGame::Score.bit() | ArenaGame::Flag.bit();
        let offers = [
            (
                &[0, 1, 0x21, 0, 0x62, 0][..],
                ArenaOffer::Open { kind, games },
            ),
            (&[0, 1, 0x21, 0, 4, 0], ArenaOffer::None),
            (&[0, 1, 0x21, 0, 0, 0x80], ArenaOffer::Registered),
        ];
        for (tail, offer) in offers {
            let answer = answer(tail);
            assert_eq!(answer.arena(), Some(offer));
            assert_eq!(answer.npc_tax_percent(), None);
            assert_eq!(offer.word().to_le_bytes(), tail[4..]);
        }
        assert_eq!(answer(&[0, 1, 0x18, 0, 4, 0]).arena(), None);
        assert_eq!(answer(&[0, 1, 0x21, 0]).arena(), None);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn an_npc_may_have_capture_the_flag() {
        let offer = |tail: &'static [u8]| {
            let answer = SelectEntityResponse {
                result: 1,
                unique_id: 7,
                tail: Bytes::from_static(tail),
            };
            answer.flag_war()
        };
        for offered in [FlagWarOffer::Register, FlagWarOffer::Withdraw] {
            let tail = vec![0, 1, 5, FlagWarOffer::byte(Some(offered))];
            assert_eq!(offer(tail.leak()), Some(offered));
        }
        assert_eq!(offer(&[0, 1, 5, 0]), None);
        assert_eq!(offer(&[0, 1, 0x1F, 2, 0, 0]), None, "a winch");
        assert_eq!(offer(&[1, 5, 2, 9]), None, "a player");
    }

    /// Witness: the answers of a vSRO server to a click on two NPCs, one of a town with a fortress
    /// and one of none, and on the gate of Jangan (`0xb045.log`, 52, 18 and 10 times). A rate that
    /// is not 0 and a trader's two numbers behind it are [F OpenVSRO, e404152d5].
    #[test]
    fn a_selected_npc_and_a_gate_say_the_tax_of_their_fortress() {
        let answer = |tail: &'static [u8]| SelectEntityResponse {
            result: 1,
            unique_id: 7,
            tail: Bytes::from_static(tail),
        };
        let npc = |tail| answer(tail).npc_tax_percent();
        assert_eq!(npc(&[0, 2, 1, 2, 0, 0, 0]), Some(0));
        assert_eq!(npc(&[0, 2, 1, 3, 0]), None);
        assert_eq!(npc(&[0, 2, 1, 2, 0, 0xEC, 0xFF]), Some(-20));
        assert_eq!(npc(&[0, 1, 0x0C, 0, 20, 0, 0, 5, 1]), Some(20));
        assert_eq!(npc(&[0, 1, 0x0C, 0, 0, 5, 1]), None);
        assert_eq!(npc(&[0, 1, 0x1F, 2, 0, 0]), None);
        assert_eq!(npc(&[1, 5, 2, 9]), None);

        let gate = |tail| answer(tail).gate_tax_percent();
        assert_eq!(gate(&[2, 7, 8, 0, 0]), Some(0));
        assert_eq!(gate(&[2, 7, 8, 10, 0]), Some(10));
        assert_eq!(gate(&[1, 8]), None);
    }

    /// Witness: the answer of a vSRO server to a click on a player without a suit
    /// (`0xb045.log`, 10 of 10 `01 05 04`).
    #[test]
    fn a_selected_player_says_what_job_it_is_at() {
        let bare = SelectEntityResponse::player(7, 4, None);
        assert_eq!(&bare.tail[..], &[1, 5, 4]);
        assert_eq!(bare.player_job(), None);

        let thief = SelectEntityResponse::player(7, 2, Some(9));
        assert_eq!(&thief.tail[..], &[1, 5, 2, 9]);
        assert_eq!(thief.player_job(), Some((Job::Thief, 9)));
        let wire: Bytes = thief.clone().into();
        let read: SelectEntityResponse = wire.try_into().unwrap();
        assert_eq!(read, thief);

        let own = SelectEntityResponse::oneself(7);
        assert!(own.tail.is_empty());
        assert_eq!(own.player_job(), None);
    }

    /// The numbers stand in front of the count of the options and the options themselves.
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The captured answers of
    /// gates are those of Jangan's, which has no numbers.
    #[test]
    fn a_selected_gate_tells_how_many_are_in_the_temples() {
        fn with_options(mut tail: BytesMut) -> Bytes {
            tail.put_slice(&[2, 7, 8]);
            let tail = tail.freeze();
            SelectEntityResponse {
                result: 1,
                unique_id: 12,
                tail,
            }
            .into()
        }

        let desert = DesertGateUsers {
            hunter_side: 300,
            thief_side: 14,
        };
        let mut tail = BytesMut::new();
        desert.write(&mut tail);
        let wire = with_options(tail);
        assert_eq!(&wire[..], &[1, 12, 0, 0, 0, 0x2C, 1, 14, 0, 2, 7, 8]);
        let read: SelectEntityResponse = wire.try_into().unwrap();
        assert_eq!(read.desert_gate_users(), Some(desert));

        let seth = SethGateUsers {
            inside: 5,
            room: 32,
        };
        let mut tail = BytesMut::new();
        seth.write(&mut tail);
        let wire = with_options(tail);
        assert_eq!(&wire[..], &[1, 12, 0, 0, 0, 5, 32, 2, 7, 8]);
        let read: SelectEntityResponse = wire.try_into().unwrap();
        assert_eq!(read.seth_gate_users(), Some(seth));

        let refused: SelectEntityResponse = Bytes::from_static(&[0, 5, 32]).try_into().unwrap();
        assert_eq!(refused.seth_gate_users(), None);
        assert_eq!(refused.desert_gate_users(), None);
    }

    /// The gate to the tombs has one number there. Witness: OpenVSRO alone,
    /// `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_selected_gate_tells_how_many_tombs_are_open() {
        let told = |result| {
            let answer = SelectEntityResponse {
                result,
                unique_id: 12,
                tail: Bytes::from_static(&[2, 1, 8]),
            };
            answer.open_tombs()
        };
        assert_eq!([told(1), told(0)], [Some(2), None]);
    }

    /// Witness: the client's reader of a selected gate [F OpenVSRO, e404152d5]. There is no
    /// capture of one.
    #[test]
    fn a_selected_gate_tells_where_it_leads() {
        let ways = |ahead, taxed, tail: &[u8]| {
            let answer = SelectEntityResponse {
                result: 1,
                unique_id: 12,
                tail: Bytes::copy_from_slice(tail),
            };
            answer.gate_ways(ahead, taxed)
        };
        let place = [2_u8, 0xE4, 0x7E, 39, 4, 0, 0, 0xB5, 2, 0, 0, 0x65, 4, 0, 0];
        let hole = [&[1, 0x1C, 1][..], &place].concat();
        assert_eq!(ways(0, false, &hole), [GateWay::Region(32484)]);
        // Two bytes before the services, a tax behind them, and the other two kinds.
        let more = [5, 32, 1, 0x1C, 10, 0, 2, 0, 1, 2, 0, b'S', b'N'];
        let named = GateWay::Named("SN".into());
        assert_eq!(ways(2, true, &more), [GateWay::LastPlace, named]);
        // A gate of a town has only its services and the tax.
        assert_eq!(ways(0, true, &[2, 7, 8, 0, 0]), []);
    }

    /// Real captured C->S frames, so the two discriminants this window now
    /// reaches are pinned against the wire and not against our own encoder.
    /// `packet_dump/c2s/0x7074.log`: 1075 frames across nine dump trees, of
    /// which 561 are discriminant 1 and 281 discriminant 2, every one of them
    /// `01 <discr> 01 <u32 uid>`.
    ///
    /// Discriminant 3 (Trace) appears in **none** of them — it is decompile-
    /// sourced only [V original builder], which is why it is pinned by
    /// the hand-built frame above rather than by a capture.
    /// The one byte, against the frames themselves. The seven `04` lines come
    /// off the **original** 1.188 client in our recording;
    /// `02` has two undocumented-session frames; `03` has none
    /// anywhere, which is why it is marked [U] on the constant.
    /// The test this whole `inbound`/`outbound` split exists for, and the only
    /// thing that type-checks that macro arm: Rust compiles a macro arm when it
    /// is used, so before 0x3091 there was no user and no check.
    ///
    /// 0x3091 travels both ways with two different bodies. One type for both
    /// would have read the first byte of the entity id as the emote code and
    /// dropped the rest — which is why `EmoteRequest` is encode-only.
    /// The captured refusal, byte for byte: `02 03 00` in all six frames
    /// across three dump trees. Pins the conditional trailer — a `result` of 1
    /// must NOT eat two more bytes — and the activation byte the original
    /// itself sends.
    #[test]
    fn hwan_request_and_refusal_match_the_captured_frames() {
        let wire: Bytes = HwanActionRequest::berserk().into();
        assert_eq!(&wire[..], &[0x01]);

        let refusal =
            HwanActionResponse::try_from(Bytes::from_static(&[0x02, 0x03, 0x00])).unwrap();
        assert_eq!(
            refusal,
            HwanActionResponse {
                result: 2,
                error_code: Some(3),
            }
        );
        let back: Bytes = refusal.into();
        assert_eq!(&back[..], &[0x02, 0x03, 0x00]);

        // The success arm has no capture; what is pinned is that it reads as
        // one byte and leaves no trailer behind.
        let ok = HwanActionResponse::try_from(Bytes::from_static(&[0x01])).unwrap();
        assert_eq!(ok.error_code, None);
    }

    #[test]
    fn the_emote_opcode_decodes_inbound_and_encodes_outbound() {
        let inbound =
            crate::Packet::deserialize(0x3091, Bytes::from_static(&[0xAA, 0x60, 0x01, 0x00, 0x03]))
                .unwrap();
        let crate::Packet::EmoteUpdate(update) = &inbound else {
            panic!("an inbound 0x3091 must be the update, not the request");
        };
        assert_eq!(
            update,
            &EmoteUpdate {
                unique_id: 0x0001_60AA,
                emote: 3,
            }
        );
        let (opcode, back) = inbound.into_serialize();
        assert_eq!(opcode, 0x3091);
        assert_eq!(&back[..], &[0xAA, 0x60, 0x01, 0x00, 0x03]);

        // ...and our own emote still goes out as the bare code.
        let (opcode, out) = crate::Packet::from(EmoteRequest { emote: 3 }).into_serialize();
        assert_eq!(opcode, 0x3091);
        assert_eq!(&out[..], &[0x03]);
    }

    /// The codes are read off the builder's callers, not off the slot order.
    /// Pinned because `4000 + n` is the reading the icon row invites and it is
    /// wrong for five of the seven.
    #[test]
    fn the_emote_codes_are_not_the_slot_order() {
        assert_eq!(EmoteRequest::for_command(4000).unwrap().emote, 0);
        assert_eq!(EmoteRequest::for_command(4001).unwrap().emote, 6);
        assert_eq!(EmoteRequest::for_command(4002).unwrap().emote, 1);
        assert_eq!(EmoteRequest::for_command(4005).unwrap().emote, 3);
        assert!(EmoteRequest::for_command(1003).is_none());
        // seven authored emote rows, seven codes, no duplicates
        assert_eq!(EMOTE_CODES.len(), 7);
        let mut codes: Vec<u8> = EMOTE_CODES.iter().map(|(_, c)| *c).collect();
        codes.sort_unstable();
        assert_eq!(codes, vec![0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn character_action_request_is_one_captured_byte() {
        let wire: Bytes = CharacterActionRequest::sit_stand().into();
        assert_eq!(&wire[..], &[0x04]);
        assert_eq!(
            CharacterActionRequest::try_from(wire).unwrap().action,
            CHARACTER_ACTION_SIT_STAND
        );

        let wire: Bytes = CharacterActionRequest::gait(true).into();
        assert_eq!(&wire[..], &[0x02]);
        assert_eq!(CharacterActionRequest::gait(false).action, 0x03);

        // The gait values are the movement-state encoding, not a private one:
        // reading them apart would desync the ask from the server's answer.
        assert_eq!(CHARACTER_ACTION_WALK, MOTION_STATE_WALK);
        assert_eq!(CHARACTER_ACTION_RUN, MOTION_STATE_RUN);
    }

    #[test]
    fn attack_and_pickup_roundtrip_captured_c2s_frames() {
        // attack on uid 8195
        let wire = Bytes::from_static(&[0x01, 0x01, 0x01, 0x03, 0x20, 0x00, 0x00]);
        let packet = ObjectActionRequest::Execute(ActionCommand::Attack(ActionTarget::Entity {
            unique_id: 8195,
        }));
        assert_eq!(&Bytes::from(packet.clone())[..], &wire[..]);
        assert_eq!(ObjectActionRequest::try_from(wire).unwrap(), packet);

        // pickup on uid 288155
        let wire = Bytes::from_static(&[0x01, 0x02, 0x01, 0x9B, 0x65, 0x04, 0x00]);
        let packet = ObjectActionRequest::Execute(ActionCommand::Pickup(ActionTarget::Entity {
            unique_id: 288155,
        }));
        assert_eq!(&Bytes::from(packet.clone())[..], &wire[..]);
        assert_eq!(ObjectActionRequest::try_from(wire).unwrap(), packet);

        // the one-byte cancel, 12 captured frames
        let wire = Bytes::from_static(&[0x02]);
        assert_eq!(&Bytes::from(ObjectActionRequest::Cancel)[..], &wire[..]);
        assert_eq!(
            ObjectActionRequest::try_from(wire).unwrap(),
            ObjectActionRequest::Cancel
        );
    }

    #[test]
    fn object_action_request_roundtrips() {
        // cast with an entity target: 01 (execute) 04 (cast) id LE 01 uid LE
        let packet = ObjectActionRequest::Execute(ActionCommand::CastSkill {
            ref_skill_id: 0x0102,
            target: ActionTarget::Entity {
                unique_id: 0x0A0B0C0D,
            },
        });
        let bytes: Bytes = packet.clone().into();
        assert_eq!(
            &bytes[..],
            &[1, 4, 0x02, 0x01, 0, 0, 1, 0x0D, 0x0C, 0x0B, 0x0A]
        );
        let decoded: ObjectActionRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, packet);

        // Trace on an entity, the frame the original builds verbatim:
        // 01 (execute) 03 (trace) 01 (entity) uid LE
        // [V original builder].
        let packet = ObjectActionRequest::Execute(ActionCommand::Trace(ActionTarget::Entity {
            unique_id: 0x0A0B0C0D,
        }));
        let bytes: Bytes = packet.clone().into();
        assert_eq!(&bytes[..], &[1, 3, 1, 0x0D, 0x0C, 0x0B, 0x0A]);
        let decoded: ObjectActionRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, packet);

        // untargeted cast: 01 04 id LE 00
        let packet = ObjectActionRequest::Execute(ActionCommand::CastSkill {
            ref_skill_id: 3,
            target: ActionTarget::None,
        });
        let bytes: Bytes = packet.clone().into();
        assert_eq!(&bytes[..], &[1, 4, 3, 0, 0, 0, 0]);
        let decoded: ObjectActionRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, packet);

        // the end of a buff: 01 05 id LE 00, of a link 01 05 id LE instance LE 00
        for (instance, wire) in [
            (None, &[1, 5, 3, 0, 0, 0, 0][..]),
            (Some(7), &[1, 5, 3, 0, 0, 0, 7, 0, 0, 0, 0]),
        ] {
            let packet = ObjectActionRequest::Execute(ActionCommand::CancelBuff {
                ref_skill_id: 3,
                instance: LinkInstance(instance),
            });
            let bytes: Bytes = packet.clone().into();
            assert_eq!(&bytes[..], wire);
            let decoded: ObjectActionRequest = bytes.try_into().unwrap();
            assert_eq!(decoded, packet);
        }

        // cancel: bare 02
        let bytes: Bytes = ObjectActionRequest::Cancel.into();
        assert_eq!(&bytes[..], &[2]);
        let decoded: ObjectActionRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, ObjectActionRequest::Cancel);
    }

    #[test]
    fn object_action_response_decodes_captured_shapes() {
        // the 2-byte bodies that make up 99% of packet_dump/0xb074.log; only
        // `01 02` is a request waiting behind the running action
        for (wire, expected) in [
            (
                Bytes::from_static(&[1, 0]),
                ObjectActionResponse::Started { queue_len: 0 },
            ),
            (
                Bytes::from_static(&[1, 1]),
                ObjectActionResponse::Started { queue_len: 1 },
            ),
            (
                Bytes::from_static(&[1, 2]),
                ObjectActionResponse::Started { queue_len: 2 },
            ),
            (
                Bytes::from_static(&[2, 0]),
                ObjectActionResponse::Ended { queue_len: 0 },
            ),
        ] {
            let decoded: ObjectActionResponse = wire.clone().try_into().unwrap();
            assert_eq!(decoded, expected);
            assert_eq!(
                decoded.is_queued(),
                wire.as_ref() == [1, 2],
                "{wire:?} queued flag"
            );
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
    }

    #[test]
    fn object_action_response_unknown_shapes_keep_raw_tail() {
        // over-long or unrecognized phases must land in Unknown and roundtrip
        // untouched. `03 xx 04 40` is no longer among them: #232 decoded it
        // from the handler as `Failed { queue_len, error }`, which is why
        // `03 09 04 40` is asserted below to be typed, not raw.
        for wire in [
            Bytes::from_static(&[2, 0x04, 0x30]),
            Bytes::from_static(&[1]),
            Bytes::from_static(&[4, 9, 4, 0x40]),
        ] {
            let decoded: ObjectActionResponse = wire.clone().try_into().unwrap();
            assert!(
                matches!(decoded, ObjectActionResponse::Unknown { .. }),
                "{wire:?}"
            );
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }

        // the `03` family varies only in its queue-length byte (`03 xx 04 40`
        // ×20 in the 2026-08-06 corpus), and every one of them is typed
        let decoded: ObjectActionResponse =
            Bytes::from_static(&[3, 9, 4, 0x40]).try_into().unwrap();
        assert_eq!(
            decoded,
            ObjectActionResponse::Failed {
                queue_len: 9,
                error: 0x4004
            }
        );
    }

    #[test]
    fn teleport_ack_and_game_reset_decode() {
        // `02 01 00`: status 1, the one that accompanies a successful teleport
        let status = Bytes::from_static(&[0x02, 0x01, 0x00]);
        let decoded: TeleportResponse = status.clone().try_into().unwrap();
        assert_eq!(decoded, TeleportResponse::Status { code: 1 });
        let back: Bytes = decoded.into();
        assert_eq!(back, status);

        let success = Bytes::from_static(&[0x01]);
        let decoded: TeleportResponse = success.clone().try_into().unwrap();
        assert_eq!(decoded, TeleportResponse::Success);
        let back: Bytes = decoded.into();
        assert_eq!(back, success);

        // destination region, from the 2026-08-07 session (that capture is gone)
        let reset = Bytes::from_static(&[0xa7, 0x61]);
        let decoded: GameReset = reset.try_into().unwrap();
        assert_eq!(decoded.region, 0x61A7);

        let complete: Bytes = GameResetComplete.into();
        assert!(complete.is_empty());
    }

    #[test]
    fn get_up_request_carries_the_option_byte() {
        // 0x3053: one option byte. Present-point (free resurrect) = 2, the
        // only value confirmed against xBot (PacketBuilder.cs:498-503).
        let wire: Bytes = GetUpRequest::present_point().into();
        assert_eq!(&wire[..], &[2u8]);
        let decoded: GetUpRequest = wire.try_into().unwrap();
        assert_eq!(decoded, GetUpRequest::present_point());
        assert_eq!(decoded.option, GetUpRequest::PRESENT_POINT);
    }

    /// The town return is the option a dead character always has; its byte is
    /// `1` per the vSRO clientless "Vsro Multi Tool"
    /// (`Clientless_login/Agent.cs:135-141`, "ress pvp or back to town if
    /// dead"). Pinned by a test because the live server silently ignores the
    /// present-point value (`packet_dump/c2s/0x3053.log`, five `02` sends with
    /// no answer), so a regression here is invisible until someone dies.
    #[test]
    fn get_up_request_town_return_is_option_one() {
        let wire: Bytes = GetUpRequest::return_to_town().into();
        assert_eq!(&wire[..], &[1u8]);
        let decoded: GetUpRequest = wire.try_into().unwrap();
        assert_eq!(decoded.option, GetUpRequest::RETURN_TO_TOWN);
        assert_ne!(GetUpRequest::RETURN_TO_TOWN, GetUpRequest::PRESENT_POINT);
    }

    #[test]
    fn buff_remove_decodes_captured_line() {
        // real packet_dump/0xb072.log line (2026-08-11): count 01, instance 0x38c
        let wire = Bytes::from_static(&[0x01, 0x8c, 0x03, 0x00, 0x00]);
        let decoded: BuffRemove = wire.clone().try_into().unwrap();
        assert_eq!(decoded.buff_instance_ids, vec![0x38c]);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// The capture cannot separate `{result, id}` from `{count, [id]}` — every
    /// captured line removes exactly one buff. The handler can: it loops the
    /// leading byte. Pin the multi-element case, which is the one the old
    /// reading silently dropped.
    #[test]
    fn buff_remove_reads_the_leading_byte_as_a_count() {
        let wire = Bytes::from_static(&[
            0x03, 0x8c, 0x03, 0x00, 0x00, 0x27, 0x06, 0x00, 0x00, 0x4c, 0x00, 0x00, 0x00,
        ]);
        let decoded = BuffRemove::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.buff_instance_ids, vec![0x38c, 0x627, 0x4c]);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
        // A count that outruns the body is a decode error, not a silent short read.
        assert!(BuffRemove::try_from(Bytes::from_static(&[0x02, 0x8c, 0x03, 0x00, 0x00])).is_err());
    }

    #[test]
    fn buff_remain_time_reads_the_own_character_arm() {
        for (wire, id, ms) in [
            (
                [0x00, 0x57, 0x25, 0x00, 0x00, 0xa0, 0x5a, 0x02, 0x08],
                0x2557,
                134_372_000u32,
            ),
            (
                [0x00, 0x59, 0x25, 0x00, 0x00, 0xa0, 0x1e, 0xe8, 0x0d],
                0x2559,
                233_316_000,
            ),
        ] {
            let wire = Bytes::copy_from_slice(&wire);
            let decoded: BuffRemainTime = wire.clone().try_into().unwrap();
            assert_eq!(
                decoded,
                BuffRemainTime::Own {
                    buff_instance_id: id,
                    remaining_play_ms: ms,
                }
            );
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
    }

    #[test]
    fn buff_remain_time_reads_the_entity_arm() {
        let wire = Bytes::from_static(&[
            0x08, 0x90, 0x89, 0x05, 0x00, 0x57, 0x25, 0x00, 0x00, 0xa0, 0x5a, 0x02, 0x08,
        ]);
        let decoded: BuffRemainTime = wire.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            BuffRemainTime::Entity {
                unique_id: 0x58990,
                buff_instance_id: 0x2557,
                remaining_ms: 134_372_000,
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// A body that would not end where its fields end is worth less than the
    /// bytes it came in as, so it keeps them.
    #[test]
    fn buff_remain_time_keeps_a_body_it_cannot_close() {
        for body in [
            // the own-character arm one byte short
            &[0x00, 0x57, 0x25, 0x00, 0x00, 0xa0, 0x5a, 0x02][..],
            // and one byte long
            &[0x00, 0x57, 0x25, 0x00, 0x00, 0xa0, 0x5a, 0x02, 0x08, 0x00][..],
            // the entity arm with the own-character width
            &[0x08, 0x57, 0x25, 0x00, 0x00, 0xa0, 0x5a, 0x02, 0x08][..],
            // a sub-type nobody has a body for
            &[0x01, 0x57, 0x25, 0x00, 0x00][..],
        ] {
            let wire = Bytes::copy_from_slice(body);
            let decoded: BuffRemainTime = wire.clone().try_into().unwrap();
            assert_eq!(decoded, BuffRemainTime::Unknown { raw: wire.clone() });
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
        // Without the selector byte there is not even a sub-type to keep.
        assert!(BuffRemainTime::try_from(Bytes::new()).is_err());
    }

    #[test]
    fn object_action_update_decodes_live_self_cast() {
        // real packet_dump/0xb070.log line (self-buff, no target, no damage)
        let wire = Bytes::from_static(&[
            0x01, 0x00, 0x30, 0xC6, 0x98, 0x00, 0x00, 0x90, 0x89, 0x05, 0x00, 0x27, 0x06, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        let decoded: ObjectActionUpdate = wire.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            ObjectActionUpdate::Success {
                unknown: 0x3000,
                skill_id: 0x98C6,
                source: 0x58990,
                instance: 0x627,
                target: 0,
                kind: ActionKind::None,
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // the matching 0xB071 capture: same instance, no target, kind none
        let wire = Bytes::from_static(&[0x01, 0x27, 0x06, 0, 0, 0, 0, 0, 0, 0]);
        let decoded: SkillEnd = wire.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            SkillEnd::Success {
                instance: 0x627,
                target: 0,
                kind: ActionKind::None,
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    #[test]
    fn skill_end_decodes_live_damage_capture() {
        // real packet_dump/0xb071.log line (2026-08-05 19:58:12): the skill
        // cast's damage — killing blow, 151 damage on target 0xc40c
        let wire = Bytes::from_static(&[
            0x01, 0x3B, 0x00, 0x00, 0x00, 0x0C, 0xC4, 0x00, 0x00, 0x01, 0x01, 0x01, 0x0C, 0xC4,
            0x00, 0x00, 0x80, 0x01, 0x97, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        let decoded: SkillEnd = wire.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            SkillEnd::Success {
                instance: 0x3B,
                target: 0xC40C,
                kind: ActionKind::Attack {
                    damage: Some(DamageContent {
                        instance_count: 1,
                        entities: vec![PerEntityDamage {
                            target: 0xC40C,
                            hits: vec![SkillPartDamage::killing_blow(DamageValue {
                                kind: DamageValue::KIND_NORMAL,
                                amount: 151,
                            })],
                        }],
                    }),
                },
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        let wire = Bytes::from_static(&[0x02, 0x00, 0x00, 0x3B, 0x00, 0x00, 0x00]);
        let decoded: SkillEnd = wire.clone().try_into().unwrap();
        let failed = SkillEnd::Failure {
            error: 0,
            instance: 0x3B,
        };
        assert_eq!(decoded, failed);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // junk / truncated bodies stay raw
        for wire in [
            Bytes::from_static(&[0x02, 0x06, 0x30]),
            Bytes::from_static(&[0x01, 0x3B, 0x00]),
        ] {
            let decoded: SkillEnd = wire.clone().try_into().unwrap();
            assert!(matches!(decoded, SkillEnd::Unknown { .. }), "{wire:?}");
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
    }

    /// Real `packet_dump/0xb070.log` lines (vSRO 1.188, 2026-08-11), one
    /// critical killing blow and one ordinary hit, plus a synthetic line
    /// carrying an outcome byte we have never captured: only
    /// 1 and 2 exist so far.
    #[test]
    fn damage_kind_byte_is_preserved_from_captured_lines() {
        // 01 3002 <skill 40> <src> <inst 0x3ad> <tgt> 01 | 01 01 <tgt>
        // 80 02 1c010000 0000 00  → killing blow, kind 2 (critical), 284
        let wire = Bytes::from_static(&[
            0x01, 0x02, 0x30, 0x28, 0x00, 0x00, 0x00, 0x80, 0xab, 0x01, 0x00, 0xad, 0x03, 0x00,
            0x00, 0xa0, 0x60, 0x01, 0x00, 0x01, 0x01, 0x01, 0xa0, 0x60, 0x01, 0x00, 0x80, 0x02,
            0x1c, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        let decoded: ObjectActionUpdate = wire.clone().try_into().unwrap();
        let ObjectActionUpdate::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("captured attack line did not decode as an attack: {decoded:?}");
        };
        let hit = damage.entities[0].hits[0];
        assert_eq!(
            hit,
            SkillPartDamage::killing_blow(DamageValue {
                kind: DamageValue::KIND_CRITICAL,
                amount: 284,
            })
        );
        assert!(hit.value().unwrap().is_critical());
        assert!(!hit.value().unwrap().is_unknown_kind());
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // same line with an outcome byte never captured: it must survive the
        // round trip as itself, not be rewritten into an ordinary hit
        let mut unknown_kind = wire.to_vec();
        unknown_kind[27] = 0x08;
        let unknown_kind = Bytes::from(unknown_kind);
        let decoded: ObjectActionUpdate = unknown_kind.clone().try_into().unwrap();
        let ObjectActionUpdate::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("unknown-outcome line did not decode as an attack");
        };
        let value = damage.entities[0].hits[0].value().unwrap();
        assert_eq!(value.kind, 0x08);
        assert!(value.is_unknown_kind());
        assert!(!value.is_critical());
        let back: Bytes = decoded.into();
        assert_eq!(back, unknown_kind);
    }

    /// The mark of the berserk joins the kind and leaves it what it is.
    #[test]
    fn a_hit_in_berserk_is_an_ordinary_or_a_critical_one() {
        let kinds = [DamageValue::KIND_NORMAL, DamageValue::KIND_CRITICAL].map(|kind| {
            let kind = kind | DamageValue::BERSERK;
            let value = DamageValue { kind, amount: 1 };
            (value.is_critical(), value.is_unknown_kind())
        });
        assert_eq!(kinds, [(false, false), (true, false)]);
    }

    /// #547 — the per-hit record is a tagged record whose damage is a `u24`
    /// packed behind a state byte, and whose arm is `flags & 0x7F`, not a bit
    /// test ([V original handler]).
    #[test]
    fn hit_record_damage_is_a_u24_behind_a_state_byte() {
        // real packet_dump/0xb071.log line: one hit, state 1, damage 0x5F = 95
        // — the value the capture's own annotation records.
        let wire = Bytes::from_static(&[
            0x01, 0xb9, 0x03, 0x00, 0x00, 0x80, 0xab, 0x01, 0x00, 0x01, 0x01, 0x01, 0x80, 0xab,
            0x01, 0x00, 0x00, 0x01, 0x5f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]);
        let decoded: SkillEnd = wire.clone().try_into().unwrap();
        let SkillEnd::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("captured damage line did not decode as an attack: {decoded:?}");
        };
        assert_eq!(
            damage.entities[0].hits[0],
            SkillPartDamage::hit(DamageValue {
                kind: DamageValue::KIND_NORMAL,
                amount: 95,
            })
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // the byte after the packed word belongs to the *unnamed* u32, not to
        // the amount: reading a bare u32 for the amount would report
        // 0xFF00005F here. Same line with that byte set.
        let mut with_trailer = wire.to_vec();
        with_trailer[21] = 0xFF;
        let with_trailer = Bytes::from(with_trailer);
        let decoded: SkillEnd = with_trailer.clone().try_into().unwrap();
        let SkillEnd::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("trailer variant did not decode as an attack");
        };
        assert_eq!(
            damage.entities[0].hits[0],
            SkillPartDamage {
                killing_blow: false,
                effect: HitEffect::Damage {
                    value: DamageValue {
                        kind: DamageValue::KIND_NORMAL,
                        amount: 95,
                    },
                    states: 0xFF,
                },
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, with_trailer);
    }

    /// A skill is asked for with a place on the ground, and the answer says where it brought
    /// who casts it. Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_skill_brings_who_casts_it_to_a_place() {
        let there = HitPosition {
            region: 25000,
            x: 980,
            y: -32,
            z: 1060,
        };
        let place = [
            0xa8, 0x61, 0xd4, 0x03, 0, 0, 0xe0, 0xff, 0xff, 0xff, 0x24, 0x04, 0, 0,
        ];
        let asks = ObjectActionRequest::Execute(ActionCommand::CastSkill {
            ref_skill_id: 8136,
            target: ActionTarget::Ground { place: there },
        });
        let wire: Bytes = asks.clone().into();
        assert_eq!(
            wire[..],
            [&[1, 4, 0xc8, 0x1f, 0, 0, 2][..], &place].concat()
        );
        assert_eq!(ObjectActionRequest::try_from(wire).unwrap(), asks);

        let nothing = SkillPartDamage {
            killing_blow: false,
            effect: HitEffect::NoPayload {
                arm: HIT_ARM_AVOIDED,
            },
        };
        let hits = DamageContent {
            instance_count: 1,
            entities: vec![PerEntityDamage {
                target: 5,
                hits: vec![nothing],
            }],
        };
        for (runs, damage, bits) in [
            (true, None, &[8][..]),
            (false, None, &[2]),
            (true, Some(hits), &[9, 1, 1, 5, 0, 0, 0, 2]),
        ] {
            let to = there;
            let brought = ObjectActionUpdate::Success {
                unknown: 0x3002,
                skill_id: 8136,
                source: 1,
                instance: 7,
                target: 0,
                kind: ActionKind::Leap { to, runs, damage },
            };
            let wire: Bytes = brought.clone().into();
            let head = [
                1, 2, 0x30, 0xc8, 0x1f, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0,
            ];
            assert_eq!(wire[..], [&head[..], bits, &place].concat());
            assert_eq!(ObjectActionUpdate::try_from(wire).unwrap(), brought);
        }
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_cast_that_goes_ahead_says_which_way() {
        let begins = |kind| ObjectActionUpdate::Success {
            unknown: 0x3000,
            skill_id: 32843,
            source: 1,
            instance: 7,
            target: 5,
            kind,
        };
        let head = [
            1, 0, 0x30, 0x4b, 0x80, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0, 5, 0, 0, 0, 0,
        ];
        for (kind, way) in [
            (ActionKind::None, &[][..]),
            (ActionKind::Ahead { angle: -1.5 }, &[0, 0, 0xc0, 0xbf]),
        ] {
            let begins = begins(kind);
            let wire: Bytes = begins.clone().into();
            assert_eq!(wire[..], [&head, way].concat());
            assert_eq!(ObjectActionUpdate::try_from(wire).unwrap(), begins);
        }
    }

    /// #547 — arms 4 and 5 are 23-byte records; the old `flag & 0x08` test
    /// read them as 9 and desynchronised everything after them.
    #[test]
    fn hit_record_arms_4_and_5_carry_a_position_tail() {
        // captured 0xb071 line above with its single hit rewritten to arm 4
        // (killing blow) + a position tail, and a second 9-byte arm-0 hit
        // appended: a short read of the first record would swallow the second.
        let mut wire = vec![
            0x01, 0xb9, 0x03, 0x00, 0x00, 0x80, 0xab, 0x01, 0x00, 0x01, 0x02, 0x01, 0x80, 0xab,
            0x01, 0x00,
        ];
        wire.extend_from_slice(&[0x84, 0x01, 0x5f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        wire.extend_from_slice(&[0x2f, 0x00]); // region
        wire.extend_from_slice(&(-125i32).to_le_bytes());
        wire.extend_from_slice(&300i32.to_le_bytes());
        wire.extend_from_slice(&17i32.to_le_bytes());
        wire.extend_from_slice(&[0x00, 0x02, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        let wire = Bytes::from(wire);

        let decoded: SkillEnd = wire.clone().try_into().unwrap();
        let SkillEnd::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("arm-4 line did not decode as an attack: {decoded:?}");
        };
        assert_eq!(
            damage.entities[0].hits,
            vec![
                SkillPartDamage {
                    killing_blow: true,
                    effect: HitEffect::Displaced {
                        arm: 4,
                        value: DamageValue {
                            kind: DamageValue::KIND_NORMAL,
                            amount: 95,
                        },
                        states: 0,
                        pos: HitPosition {
                            region: 0x2f,
                            x: -125,
                            y: 300,
                            z: 17,
                        },
                    },
                },
                SkillPartDamage::hit(DamageValue {
                    kind: DamageValue::KIND_CRITICAL,
                    amount: 44,
                }),
            ]
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // arm 8 (and every other unlisted arm) is the flag byte alone
        let abort = Bytes::from_static(&[
            0x01, 0xb9, 0x03, 0x00, 0x00, 0x80, 0xab, 0x01, 0x00, 0x01, 0x01, 0x01, 0x80, 0xab,
            0x01, 0x00, 0x08,
        ]);
        let decoded: SkillEnd = abort.clone().try_into().unwrap();
        let SkillEnd::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("arm-8 line did not decode as an attack");
        };
        assert_eq!(
            damage.entities[0].hits[0],
            SkillPartDamage {
                killing_blow: false,
                effect: HitEffect::NoPayload { arm: 8 },
            }
        );
        assert!(damage.entities[0].hits[0].value().is_none());
        assert!(!damage.entities[0].hits[0].is_avoided());
        let back: Bytes = decoded.into();
        assert_eq!(back, abort);
    }

    /// A real captured 0xB070: a monster's two-instance skill on the local
    /// character where instance 1 landed 6 damage and instance 2 was
    /// **avoided** — the arm the client now shows as BLOCK. Taken verbatim
    /// from `packet_dump/0xb070.log`; see [`HIT_ARM_AVOIDED`] for why the arm
    /// is a defender outcome and not a filler.
    #[test]
    fn a_captured_avoided_hit_decodes_as_arm_2() {
        let line = Bytes::from_static(&[
            0x01, 0x02, 0x30, 0xc3, 0x00, 0x00, 0x00, 0xa7, 0x62, 0x02, 0x00, 0xa2, 0x1b, 0x00,
            0x00, 0xc7, 0x40, 0x03, 0x00, 0x01, 0x02, 0x01, 0xc7, 0x40, 0x03, 0x00, 0x00, 0x01,
            0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02,
        ]);
        let decoded: ObjectActionUpdate = line.clone().try_into().unwrap();
        let ObjectActionUpdate::Success {
            kind: ActionKind::Attack {
                damage: Some(damage),
            },
            ..
        } = decoded.clone()
        else {
            panic!("captured line did not decode as an attack");
        };
        assert_eq!(damage.instance_count, 2);
        let hits = &damage.entities[0].hits;
        // instance 1: an ordinary 6-damage hit
        assert_eq!(hits[0].value().unwrap().amount, 6);
        assert!(!hits[0].is_avoided());
        // instance 2: avoided — no damage word on the wire at all
        assert_eq!(hits[1].effect, HitEffect::NoPayload { arm: 2 });
        assert!(hits[1].is_avoided());
        assert!(hits[1].value().is_none());
        let back: Bytes = decoded.into();
        assert_eq!(back, line);
    }

    #[test]
    fn object_action_update_attack_damage_roundtrips() {
        // synthetic (skrillax-shaped) basic-attack swing: two damage
        // instances on one target, a critical hit + a killing blow.
        let packet = ObjectActionUpdate::Success {
            unknown: 0x3002,
            skill_id: 70,
            source: 0x58990,
            instance: 0x629,
            target: 0x9001,
            kind: ActionKind::Attack {
                damage: Some(DamageContent {
                    instance_count: 2,
                    entities: vec![PerEntityDamage {
                        target: 0x9001,
                        hits: vec![
                            SkillPartDamage::hit(DamageValue {
                                kind: DamageValue::KIND_CRITICAL,
                                amount: 123,
                            }),
                            SkillPartDamage::killing_blow(DamageValue {
                                kind: DamageValue::KIND_NORMAL,
                                amount: 45,
                            }),
                        ],
                    }],
                }),
            },
        };
        let bytes: Bytes = packet.clone().into();
        let decoded: ObjectActionUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, packet);

        // swing without a damage block (whiff) and a failure code
        let whiff = ObjectActionUpdate::Success {
            unknown: 0x3002,
            skill_id: 70,
            source: 1,
            instance: 2,
            target: 3,
            kind: ActionKind::Attack { damage: None },
        };
        let bytes: Bytes = whiff.clone().into();
        let decoded: ObjectActionUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, whiff);

        // #232: the failure tail is a u16, not a u8. Both captured
        // `packet_dump/0xb070.log` failure lines, which used to land in
        // `Unknown`.
        for (wire, error) in [([2u8, 0x06, 0x30], 0x3006u16), ([2, 0x10, 0x30], 0x3010)] {
            let bytes = Bytes::copy_from_slice(&wire);
            let decoded: ObjectActionUpdate = bytes.clone().try_into().unwrap();
            assert_eq!(decoded, ObjectActionUpdate::Failure { error });
            let back: Bytes = decoded.into();
            assert_eq!(back, bytes);
        }

        // A one-byte tail is now the wrong shape and must stay raw rather than
        // be read as a truncated error.
        let short = Bytes::from_static(&[2, 0x07]);
        let decoded: ObjectActionUpdate = short.try_into().unwrap();
        assert!(matches!(
            decoded,
            ObjectActionUpdate::Unknown { result: 2, .. }
        ));
    }

    /// #232: `0xB074 result=3` is the queue-length byte plus an `error u16` for
    /// the original's message box. Fixture: the seven identical captured lines
    /// in `packet_dump/0xb074.log` (2026-08-12).
    #[test]
    fn object_action_response_decodes_the_captured_refusal() {
        let wire = Bytes::from_static(&[0x03, 0x00, 0x04, 0x40]);
        let decoded: ObjectActionResponse = wire.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            ObjectActionResponse::Failed {
                queue_len: 0,
                error: 0x4004
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // the two shapes that were already modelled still decode
        let started: ObjectActionResponse = Bytes::from_static(&[1, 1]).try_into().unwrap();
        assert_eq!(started, ObjectActionResponse::Started { queue_len: 1 });
        let ended: ObjectActionResponse = Bytes::from_static(&[2, 0]).try_into().unwrap();
        assert_eq!(ended, ObjectActionResponse::Ended { queue_len: 0 });

        // a result=3 body of the wrong length stays raw
        let short: ObjectActionResponse = Bytes::from_static(&[3, 0, 4]).try_into().unwrap();
        assert!(matches!(
            short,
            ObjectActionResponse::Unknown { result: 3, .. }
        ));
    }

    /// The fields a skill adds behind the instance id (an u8 and two u32 at
    /// most) are kept whole and written back as they came.
    #[test]
    fn buff_add_keeps_the_skill_fields() {
        let mut body = vec![
            0x90, 0x89, 0x05, 0x00, 0xC6, 0x98, 0x00, 0x00, 0x27, 0x06, 0x00, 0x00,
        ];
        body.extend([0x01, 0x10, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00]);
        let body = Bytes::from(body);
        let read = BuffAdd::try_from(body.clone()).unwrap();
        assert_eq!(read.buff_instance_id, 0x627);
        assert_eq!(read.skill_fields.len(), 9);
        let back: Bytes = read.into();
        assert_eq!(back, body);
    }

    #[test]
    fn buff_add_decodes_live_capture() {
        // real packet_dump/0xb0bd.log line: join-time auto-buff, skill 39110
        let wire = Bytes::from_static(&[
            0x90, 0x89, 0x05, 0x00, 0xC6, 0x98, 0x00, 0x00, 0x27, 0x06, 0x00, 0x00,
        ]);
        let decoded = BuffAdd::try_from(wire.clone()).unwrap();
        assert_eq!(
            decoded,
            BuffAdd {
                unique_id: 0x058990,
                ref_skill_id: 39110,
                buff_instance_id: 0x627,
                skill_fields: Bytes::new(),
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // the matching 0xB072 drops that same instance, as a one-element list
        let wire = Bytes::from_static(&[0x01, 0x27, 0x06, 0x00, 0x00]);
        let decoded = BuffRemove::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.buff_instance_ids, vec![0x627]);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    #[test]
    fn learn_acks_decode_live_captures() {
        // real packet_dump/0xb0a1.log line: skill 3 (SWORD_SMASH_A_01) learned
        let wire = Bytes::from_static(&[0x01, 0x03, 0x00, 0x00, 0x00]);
        let decoded: SkillLearnResponse = wire.clone().try_into().unwrap();
        assert_eq!(decoded, SkillLearnResponse::Success { ref_skill_id: 3 });
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // real packet_dump/0xb0a2.log line: Bicheon (257) raised to level 5
        let wire = Bytes::from_static(&[0x01, 0x01, 0x01, 0x00, 0x00, 0x05]);
        let decoded: MasteryLearnResponse = wire.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            MasteryLearnResponse::Success {
                mastery_id: 257,
                new_level: 5,
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    #[test]
    fn learn_acks_keep_unexpected_shapes_raw() {
        // assumed error shape decodes; truncated/overlong bodies stay raw
        let decoded: SkillLearnResponse =
            Bytes::from_static(&[0x02, 0x34, 0x12]).try_into().unwrap();
        assert_eq!(decoded, SkillLearnResponse::Failure(0x1234));
        for wire in [
            Bytes::from_static(&[0x01, 0x03, 0x00]),
            Bytes::from_static(&[0x01, 0x03, 0x00, 0x00, 0x00, 0xFF]),
            Bytes::from_static(&[0x03, 0x01]),
        ] {
            let decoded: SkillLearnResponse = wire.clone().try_into().unwrap();
            assert!(
                matches!(decoded, SkillLearnResponse::Unknown { .. }),
                "{wire:?}"
            );
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
        let decoded: MasteryLearnResponse = Bytes::from_static(&[0x01, 0x01, 0x01, 0x00, 0x00])
            .try_into()
            .unwrap();
        assert!(matches!(decoded, MasteryLearnResponse::Unknown { .. }));
    }

    #[test]
    fn gm_command_invisible_roundtrips() {
        // 0x7010 body = 2-byte LE sub-command; /invisible = 0x000E. These are
        // the only bytes we have ever actually sent (packet_dump/c2s/0x7010).
        let bytes: Bytes = GmCommand::Invisible.into();
        assert_eq!(&bytes[..], &[0x0E, 0x00]);
        assert_eq!(GmCommand::try_from(bytes).unwrap(), GmCommand::Invisible);

        let bytes: Bytes = GmCommand::Invincible.into();
        assert_eq!(&bytes[..], &[0x0F, 0x00]);
    }

    /// A command that nobody reads keeps its number, for the answer, and its
    /// bytes. Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn gm_command_without_a_layout_stays_raw() {
        let wire = Bytes::from_static(&[0x99, 0x00, 0x01, 0x02]);
        let command = GmCommand::try_from(wire.clone()).unwrap();
        assert_eq!(command.code(), 0x99);
        assert!(matches!(&command, GmCommand::Other { args, .. } if args[..] == wire[2..]));
        assert_eq!(Bytes::from(command), wire);
        assert!(GmCommand::try_from(Bytes::from_static(&[0x02])).is_err());
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn gm_commands_name_a_character_and_a_place() {
        let place = [
            0xA8, 0x61, 0x00, 0x00, 0x80, 0x3F, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40,
            0x01, 0x00,
        ];
        let to = GmPlace {
            region: 0x61A8,
            x: 1.0,
            y: 2.0,
            z: 3.0,
            world: 1,
        };
        let name = || "Abc".to_string();
        let named = |command: u8, rest: &[u8]| {
            let mut wire = vec![command, 0x00, 0x03, 0x00, b'A', b'b', b'c'];
            wire.extend_from_slice(rest);
            wire
        };
        let bare = |command: u8, rest: &[u8]| {
            let mut wire = vec![command, 0x00];
            wire.extend_from_slice(rest);
            wire
        };
        for (command, wire) in [
            (GmCommand::FindUser { name: name() }, named(0x01, &[])),
            (GmCommand::GoTown, bare(0x02, &[])),
            (GmCommand::ToTown { name: name() }, named(0x03, &[])),
            (GmCommand::WorldStatus, bare(0x04, &[])),
            (GmCommand::Stat { name: name() }, named(0x05, &[])),
            (GmCommand::MoveToUser { name: name() }, named(0x08, &[])),
            (GmCommand::Ban { name: name() }, named(0x0D, &[])),
            (GmCommand::PosTo { to }, bare(0x10, &place)),
            (
                GmCommand::RecallUser {
                    name: name(),
                    to: None,
                },
                named(0x11, &[]),
            ),
            (
                GmCommand::RecallUser {
                    name: name(),
                    to: Some(to),
                },
                named(0x11, &place),
            ),
            (
                GmCommand::MobKill {
                    unique_id: 0x0102,
                    silent: 1,
                },
                bare(0x14, &[0x02, 0x01, 0x00, 0x00, 0x01, 0x00]),
            ),
        ] {
            let bytes = Bytes::from(command.clone());
            assert_eq!(bytes, wire, "{command:?}");
            assert_eq!(GmCommand::try_from(bytes).unwrap(), command);
        }
    }

    /// Pins the recovered sub-id against the regression that motivated it:
    /// `MakeItem` was 0x06, which is **`LoadMonster`** — so every "make item"
    /// was a monster spawn one byte short of that command's own layout. The
    /// bytes below are the real `/Makeitem ITEM_EU_STAFF_11_SET_A_RARE 255`
    /// (ref 25627, equipment, so 255 is not clamped).
    #[test]
    fn gm_make_item_is_sub_command_seven() {
        let bytes: Bytes = GmCommand::MakeItem {
            ref_id: 25627,
            value: 255,
        }
        .into();
        assert_eq!(&bytes[..], &[0x07, 0x00, 0x1B, 0x64, 0x00, 0x00, 0xFF]);
        assert_eq!(
            GmCommand::try_from(bytes).unwrap(),
            GmCommand::MakeItem {
                ref_id: 25627,
                value: 255,
            }
        );
    }

    /// 0x06 is LoadMonster, and its body is 8 bytes — one more than MakeItem's,
    /// which is exactly why sending MakeItem under 0x06 under-ran it.
    #[test]
    fn gm_load_monster_owns_sub_command_six() {
        let command = GmCommand::LoadMonster {
            ref_id: 1907,
            count: 3,
            rarity: 1,
        };
        let bytes: Bytes = command.clone().into();
        assert_eq!(
            &bytes[..],
            &[0x06, 0x00, 0x73, 0x07, 0x00, 0x00, 0x03, 0x01]
        );
        assert_eq!(bytes.len(), 8);
        assert_eq!(GmCommand::try_from(bytes).unwrap(), command);
    }

    /// `Zoe` and `Zoe2` are two *commands* over one sub-id: `Zoe2` is a
    /// client-side batching wrapper, so on the wire there is nothing to tell
    /// them apart. 34 recovered builders, 33 distinct sub-ids.
    #[test]
    fn gm_zoe_is_sub_command_twelve() {
        let command = GmCommand::Zoe {
            ref_id: 1907,
            count: 200,
        };
        let bytes: Bytes = command.clone().into();
        assert_eq!(&bytes[..], &[0x0C, 0x00, 0x73, 0x07, 0x00, 0x00, 0xC8]);
        assert_eq!(bytes.len(), 7);
        assert_eq!(GmCommand::try_from(bytes).unwrap(), command);
    }

    /// The u16 after `result` is on both the ok and the fail arm: the sub-command,
    /// or why it failed.
    #[test]
    fn gm_response_decodes_the_command_echo() {
        // every body in packet_dump/0xb010.log is exactly this: ok, /invisible
        let captured = Bytes::from_static(&[0x01, 0x0E, 0x00]);
        let decoded: GmResponse = captured.clone().try_into().unwrap();
        assert!(decoded.is_success());
        assert_eq!(decoded.gm_command_id, 0x000E);
        assert_eq!(decoded.report, GmReport::default());
        assert_eq!(Bytes::from(decoded), captured);

        // a refused /makeitem is the same shape with result 2 — which is what
        // an unprivileged account is expected to answer
        let refused = Bytes::from_static(&[0x02, 0x07, 0x00]);
        let decoded: GmResponse = refused.clone().try_into().unwrap();
        assert!(!decoded.is_success());
        assert_eq!(decoded.result, GM_RESULT_FAIL);
        assert_eq!(decoded.gm_command_id, 0x0007);
        assert_eq!(Bytes::from(decoded), refused);

        // `result` alone is legal: the original reads nothing further for a
        // result it does not branch on
        let bare: GmResponse = Bytes::from_static(&[0x09]).try_into().unwrap();
        assert_eq!(bare.gm_command_id, 0);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn gm_response_reports_a_line_or_three_counts() {
        let counts = GmReport::Counts {
            characters: 2,
            others: 300,
            items: 1,
        };
        let rest = Bytes::from_static(&[0x02, 0x00, 0x68, 0x69]);
        for (wire, report) in [
            (
                &[1, 0x01, 0, 0x02, 0x00, 0x68, 0x69][..],
                GmReport::Line("hi".into()),
            ),
            (
                &[1, 0x05, 0, 0x02, 0x00, 0x68, 0x69],
                GmReport::Line("hi".into()),
            ),
            (
                &[1, 0x04, 0, 2, 0, 0, 0, 0x2C, 0x01, 0, 0, 1, 0, 0, 0],
                counts,
            ),
            (&[1, 0x19, 0, 0x02, 0x00, 0x68, 0x69], GmReport::Other(rest)),
        ] {
            let wire = Bytes::from_static(wire);
            let decoded: GmResponse = wire.clone().try_into().unwrap();
            assert_eq!(decoded.report, report);
            assert_eq!(Bytes::from(decoded), wire);
        }
        let cut = Bytes::from_static(&[1, 0x04, 0, 2, 0, 0, 0]);
        assert!(GmResponse::try_from(cut).is_err());
    }

    /// Contract case r=3 `[V original client]`: for a `result` other than 1 and
    /// 2 the original reads nothing after it, so nothing is written back either.
    #[test]
    fn gm_response_writes_no_echo_for_other_results() {
        use crate::judge::{judge, Verdict};
        assert_eq!(judge(0xB010, &[3]), Verdict::Exact);
    }

    #[test]
    fn entity_state_update_body_invisibility() {
        // kind 4 (body), value 4 = GM invisible
        let inv = EntityStateUpdate {
            unique_id: 1,
            kind: STATE_KIND_BODY,
            value: BODY_STATE_GM_INVISIBLE,
            unk_u8_00: None,
        };
        assert_eq!(inv.body_invisibility(), Some(true));
        // kind 4, value 0 = none (visible)
        let vis = EntityStateUpdate {
            unique_id: 1,
            kind: STATE_KIND_BODY,
            value: BODY_STATE_NONE,
            unk_u8_00: None,
        };
        assert_eq!(vis.body_invisibility(), Some(false));
        // non-body update
        let life = EntityStateUpdate {
            unique_id: 1,
            kind: STATE_KIND_LIFE,
            value: LIFE_STATE_DEAD,
            unk_u8_00: None,
        };
        assert_eq!(life.body_invisibility(), None);
        // ...and the raw value, which is what drawing somebody ELSE needs
        assert_eq!(inv.body_state_value(), Some(BODY_STATE_GM_INVISIBLE));
        assert_eq!(vis.body_state_value(), Some(BODY_STATE_NONE));
        assert_eq!(life.body_state_value(), None);
        // body state 1 carries one byte more, no other value does
        assert_eq!(
            crate::judge::judge(0x30BF, &[1, 0, 0, 0, STATE_KIND_BODY, 1, 9]),
            crate::judge::Verdict::Exact
        );
    }

    /// The three "you are hidden" values stay grouped for your OWN body, where
    /// they really do all mean the same thing. Pins that the finer split did
    /// not quietly change the coarse one.
    #[test]
    fn your_own_body_still_treats_all_three_alike() {
        for state in [
            BODY_STATE_GM_INVISIBLE,
            BODY_STATE_STEALTH,
            BODY_STATE_INVISIBLE,
        ] {
            assert!(body_state_is_invisible(state));
        }
        for state in [
            BODY_STATE_NONE,
            BODY_STATE_UNTOUCHABLE,
            BODY_STATE_GM_INVINCIBLE,
        ] {
            assert!(!body_state_is_invisible(state));
        }
    }

    /// 0x3057's flag is a BITMASK. Every body below is a real
    /// `packet_dump/0x3057.log` line. This replaces an earlier test that
    /// asserted the opposite (an enum, per xBot `SRTypes.cs`) — see the
    /// [`EntityBarsUpdate`] doc for why the capture now settles it: `flag=0x04`
    /// appears, and its uid is a monster whose trailing u32 tracks a burn.
    ///
    /// Note flags 3 and 5 are byte-identical in LENGTH under either reading
    /// (two u32s), so length can never distinguish them — only meaning can.
    #[test]
    fn entity_bars_update_flag_is_a_bitmask() {
        // flag=1 HP only: monster 0x1a8b5 regenerating to 350
        let wire =
            Bytes::from_static(&[0xB5, 0xA8, 0x01, 0x00, 0x10, 0x00, 0x01, 0x5E, 0x01, 0, 0]);
        let decoded = EntityBarsUpdate::try_from(wire).unwrap();
        assert_eq!((decoded.hp, decoded.mp), (Some(350), None));
        assert_eq!(decoded.bad_status, None);

        // flag=2 MP only: the local player at 1039 MP
        let wire =
            Bytes::from_static(&[0x80, 0xAB, 0x01, 0x00, 0x10, 0x00, 0x02, 0x0F, 0x04, 0, 0]);
        let decoded = EntityBarsUpdate::try_from(wire).unwrap();
        assert_eq!((decoded.hp, decoded.mp), (None, Some(1039)));

        // flag=3 = HP|MP: both present, MP after HP
        let wire = Bytes::from_static(&[
            0xB5, 0xA8, 0x01, 0x00, 0x10, 0x00, 0x03, 0xCE, 0, 0, 0, 0xEF, 0x02, 0, 0,
        ]);
        let decoded = EntityBarsUpdate::try_from(wire).unwrap();
        assert_eq!((decoded.hp, decoded.mp), (Some(206), Some(751)));

        // flag=5 = HP|BAD_STATUS: the trailing u32 is the ailment mask, NOT MP.
        // A healthy monster's is 0 — which is what every such body in the
        // corpus carries, and what the enum reading had to explain as "MP 0".
        let wire = Bytes::from_static(&[
            0x30, 0x61, 0x01, 0x00, 0x01, 0x00, 0x05, 0xBA, 0, 0, 0, 0, 0, 0, 0,
        ]);
        let decoded = EntityBarsUpdate::try_from(wire).unwrap();
        assert_eq!(decoded.unique_id, 0x16130);
        assert_eq!((decoded.hp, decoded.mp), (Some(186), None));
        assert_eq!(decoded.bad_status(), Some(BadStatus(0)));
        assert!(decoded.bad_status().unwrap().is_empty());
    }

    /// The body that settles it: `packet_dump/0x3057.log` line 447, a monster
    /// catching fire. 11 bytes, `flag=0x04`, mask `0x8` = Burn, and — because
    /// bit 3 is NOT in `BAD_STATUS_LEVELED` — no trailing level byte, which is
    /// what makes the RE-derived level rule capture-confirmed.
    ///
    /// Under the old enum reading this monster reported **MP = 8**.
    #[test]
    fn a_burning_monster_decodes_as_burn_not_as_mp() {
        let wire = Bytes::from_static(&[0xB1, 0x64, 0x02, 0x00, 0x03, 0x01, 0x04, 0x08, 0, 0, 0]);
        let decoded = EntityBarsUpdate::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.unique_id, 0x000264B1);
        assert_eq!(decoded.hp, None);
        assert_eq!(decoded.mp, None, "the mask must not be read as MP");
        let status = decoded.bad_status().expect("bad-status block");
        assert!(status.has(Ailment::Burn));
        assert_eq!(status.ailments().collect::<Vec<_>>(), vec![Ailment::Burn]);
        assert!(
            decoded.bad_status_levels.is_empty(),
            "Burn carries no level byte"
        );
        // and it round-trips byte-for-byte
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// A level-carrying bit pulls one `u8` per set `BAD_STATUS_LEVELED` bit.
    /// Synthetic — no capture has such a bit set yet, so this pins the
    /// structure the RE describes, not an observed body.
    #[test]
    fn leveled_bad_status_bits_pull_one_level_byte_each() {
        // Stun (bit 14) and Bleed (bit 11) are both in the leveled mask; Burn
        // (bit 3) is not, so a mask of all three yields exactly two levels.
        let mask = Ailment::Stun.bit() | Ailment::Bleed.bit() | Ailment::Burn.bit();
        assert_eq!((mask & BAD_STATUS_LEVELED).count_ones(), 2);
        let mut body = vec![0xB1, 0x64, 0x02, 0x00, 0x03, 0x01, 0x04];
        body.extend_from_slice(&mask.to_le_bytes());
        body.extend_from_slice(&[7, 9]);
        let wire = Bytes::from(body);
        let decoded = EntityBarsUpdate::try_from(wire.clone()).unwrap();
        assert_eq!(decoded.bad_status_levels, vec![7, 9]);
        assert_eq!(
            decoded.bad_status().unwrap().ailments().collect::<Vec<_>>(),
            vec![Ailment::Burn, Ailment::Bleed, Ailment::Stun],
            "ailments come back in bit order"
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// The level-less bits are exactly the six elemental/DoT states plus
    /// Petrify. That partition is what corroborates the SPEC bit ORDER, so if
    /// either the mask constant or the enum order drifts, this catches it.
    #[test]
    fn the_leveled_mask_matches_the_spec_bit_order() {
        let level_less: Vec<Ailment> = Ailment::ALL
            .into_iter()
            .filter(|a| a.bit() & BAD_STATUS_LEVELED == 0)
            .collect();
        assert_eq!(
            level_less,
            vec![
                Ailment::Freezing,
                Ailment::Frostbite,
                Ailment::ElectricShock,
                Ailment::Burn,
                Ailment::Poison,
                Ailment::Zombie,
                Ailment::Petrify,
            ]
        );
    }

    /// The four curses of values have the bits 17 to 20 [F OpenVSRO, e404152d5].
    #[test]
    fn the_curses_of_values_have_their_icons() {
        let curses = BadStatus(0x001E_0000).ailments();
        let icons: Vec<_> = curses.map(Ailment::icon_name).collect();
        let names = ["decay", "weakness", "powerless", "dissociation"];
        assert_eq!(icons, names.map(|name| format!("s_{name}_icon")));
    }

    #[test]
    fn motion_updates_name_the_gait() {
        // Verbatim `packet_dump/0x30bf.log` lines: uid 0x1ab9c starts walking,
        // uid 0x16130 starts running (kind 1, values 2 and 3).
        let walk = Bytes::from_static(&[0x9c, 0xab, 0x01, 0x00, 0x01, 0x02]);
        let decoded: EntityStateUpdate = walk.try_into().unwrap();
        assert_eq!(decoded.unique_id, 0x1ab9c);
        assert_eq!(decoded.motion_walking(), Some(true));

        let run = Bytes::from_static(&[0x30, 0x61, 0x01, 0x00, 0x01, 0x03]);
        let decoded: EntityStateUpdate = run.try_into().unwrap();
        assert_eq!(decoded.motion_walking(), Some(false));

        // A life-state update is not a gait, and an unobserved motion value
        // stays unanswered rather than being guessed into a gait.
        let dead = Bytes::from_static(&[0x30, 0x61, 0x01, 0x00, 0x00, 0x02]);
        let decoded: EntityStateUpdate = dead.try_into().unwrap();
        assert_eq!(decoded.motion_walking(), None);
        let unknown = Bytes::from_static(&[0x30, 0x61, 0x01, 0x00, 0x01, 0x09]);
        let decoded: EntityStateUpdate = unknown.try_into().unwrap();
        assert_eq!(decoded.motion_walking(), None);
    }

    #[test]
    fn only_0_and_4_say_whether_a_character_sits() {
        let sits = |kind, value| {
            let update = EntityStateUpdate {
                unique_id: 1,
                kind,
                value,
                unk_u8_00: None,
            };
            update.motion_sits()
        };
        assert_eq!(sits(STATE_KIND_MOTION, MOTION_STATE_SIT), Some(true));
        assert_eq!(sits(STATE_KIND_MOTION, MOTION_STATE_STAND), Some(false));
        assert_eq!(sits(STATE_KIND_MOTION, MOTION_STATE_WALK), None);
        assert_eq!(sits(STATE_KIND_LIFE, 0), None);
    }

    #[test]
    fn entity_state_update_decodes_live_captures() {
        // live 0x30bf lines: monster 0x13656 running, then dying
        let run = Bytes::from_static(&[0x56, 0x36, 0x01, 0x00, 0x01, 0x03]);
        let decoded: EntityStateUpdate = run.try_into().unwrap();
        assert_eq!(decoded.unique_id, 0x13656);
        assert_eq!(decoded.kind, STATE_KIND_MOTION);
        assert!(!decoded.is_death());

        let dead = Bytes::from_static(&[0x56, 0x36, 0x01, 0x00, 0x00, 0x02]);
        let decoded: EntityStateUpdate = dead.try_into().unwrap();
        assert!(decoded.is_death());
        assert!(!decoded.is_revive());

        // life → alive (revive): kind 0, value 1
        let alive = Bytes::from_static(&[0x56, 0x36, 0x01, 0x00, 0x00, 0x01]);
        let decoded: EntityStateUpdate = alive.try_into().unwrap();
        assert!(decoded.is_revive());
        assert!(!decoded.is_death());

        // live 0x3054 line: bare uid of the leveling entity
        let levelup = Bytes::from_static(&[0x56, 0xAF, 0x05, 0x00]);
        let decoded: EntityLevelUp = levelup.try_into().unwrap();
        assert_eq!(decoded.unique_id, 0x5AF56);
    }

    /// 0xB024 is a 6-byte body: u32 uid then u16 angle, exactly what the
    /// original's parser reads before it stops.
    ///
    /// No capture exists (`packet_dump/0xb024.log` is absent), so this fixture
    /// is built from that parser layout rather than from live bytes — the
    /// widths and their order are what it pins.
    #[test]
    fn movement_angle_decodes_the_parser_layout() {
        let body = Bytes::from_static(&[0x56, 0xAF, 0x05, 0x00, 0x00, 0x40]);
        let decoded: MovementAngleResponse = body.try_into().unwrap();
        assert_eq!(decoded.unique_id, 0x5AF56);
        // 0x4000 = a quarter turn in the 0..=u16::MAX -> 0..2pi encoding
        assert_eq!(decoded.angle, 0x4000);
    }

    /// The uid must not swallow the angle's low byte: a 6-byte body split
    /// 4+2, not 2+4 or 5+1.
    #[test]
    fn movement_angle_field_widths_do_not_overlap() {
        let body = Bytes::from_static(&[0xFF, 0xFF, 0xFF, 0xFF, 0x34, 0x12]);
        let decoded: MovementAngleResponse = body.try_into().unwrap();
        assert_eq!(decoded.unique_id, u32::MAX);
        assert_eq!(decoded.angle, 0x1234);
    }

    /// Four captured 0x7024 bodies, each one paired with the 0x7021 turn that
    /// preceded it by 6-20 ms — the pairing is why we know the two bytes are
    /// that turn's heading and not something else.
    ///
    /// `f8d8`/`4ac0` are from `proxy-local/c2s`, `d1d0`/`dcce` from the
    /// 2026-09-29 `S2-progress` capture. Re-encoding has to reproduce them
    /// byte for byte: a decoder that read one byte, or read big-endian, would
    /// still "work" on a 2-byte body.
    #[test]
    fn movement_angle_request_round_trips_captured_bodies() {
        for (wire, angle) in [
            ([0xF8, 0xD8], 0xD8F8u16),
            ([0x4A, 0xC0], 0xC04A),
            ([0xD1, 0xD0], 0xD0D1),
            ([0xDC, 0xCE], 0xCEDC),
        ] {
            let body = Bytes::copy_from_slice(&wire);
            let decoded: MovementAngleRequest = body.clone().try_into().unwrap();
            assert_eq!(decoded.angle, angle);
            assert_eq!(Bytes::from(decoded), body);
        }
    }

    /// 0x3080 S->C: `{type, uid}`, plus a party-only `setup` byte and an
    /// academy-only string. The discriminator is `SRTypes.PlayerPetition`.
    #[test]
    fn a_petition_decodes() {
        // exchange (1), uid 0x0001_60AA, no setup byte
        let body = Bytes::from_static(&[0x01, 0xAA, 0x60, 0x01, 0x00]);
        let p = InvitePetition::try_from(body).unwrap();
        assert_eq!(p.petition, PETITION_EXCHANGE);
        assert_eq!(p.unique_id, 0x0001_60AA);
        assert_eq!(p.setup, None, "only party petitions carry setup");
        assert!(!p.is_party());

        // the academy petition (9) carries a string behind the uid
        let academy = [0x09, 0xAA, 0x60, 0x01, 0x00, 0x02, 0x00, b'A', b'x'];
        assert_eq!(
            crate::judge::judge(0x3080, &academy),
            crate::judge::Verdict::Exact
        );
    }

    /// Witness: only OpenVSRO, `[F OpenVSRO, e404152d5]`; no capture has one.
    #[test]
    fn a_party_is_asked_into_the_world_of_its_quest() {
        let head = [7, 0x2A, 0, 0, 0, 5, 0, 0, 0, 6, 0, 0, 0, 0, 2, 1];
        let times = [0xE0, 0x39, 0x13, 0, 0x60, 0xEA, 0, 0];
        let members = [2, 0, 5, 0, 0, 0, 9, 0, 0, 0];
        let wire = [&head[..], &times, &members].concat();
        let petition = InvitePetition::try_from(Bytes::from(wire.clone())).unwrap();
        let order = InstanceOrder {
            leader: 5,
            kind: 6,
            subject: 0,
            entry: 2,
            unk_u8_0d: 1,
            open: 21 * 60_000,
            empty: 60_000,
            members: vec![5, 9],
        };
        let expected = InvitePetition {
            instance: Some(order),
            ..InvitePetition::new(PETITION_INSTANCE, 0x2A)
        };
        assert_eq!(petition, expected);
        assert_eq!(Bytes::from(petition), wire);
    }

    /// The party arms carry the extra `setup` byte; capacity is 8 when
    /// EXP_SHARED is set, else 4.
    #[test]
    fn a_party_petition_carries_its_setup_flags() {
        let body = Bytes::from_static(&[0x03, 0x01, 0x00, 0x00, 0x00, 0x05]);
        let p = InvitePetition::try_from(body).unwrap();
        assert_eq!(p.petition, PETITION_PARTY_INVITATION);
        assert!(p.is_party());
        let setup = p.setup.expect("party petitions carry setup");
        assert_eq!(setup & PARTY_SETUP_EXP_SHARED, PARTY_SETUP_EXP_SHARED);
        assert_eq!(
            setup & PARTY_SETUP_ANYONE_CAN_INVITE,
            PARTY_SETUP_ANYONE_CAN_INVITE
        );
        assert_eq!(setup & PARTY_SETUP_ITEM_SHARED, 0);
    }

    /// A truncated party tail must not fail the whole decode - the petition
    /// type and uid are still usable.
    #[test]
    fn a_party_petition_without_its_setup_byte_still_decodes() {
        let body = Bytes::from_static(&[0x02, 0x01, 0x00, 0x00, 0x00]);
        let p = InvitePetition::try_from(body).unwrap();
        assert_eq!(p.petition, PETITION_PARTY_CREATION);
        assert_eq!(p.setup, None);
    }

    /// C->S on the same opcode: the answer carries no echoed id or type; the
    /// server correlates by session. A party decline carries the code of its
    /// petition.
    #[test]
    fn invite_responses_have_the_original_bytes() {
        for (response, wire) in [
            (InviteResponse::ACCEPT, &[0x01, 0x01][..]),
            (InviteResponse::DECLINE, &[0x01, 0x00]),
            (
                InviteResponse::decline_party(PARTY_CREATION_REFUSED),
                &[0x02, 0x0C, 0x2C],
            ),
            (
                InviteResponse::decline_party(PARTY_JOIN_REFUSED),
                &[0x02, 0x17, 0x2C],
            ),
        ] {
            let (opcode, body) = crate::Packet::from(response).into_serialize();
            assert_eq!((opcode, &body[..]), (0x3080, wire));
            assert_eq!(InviteResponse::try_from(body).unwrap(), response);
        }
    }

    /// `01` and any answer byte decodes with the byte kept, and any other
    /// result byte with its code, as the original's server reads them
    /// [F OpenVSRO, 3fd41c714]; the client sends none of these.
    #[test]
    fn any_answer_byte_or_result_decodes() {
        let refusal = InviteResponse::Refusal {
            result: 0,
            code: 0x2C0C,
        };
        for (body, answer) in [
            (&[0x01, 0x02][..], InviteResponse::Answer(2)),
            (&[0x00, 0x0C, 0x2C], refusal),
        ] {
            let decoded = InviteResponse::try_from(Bytes::copy_from_slice(body)).unwrap();
            assert_eq!(decoded, answer);
            assert_eq!(&Bytes::from(decoded)[..], body);
        }
        // a result without its answer byte or its code is cut off
        for body in [&[0x01][..], &[0x02, 0x0C]] {
            assert!(InviteResponse::try_from(Bytes::copy_from_slice(body)).is_err());
        }
    }

    /// The four funnel requests are a bare target uid.
    #[test]
    fn the_invite_funnels_are_a_bare_uid() {
        let uid = 0x0001_60AA;
        let party: Bytes = PartyInviteRequest { unique_id: uid }.into();
        assert_eq!(&party[..], &[0xAA, 0x60, 0x01, 0x00]);
        let exchange: Bytes = ExchangeInviteRequest { unique_id: uid }.into();
        assert_eq!(&exchange[..], &party[..]);
        let guild: Bytes = GuildInviteRequest { unique_id: uid }.into();
        assert_eq!(&guild[..], &party[..]);
        let academy: Bytes = AcademyInviteRequest { unique_id: uid }.into();
        assert_eq!(&academy[..], &party[..]);
    }

    /// 0xB081 inviter-side ack: the result byte selects the tail, so the
    /// refused case is three bytes and must decode as such — reading it as the
    /// success layout is how a refused invite used to look like a broken
    /// packet.
    #[test]
    fn the_exchange_ack_decodes_both_tails() {
        let raised = Bytes::from_static(&[0x01, 0xAA, 0x60, 0x01, 0x00]);
        let ack: ExchangeInviteResponse = raised.clone().try_into().unwrap();
        assert_eq!(
            ack,
            ExchangeInviteResponse::Accepted {
                unique_id: 0x0001_60AA
            }
        );
        assert_eq!(Bytes::from(ack), raised);

        let refused = Bytes::from_static(&[0x02, 0x0C, 0x2C]);
        let ack: ExchangeInviteResponse = refused.clone().try_into().unwrap();
        assert_eq!(ack, ExchangeInviteResponse::Refused { error: 0x2C0C });
        assert_eq!(Bytes::from(ack), refused);

        // any other result is the whole frame: the code follows 2 only
        let other = Bytes::from_static(&[0x03]);
        let ack: ExchangeInviteResponse = other.clone().try_into().unwrap();
        assert_eq!(ack, ExchangeInviteResponse::Other(3));
        assert_eq!(Bytes::from(ack), other);

        // a body that stops inside its tail is an error, not a silent zero
        assert!(ExchangeInviteResponse::try_from(Bytes::from_static(&[0x01, 0x00])).is_err());
        assert!(ExchangeInviteResponse::try_from(Bytes::new()).is_err());
    }

    /// Real `packet_dump/0x3011.log` lines. All three captured samples are the
    /// same single byte `04`, and the original's parser reads exactly one byte.
    #[test]
    fn character_died_decodes_live_capture() {
        let body = Bytes::from_static(&[0x04]);
        let decoded: CharacterDied = body.try_into().unwrap();
        assert_eq!(decoded.death_cause, CharacterDied::MONSTER);
        for cause in [0x00u8, 0x01, 0x7F, 0xFF] {
            let raw = Bytes::copy_from_slice(&[cause]);
            let decoded: CharacterDied = raw.try_into().unwrap();
            assert_eq!(decoded.death_cause, cause);
        }
    }

    /// The first line of `packet_dump/0x304d.log`: `aa600100`.
    #[test]
    fn drop_unlocked_decodes_live_capture() {
        let body = Bytes::from_static(&[0xAA, 0x60, 0x01, 0x00]);
        let decoded: DropUnlocked = body.try_into().unwrap();
        assert_eq!(decoded.unique_id, 0x0001_60AA);
        assert_eq!(decoded.unique_id, 90282);
    }

    #[test]
    fn receive_experience_decodes_live_capture() {
        // real packet_dump/0x3056.log line: kill grants 23 exp, 119 sp-exp
        let wire = Bytes::from_static(&[
            0xA8, 0x47, 0x01, 0x00, 0x17, 0, 0, 0, 0, 0, 0, 0, 0x77, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        let decoded: ReceiveExperience = wire.clone().try_into().unwrap();
        assert_eq!(decoded.exp_origin, 0x147A8);
        assert_eq!(decoded.experience, 23);
        assert_eq!(decoded.sp_exp, 119);
        assert_eq!(decoded.stat_points, None);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);

        // level-up: trailing u16 is the total stat points (here 12 = level 5)
        let wire = Bytes::from_static(&[
            1, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0,
        ]);
        let decoded: ReceiveExperience = wire.try_into().unwrap();
        assert_eq!(decoded.stat_points, Some(12));
    }

    /// A captured level-up (`packet_dump/0x3056.log`, 2026-08-12): 23 exp,
    /// 119 sp-exp and 3 free stat points; it writes back as read.
    #[test]
    fn receive_experience_reads_a_captured_level_up() {
        let wire = Bytes::from_static(&[
            0xC0, 0x2A, 0x01, 0x00, 0x17, 0, 0, 0, 0, 0, 0, 0, 0x77, 0, 0, 0, 0, 0, 0, 0, 0, 0x03,
            0x00,
        ]);
        let decoded: ReceiveExperience = wire.clone().try_into().unwrap();
        assert_eq!(decoded.stat_points, Some(3));
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    /// Flags 0x11 bring both optional parts, read in the original's order
    /// before the stat points: a u32, then a character id and a size.
    #[test]
    fn receive_experience_reads_both_flagged_parts_before_the_stat_points() {
        let gain = ReceiveExperience {
            exp_origin: 7,
            experience: 100,
            sp_exp: 50,
            flags: 0x11,
            cumulated: Some(0x0A0B_0C0D),
            accumulated: Some((0x0102_0304, 0x0506_0708)),
            stat_points: Some(9),
        };
        let wire: Bytes = gain.clone().into();
        assert_eq!(wire.len(), 21 + 4 + 8 + 2);
        assert_eq!(&wire[21..25], &[0x0D, 0x0C, 0x0B, 0x0A]);
        assert_eq!(&wire[25..33], &[4, 3, 2, 1, 8, 7, 6, 5]);
        assert_eq!(ReceiveExperience::try_from(wire).unwrap(), gain);
    }

    /// One byte left after the flagged parts is neither form the original
    /// reads.
    #[test]
    fn receive_experience_refuses_a_stray_byte() {
        let mut wire = vec![0u8; 21];
        wire.push(0x03);
        assert!(ReceiveExperience::try_from(Bytes::from(wire)).is_err());
    }

    /// The captured state board (`packet_dump/0x30d2.log`, 11 frames): empty,
    /// and it writes back as read.
    #[test]
    fn a_state_board_reads_the_captured_empty_board() {
        let wire = Bytes::from_static(&[0, 0, 0, 0]);
        let board = StateBoard::try_from(wire.clone()).unwrap();
        assert_eq!(board, StateBoard::default());
        assert_eq!(Bytes::from(board), wire);
    }

    /// Bits 0 and 5 bring two slots, read lowest first.
    #[test]
    fn a_state_board_reads_its_slots_in_bit_order() {
        let slot = |index, lasts, elapsed, strength| StateSlot {
            index,
            lasts,
            elapsed,
            strength,
        };
        let board = StateBoard {
            slots: vec![slot(0, 7, 1, 2), slot(5, 0x0102_0304, 3, 4)],
        };
        let wire = Bytes::from(board.clone());
        assert_eq!(&wire[..4], &[0x21, 0, 0, 0]);
        assert_eq!(wire.len(), 4 + 2 * 8);
        assert_eq!(StateBoard::try_from(wire).unwrap(), board);
    }

    /// A set bit without its slot is no board.
    #[test]
    fn a_state_board_refuses_a_missing_slot() {
        assert!(StateBoard::try_from(Bytes::from_static(&[1, 0, 0, 0])).is_err());
    }

    /// 0x705A in the original's shapes: kind 1 alone (the original client's
    /// captured 5 bytes), kind 2 with a u32 destination, kinds 3 and 5 with a
    /// byte. Each reads to its end and writes back as read.
    #[test]
    fn a_teleport_request_carries_what_its_kind_brings() {
        let request = |kind, destination_id, extra| TeleportRequest {
            npc_unique_id: 9,
            kind,
            destination_id,
            extra,
        };
        let cases: [(&[u8], TeleportRequest); 4] = [
            (&[9, 0, 0, 0, 1], request(1, None, None)),
            (&[9, 0, 0, 0, 2, 0x2A, 0, 0, 0], request(2, Some(42), None)),
            (&[9, 0, 0, 0, 3, 7], request(3, None, Some(7))),
            (&[9, 0, 0, 0, 5, 1], request(5, None, Some(1))),
        ];
        for (wire, expected) in cases {
            let wire = Bytes::copy_from_slice(wire);
            assert_eq!(TeleportRequest::try_from(wire.clone()).unwrap(), expected);
            let back: Bytes = expected.into();
            assert_eq!(back, wire);
        }
    }

    #[test]
    fn receive_experience_death_penalty_is_negative() {
        // real packet_dump/0x3056.log death line (09:45:51.937Z): the EXP
        // penalty arrives as a negative i64 on the player's own uid. Read as
        // u64 this is 18446744073709548381, which saturated the underbar's
        // exp offset and walked the level to the leveldata maximum (#306).
        let wire = Bytes::from_static(&[
            0x80, 0xAB, 0x01, 0x00, 0x5D, 0xF3, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0,
            0, 0, 0, 0,
        ]);
        let decoded: ReceiveExperience = wire.clone().try_into().unwrap();
        assert_eq!(decoded.exp_origin, 0x1AB80);
        assert_eq!(decoded.experience, -3235);
        assert_eq!(decoded.sp_exp, 0);
        assert_eq!(decoded.stat_points, None);
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }

    #[test]
    fn object_action_update_unknown_shapes_keep_raw_tail() {
        for wire in [
            // truncated success body
            Bytes::from_static(&[1, 0, 0x30, 5]),
            // success with trailing garbage after kind=none
            Bytes::from_static(&[
                1, 0, 0x30, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0, 0xAA,
            ]),
            // unknown result byte
            Bytes::from_static(&[9, 1, 2, 3]),
        ] {
            let decoded: ObjectActionUpdate = wire.clone().try_into().unwrap();
            assert!(
                matches!(decoded, ObjectActionUpdate::Unknown { .. }),
                "{wire:?}"
            );
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
    }

    #[test]
    fn character_data_is_raw_passthrough() {
        let body = Bytes::from_static(&[1, 2, 3, 4, 5]);
        let packet: CharacterDataBody = body.clone().try_into().unwrap();
        assert_eq!(packet.raw, body);
        let back: Bytes = packet.into();
        assert_eq!(back, body);
    }

    #[test]
    fn empty_packets_serialize_empty() {
        let bytes: Bytes = GameReady.into();
        assert!(bytes.is_empty());
        let _decoded: GameReady = Bytes::new().try_into().unwrap();
    }

    #[test]
    fn movement_request_overworld_uses_shorts() {
        let req = MovementRequest::ToLocation {
            region: 0x60A8,
            x: 10580,
            y: -77,
            z: 14260,
        };
        let bytes: Bytes = req.clone().into();
        // kind(1) + region(u16) + 3× i16
        assert_eq!(bytes.len(), 1 + 2 + 6);
        assert_eq!(bytes[0], 1);
        let decoded: MovementRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, req);
    }

    /// 79 of 4,172 captured `0x7021` bodies name a direction, 55 of them from
    /// the original client, and every one reads `00 01 <u16>`. The most frequent
    /// body in the corpus is the first case.
    #[test]
    fn movement_request_in_a_direction_is_the_four_byte_form() {
        for (wire, angle) in [
            (Bytes::from_static(&[0x00, 0x01, 0xdc, 0xce]), 52956u16),
            (Bytes::from_static(&[0x00, 0x01, 0x24, 0xc0]), 49188),
            (Bytes::from_static(&[0x00, 0x01, 0xae, 0x59]), 22958),
        ] {
            let decoded: MovementRequest = wire.clone().try_into().unwrap();
            assert_eq!(decoded, MovementRequest::ToAngle { angle });
            let back: Bytes = decoded.into();
            assert_eq!(back, wire);
        }
    }

    #[test]
    fn movement_request_dungeon_uses_ints() {
        let req = MovementRequest::ToLocation {
            region: 0x8001,
            x: 123456,
            y: -7,
            z: 654321,
        };
        let bytes: Bytes = req.clone().into();
        // kind(1) + region(u16) + 3× i32
        assert_eq!(bytes.len(), 1 + 2 + 12);
        let decoded: MovementRequest = bytes.try_into().unwrap();
        assert_eq!(decoded, req);
    }

    #[test]
    fn movement_response_destination_roundtrips() {
        let resp = MovementResponse {
            unique_id: 352808,
            has_destination: true,
            region: 0x60A8,
            x: 10580,
            y: -77,
            z: 14260,
            ..Default::default()
        };
        let bytes: Bytes = resp.clone().into();
        let decoded: MovementResponse = bytes.try_into().unwrap();
        assert_eq!(decoded, resp);
    }

    /// Who goes in a direction, and who stands and looks there.
    ///
    /// Witness: the vSRO server, `S2-progress/0xb021.log` 09:45:28.373, and
    /// another server for the second, `aktiv1/0xb021.log` 14:10:56.533. That one
    /// writes the place in whole units.
    #[test]
    fn a_direction_comes_with_the_place_it_starts_from() {
        for (wire, unique_id, angle, moving, region, [x, y, z]) in [
            (
                [
                    0xC7, 0x05, 0x00, 0x00, 0x00, 0x01, 0xD1, 0xD0, 0x01, 0xA9, 0x5E, 0x7D, 0x29,
                    0xCB, 0xA4, 0xC5, 0xC3, 0x6B, 0x08,
                ],
                1479,
                0xD0D1,
                true,
                0x5EA9,
                [1062.1, -395.28745, 215.5],
            ),
            (
                [
                    0x03, 0x20, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xBF, 0x01, 0xA8, 0x61, 0xC9, 0x03,
                    0x00, 0x00, 0x00, 0x00, 0x71, 0x01,
                ],
                8195,
                0xBFFF,
                false,
                0x61A8,
                [96.9, 0.0, 36.9],
            ),
        ] {
            let wire = Bytes::copy_from_slice(&wire);
            let told = MovementResponse {
                unique_id,
                angle,
                moving,
                source: Some(MovementSource { region, x, y, z }),
                ..Default::default()
            };
            assert_eq!(MovementResponse::try_from(wire.clone()).unwrap(), told);
            assert_eq!(Bytes::from(told), wire);
        }
    }

    #[test]
    fn movement_response_short_body_fails_safe() {
        for len in 0..4 {
            let bytes = Bytes::copy_from_slice(&[0u8; 4][..len]);
            assert!(MovementResponse::try_from(bytes).is_err());
        }
    }

    #[test]
    fn logout_response_success_carries_countdown_and_mode() {
        let ok = LogoutResponse {
            result: 1,
            countdown: Some(5),
            mode: Some(LOGOUT_MODE_RESTART),
            error: None,
        };
        let bytes: Bytes = ok.clone().into();
        // result + countdown + mode, no error, no presence flags
        assert_eq!(&bytes[..], &[1, 5, LOGOUT_MODE_RESTART]);
        let decoded: LogoutResponse = bytes.try_into().unwrap();
        assert_eq!(decoded.countdown, Some(5));
        assert_eq!(decoded.mode, Some(LOGOUT_MODE_RESTART));
        assert_eq!(decoded.error, None);
    }

    #[test]
    fn movement_position_update_roundtrips() {
        let p = MovementPositionUpdate {
            unique_id: 352808,
            region: 0x60A8,
            x: 1058.0,
            y: -7.68,
            z: 1426.0,
            heading: 12268,
        };
        let bytes: Bytes = p.clone().into();
        // u32 + u16 + 3×f32 + u16
        assert_eq!(bytes.len(), 4 + 2 + 12 + 2);
        let decoded: MovementPositionUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_place_on_the_way_names_the_entity_last() {
        let place = EntityPositionUpdate {
            region: 0x60A8,
            x: 1058.0,
            y: -8.0,
            z: 1426.0,
            heading: 0x4000,
            unique_id: 0x0A0B_0C0D,
        };
        let coords = [1058.0_f32, -8.0, 1426.0].map(f32::to_le_bytes).concat();
        let wire = [
            &[0xA8, 0x60][..],
            &coords,
            &[0x00, 0x40, 0x0D, 0x0C, 0x0B, 0x0A],
        ]
        .concat();
        assert_eq!(Bytes::from(place.clone()), wire);
        let read = EntityPositionUpdate::try_from(Bytes::from(wire)).unwrap();
        assert_eq!(read, place);
    }

    #[test]
    fn entity_speed_update_roundtrips() {
        let p = EntitySpeedUpdate {
            unique_id: 352808,
            walk_speed: 16.0,
            run_speed: 50.0,
        };
        let bytes: Bytes = p.clone().into();
        // u32 + 2×f32
        assert_eq!(bytes.len(), 4 + 8);
        let decoded: EntitySpeedUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_link_is_told_to_its_caster() {
        let link = LinkAdd {
            ref_skill_id: 8527,
            buff_instance_id: 3,
            partner: 352808,
            partner_name: "Near".into(),
        };
        let bytes: Bytes = link.into();
        let head = [0x4F, 0x21, 0, 0, 3, 0, 0, 0, 0x28, 0x62, 0x05, 0, 4, 0];
        assert_eq!(bytes[..], [&head[..], b"Near"].concat());
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_part_of_the_damage_is_told_hit_by_hit() {
        let body = [
            1, 2, 0, 0, 0, 0x80, 0x28, 0x62, 0x05, 0, 2, 7, 0, 0, 1, 0, 1,
        ];
        let event = SkillEvent::Damage {
            ref_skill_id: 2,
            killing_blow: true,
            target: 352808,
            damage: vec![7, 65_537],
        };
        assert_eq!(Bytes::from(event.clone())[..], body);
        let read = SkillEvent::try_from(Bytes::copy_from_slice(&body));
        assert_eq!(read.unwrap(), event);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_turn_of_a_skill_is_told_like_a_hit() {
        let body = [
            2, 0x28, 0x62, 0x05, 0, 0xA5, 0x29, 0, 0, 1, 1, 0x0C, 0xC4, 0, 0, 0, 1, 0x97, 0, 0, 0,
            0, 0, 0,
        ];
        let event = SkillEvent::try_from(Bytes::copy_from_slice(&body)).unwrap();
        let SkillEvent::Pulse {
            source,
            ref_skill_id,
            damage,
        } = &event
        else {
            panic!("{event:?}");
        };
        assert_eq!((*source, *ref_skill_id), (352808, 10661));
        let hit = &damage.entities[0];
        let value = hit.hits[0].value().unwrap();
        assert_eq!((hit.target, value.amount), (0xC40C, 151));
        assert_eq!(Bytes::from(event)[..], body);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_trap_tells_whom_it_hits() {
        let body = [
            3, 0x28, 0x62, 0x05, 0, 1, 1, 0x0C, 0xC4, 0, 0, 0, 1, 0x97, 0, 0, 0, 0, 0, 0,
        ];
        let event = SkillEvent::try_from(Bytes::copy_from_slice(&body)).unwrap();
        let SkillEvent::Object { object, damage } = &event else {
            panic!("{event:?}");
        };
        assert_eq!((*object, damage.entities[0].target), (352808, 0xC40C));
        assert_eq!(Bytes::from(event)[..], body);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture.
    #[test]
    fn a_frostbite_makes_actions_last_twice_as_long() {
        let update = EntityHwanSpeedUpdate {
            unique_id: 352808,
            hwan_speed: 200.0,
        };
        let bytes: Bytes = update.into();
        assert_eq!(bytes[..], [0x28, 0x62, 0x05, 0, 0, 0, 0x48, 0x43]);
    }

    #[test]
    fn group_spawn_begin_roundtrips() {
        let begin = GroupEntitySpawnBegin {
            kind: GROUP_SPAWN,
            count: 3,
        };
        let bytes: Bytes = begin.clone().into();
        // kind(u8) + count(u16 LE)
        assert_eq!(&bytes[..], &[GROUP_SPAWN, 0x03, 0x00]);
        let decoded: GroupEntitySpawnBegin = bytes.try_into().unwrap();
        assert_eq!(decoded.kind, GROUP_SPAWN);
        assert_eq!(decoded.count, 3);
    }

    #[test]
    fn group_spawn_begin_ignores_trailing_bytes() {
        // Some servers append "unknown" fields after count; decode must not fail.
        let body = Bytes::from_static(&[GROUP_DESPAWN, 0x02, 0x00, 0xAA, 0xBB, 0xCC]);
        let decoded: GroupEntitySpawnBegin = body.try_into().unwrap();
        assert_eq!(decoded.kind, GROUP_DESPAWN);
        assert_eq!(decoded.count, 2);
    }

    #[test]
    fn group_spawn_data_is_raw_passthrough() {
        let body = Bytes::from_static(&[9, 8, 7, 6, 5, 4]);
        let packet: GroupEntitySpawnData = body.clone().try_into().unwrap();
        assert_eq!(packet.raw, body);
        let back: Bytes = packet.into();
        assert_eq!(back, body);
    }

    #[test]
    fn single_spawn_is_raw_passthrough() {
        let body = Bytes::from_static(&[1, 2, 3, 4, 5, 6, 7]);
        let packet: SingleEntitySpawn = body.clone().try_into().unwrap();
        assert_eq!(packet.raw, body);
        let back: Bytes = packet.into();
        assert_eq!(back, body);
    }

    #[test]
    fn single_despawn_roundtrips() {
        let p = SingleEntityDespawn { unique_id: 352808 };
        let bytes: Bytes = p.clone().into();
        assert_eq!(&bytes[..], &[0x28, 0x62, 0x05, 0x00]);
        let decoded: SingleEntityDespawn = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    #[test]
    fn group_spawn_end_serializes_empty() {
        let bytes: Bytes = GroupEntitySpawnEnd.into();
        assert!(bytes.is_empty());
        let _decoded: GroupEntitySpawnEnd = Bytes::new().try_into().unwrap();
    }

    #[test]
    fn entity_bars_update_hp_only() {
        let p = EntityBarsUpdate {
            unique_id: 352808,
            source: BARS_SOURCE_DAMAGE,
            flag: BARS_FLAG_HP,
            hp: Some(231),
            mp: None,
            unknown16: None,
            bad_status: None,
            bad_status_levels: Vec::new(),
        };
        let bytes: Bytes = p.clone().into();
        // u32 + u16 + u8 + u32, no MP field on the wire
        assert_eq!(
            &bytes[..],
            &[0x28, 0x62, 0x05, 0x00, 0x01, 0x00, 0x01, 231, 0x00, 0x00, 0x00]
        );
        let decoded: EntityBarsUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    #[test]
    fn entity_bars_update_both_orders_hp_before_mp() {
        let p = EntityBarsUpdate {
            unique_id: 1,
            source: BARS_SOURCE_REGEN,
            flag: BARS_FLAG_HP | BARS_FLAG_MP,
            hp: Some(0x11223344),
            mp: Some(0x55667788),
            unknown16: None,
            bad_status: None,
            bad_status_levels: Vec::new(),
        };
        let bytes: Bytes = p.clone().into();
        assert_eq!(bytes.len(), 4 + 2 + 1 + 4 + 4);
        assert_eq!(&bytes[7..11], &[0x44, 0x33, 0x22, 0x11]); // HP first
        let decoded: EntityBarsUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    /// The `0x08` block is read BEFORE the `0x04` one — the binary's order,
    /// not bit order. A body carrying both pins that, since swapping them
    /// would still consume the same byte count and silently mis-slice.
    #[test]
    fn entity_bars_update_reads_the_unknown16_block_before_bad_status() {
        let p = EntityBarsUpdate {
            unique_id: 1,
            source: BARS_SOURCE_DAMAGE,
            flag: BARS_FLAG_HP | BARS_FLAG_BAD_STATUS | BARS_FLAG_UNKNOWN16,
            hp: Some(0x11223344),
            mp: None,
            unknown16: Some(0xBEEF),
            bad_status: Some(Ailment::Burn.bit()),
            bad_status_levels: Vec::new(),
        };
        let bytes: Bytes = p.clone().into();
        assert_eq!(&bytes[11..13], &[0xEF, 0xBE], "the u16 comes first");
        let decoded: EntityBarsUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    /// A truncated level tail must not lose the mask that names the ailments:
    /// the level rule is RE-derived and only its no-level case is captured, so
    /// a short body yields fewer levels rather than failing the whole decode.
    #[test]
    fn a_short_level_tail_keeps_the_mask() {
        let mask = Ailment::Stun.bit() | Ailment::Bleed.bit();
        let mut body = vec![0x01, 0x00, 0x00, 0x00, 0x01, 0x00, BARS_FLAG_BAD_STATUS];
        body.extend_from_slice(&mask.to_le_bytes());
        body.push(3); // only one of the two expected level bytes
        let decoded: EntityBarsUpdate = Bytes::from(body).try_into().unwrap();
        assert_eq!(decoded.bad_status(), Some(BadStatus(mask)));
        assert_eq!(decoded.bad_status_levels, vec![3]);
    }

    #[test]
    fn character_points_berserk_roundtrips() {
        let p = CharacterPointsUpdate::Berserk {
            amount: 5,
            source: 352808,
        };
        let bytes: Bytes = p.clone().into();
        // discriminator u8 + amount u8 + source u32
        assert_eq!(&bytes[..], &[4, 5, 0x28, 0x62, 0x05, 0x00]);
        let decoded: CharacterPointsUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    /// The kinds the original reads besides the four named ones: 16 carries
    /// a u32, any other kind (5, 17) nothing. Each frame round-trips whole.
    #[test]
    fn character_points_kind16_and_other_kinds_read_as_the_original() {
        for (body, want) in [
            (
                &[16, 0x01, 0x02, 0x03, 0x04][..],
                CharacterPointsUpdate::Kind16 { value: 0x0403_0201 },
            ),
            (&[5][..], CharacterPointsUpdate::Other { kind: 5 }),
            (&[17][..], CharacterPointsUpdate::Other { kind: 17 }),
        ] {
            let decoded = CharacterPointsUpdate::try_from(Bytes::copy_from_slice(body)).unwrap();
            assert_eq!(decoded, want);
            assert_eq!(decoded.byte_size(), body.len());
            let back: Bytes = decoded.into();
            assert_eq!(back.as_ref(), body);
        }
    }

    #[test]
    fn character_points_gold_roundtrips() {
        let p = CharacterPointsUpdate::Gold {
            amount: 123_456_789,
            display: 1,
        };
        let bytes: Bytes = p.clone().into();
        assert_eq!(bytes.len(), 1 + 8 + 1);
        let decoded: CharacterPointsUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded, p);
    }

    #[test]
    fn character_stats_update_is_36_bytes() {
        let p = CharacterStatsUpdate {
            phys_attack_min: 10,
            phys_attack_max: 14,
            mag_attack_min: 20,
            mag_attack_max: 26,
            phys_defense: 8,
            mag_defense: 9,
            hit_rate: 25,
            parry_rate: 17,
            max_hp: 244,
            max_mp: 244,
            strength: 21,
            intelligence: 22,
        };
        let bytes: Bytes = p.clone().into();
        assert_eq!(bytes.len(), 36);
        let decoded: CharacterStatsUpdate = bytes.try_into().unwrap();
        assert_eq!(decoded.max_hp, 244);
        assert_eq!(decoded.max_mp, 244);
        assert_eq!(decoded, p);
    }

    #[test]
    fn logout_response_error_carries_code() {
        let err = LogoutResponse {
            result: 2,
            countdown: None,
            mode: None,
            error: Some(LOGOUT_ERROR_IN_BATTLE),
        };
        let bytes: Bytes = err.into();
        assert_eq!(&bytes[..], &[2, 0x01, 0x08]); // result + u16 LE
        let decoded: LogoutResponse = bytes.try_into().unwrap();
        assert_eq!(decoded.error, Some(LOGOUT_ERROR_IN_BATTLE));
        assert_eq!(decoded.countdown, None);
    }

    // --- Captured world-join server pushes (live vSRO 1.188, PR #179) --------

    #[test]
    fn silk_update_decodes_captured_body() {
        // packet_dump/0x3153.log: F4 CB 9A 3B 50 C3 00 00 00 00 00 00
        let body = Bytes::from_static(&[
            0xF4, 0xCB, 0x9A, 0x3B, // own = 1_000_000_500
            0x50, 0xC3, 0x00, 0x00, // gift = 50_000
            0x00, 0x00, 0x00, 0x00, // point = 0
        ]);
        let decoded: SilkUpdate = body.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            SilkUpdate {
                own: 1_000_000_500,
                gift: 50_000,
                point: 0,
            }
        );
        let reencoded: Bytes = decoded.into();
        assert_eq!(reencoded, body);
    }

    #[test]
    fn weather_update_decodes_captured_body() {
        // packet_dump/0x3809.log: 01 B4
        let body = Bytes::from_static(&[0x01, 0xB4]);
        let decoded: WeatherUpdate = body.clone().try_into().unwrap();
        assert_eq!(
            decoded,
            WeatherUpdate {
                weather_type: 1,
                intensity: 180,
            }
        );
        let reencoded: Bytes = decoded.into();
        assert_eq!(reencoded, body);
    }

    /// A one-byte weather body must FAIL, because the original dies on it.
    ///
    /// Measured, both sides. `sro_proxy --replace-s2c 3809:probeB.hex` feeds a
    /// single `0x01` where the body is two bytes; v1.188 (`sro_client.exe`,
    /// display "Ver 1.208", Windows 10.0 build 19045) then dies with
    /// `0xc0000005 ACCESS_VIOLATION`, **writing to `0x00000000`** — minidumps
    /// `capture-orig/probeA.dmp`
    /// and `probeA2.dmp`, bit-identical in EIP and access kind, so the probe
    /// reproduces.
    ///
    /// Same shape as the login half (`login::tests::
    /// a_refusal_without_its_counters_is_refused_not_trusted`): read a field
    /// the body does not carry, write through the
    /// resulting null. **Stated deviation (ADR-0009):** we refuse the frame.
    /// The three-byte case is in the same test because the same experiment
    /// fed it (`probeA.hex` = `01b400`) and a reader that accepts trailing
    /// garbage is the other half of the same defect.
    #[test]
    fn a_short_weather_body_is_refused() {
        assert!(
            WeatherUpdate::try_from(Bytes::from_static(&[0x01])).is_err(),
            "one byte is not a weather body"
        );
        // the good case still decodes — the guard costs the live path nothing
        assert!(WeatherUpdate::try_from(Bytes::from_static(&[0x01, 0xB4])).is_ok());
    }

    #[test]
    fn character_finished_decodes_two_empty_lists() {
        // packet_dump/0x3077.log: 00 00 (no item + no skill cooldowns)
        let body = Bytes::from_static(&[0x00, 0x00]);
        let decoded: CharacterFinished = body.clone().try_into().unwrap();
        assert_eq!(decoded.item_cooldown_count, 0);
        assert_eq!(decoded.skill_cooldown_count, 0);
        assert!(decoded.item_cooldowns.is_empty());
        assert!(decoded.skill_cooldowns.is_empty());
        let reencoded: Bytes = decoded.into();
        assert_eq!(reencoded, body);
    }

    // --- Server notice push (0x300C) — real packet_dump bytes (#267) ---------

    /// packet_dump/0x300c.log line 2: `05 0c 43 95 00 00` — code 0x0C05, ref id
    /// 0x9543 = 38211. Six bytes is what pins the discriminator as a u16: a
    /// second u8 field would have to be part of it.
    #[test]
    fn notice_update_decodes_a_captured_unique_spawn() {
        let body = Bytes::from_static(&[0x05, 0x0c, 0x43, 0x95, 0x00, 0x00]);

        let decoded = NoticeUpdate::try_from(body.clone()).unwrap();

        assert_eq!(decoded, NoticeUpdate::UniqueAppeared { ref_id: 38211 });
        assert_eq!(decoded.code(), NOTICE_UNIQUE_APPEARED);
        let back: Bytes = decoded.into();
        assert_eq!(back, body);
    }

    /// The very next captured line differs only in the ref id (38212), which is
    /// what pins the field as a little-endian u32 rather than a wider/narrower one.
    #[test]
    fn notice_update_reads_the_second_captured_spawn_ref_id() {
        let body = Bytes::from_static(&[0x05, 0x0c, 0x44, 0x95, 0x00, 0x00]);

        assert_eq!(
            NoticeUpdate::try_from(body).unwrap(),
            NoticeUpdate::UniqueAppeared { ref_id: 38212 }
        );
    }

    /// What a notice carries, by its code.
    /// Witness: capture for the shrine that opens for all, packet_dump/0x300c.log line 1; for
    /// the others OpenVSRO alone, `[F OpenVSRO, e404152d5]`.
    #[test]
    fn a_notice_reads_what_follows_its_code() {
        let times = ShrineTimes {
            since: [12, 28, 0, 0],
            opens: [12, 31, 20, 30],
        };
        let shrine = |shrine, side, times| NoticeUpdate::ShrineOpens {
            shrine,
            side,
            times,
        };
        let key = || "SN_ZONE_1".to_string();
        let notices: [(&[u8], NoticeUpdate); 10] = [
            (&[0x18, 0x0C, 2, 3], shrine(2, 3, None)),
            (
                &[0x18, 0x0C, 0, 1, 12, 28, 0, 0, 12, 31, 20, 30],
                shrine(0, 1, Some(times)),
            ),
            (&[0x14, 0x0C, 5], NoticeUpdate::RocRages { minutes: 5 }),
            (&[0x15, 0x0C, 5], NoticeUpdate::RocLeaves { minutes: 5 }),
            (
                b"\x16\x0C\x09\0SN_ZONE_1",
                NoticeUpdate::Text { key: key() },
            ),
            (
                &[0x17, 0x0C, 1, 5],
                NoticeUpdate::ShrineSoon {
                    shrine: 1,
                    minutes: 5,
                },
            ),
            (
                &[0x19, 0x0C, 1, 2],
                NoticeUpdate::ShrineSide { shrine: 1, side: 2 },
            ),
            (&[0x1A, 0x0C, 10], NoticeUpdate::WorldEnds { minutes: 10 }),
            (
                &[0x1B, 0x0C, 57, 0],
                NoticeUpdate::WorldChosen { world: 57 },
            ),
            (
                b"\x1C\x0C\x02\x09\0SN_ZONE_1",
                NoticeUpdate::TextAt {
                    place: 2,
                    key: key(),
                },
            ),
        ];
        for (body, notice) in notices {
            let body = Bytes::from_static(body);
            assert_eq!(NoticeUpdate::try_from(body.clone()).unwrap(), notice);
            assert_eq!(Bytes::from(notice), body);
        }
    }

    /// A code no source decodes keeps its whole body — including the code — so
    /// nothing is invented and nothing is lost.
    #[test]
    fn an_unrecorded_notice_code_is_kept_raw() {
        let body = Bytes::from_static(&[0x0B, 0x0c, 0xAA, 0xBB]);

        let decoded = NoticeUpdate::try_from(body.clone()).unwrap();

        assert_eq!(
            decoded,
            NoticeUpdate::Raw {
                code: 0x0C0B,
                tail: Bytes::from_static(&[0xAA, 0xBB]),
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, body);
    }

    #[test]
    fn notice_update_reads_the_killer_name_on_the_kill_code() {
        let mut body = vec![0x06, 0x0c];
        body.extend_from_slice(&38211u32.to_le_bytes());
        body.extend_from_slice(&5u16.to_le_bytes());
        body.extend_from_slice(b"Hunter");
        body.truncate(2 + 4 + 2 + 5); // length prefix says 5
        let body = Bytes::from(body);

        let decoded = NoticeUpdate::try_from(body.clone()).unwrap();

        assert_eq!(
            decoded,
            NoticeUpdate::UniqueKilled {
                ref_id: 38211,
                player: "Hunte".to_string(),
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, body);
    }

    /// A spawn body of the wrong length must not be accepted as a spawn.
    #[test]
    fn a_short_notice_body_is_kept_raw_instead_of_misread() {
        let decoded = NoticeUpdate::try_from(Bytes::from_static(&[0x05, 0x0c, 0x43])).unwrap();

        assert!(matches!(
            decoded,
            NoticeUpdate::Raw {
                code: NOTICE_UNIQUE_APPEARED,
                ..
            }
        ));
    }

    // --- Mastery/skill level-down + teleport recall (#260) -------------------

    /// Both level-down requests are nine bytes in the order the original
    /// writes them: reset item, skill or mastery, new level.
    #[test]
    fn level_down_requests_carry_item_target_and_new_level() {
        let req = SkillLevelDownRequest {
            ref_item_id: 0x0A0B_0C0D,
            ref_skill_id: 0x0102_0304,
            new_level: 3,
        };
        let wire: Bytes = req.clone().into();
        assert_eq!(
            &wire[..],
            &[0x0D, 0x0C, 0x0B, 0x0A, 0x04, 0x03, 0x02, 0x01, 3]
        );
        assert_eq!(SkillLevelDownRequest::try_from(wire).unwrap(), req);

        let req = MasteryLevelDownRequest {
            ref_item_id: 9,
            mastery_id: 257,
            new_level: 12,
        };
        let wire: Bytes = req.clone().into();
        assert_eq!(&wire[..], &[9, 0, 0, 0, 0x01, 0x01, 0, 0, 12]);
        assert_eq!(MasteryLevelDownRequest::try_from(wire).unwrap(), req);
    }

    #[test]
    fn skill_level_down_response_reads_the_new_skill_id() {
        let mut wire = vec![1u8];
        wire.extend_from_slice(&9001u32.to_le_bytes());

        let decoded = MasterySkillLevelDownResponse::try_from(Bytes::from(wire.clone())).unwrap();

        assert_eq!(
            decoded,
            MasterySkillLevelDownResponse::Success { new_skill_id: 9001 }
        );
        let back: Bytes = decoded.into();
        assert_eq!(&back[..], &wire[..]);
    }

    #[test]
    fn mastery_level_down_response_reads_the_new_level() {
        let mut wire = vec![1u8];
        wire.extend_from_slice(&257u32.to_le_bytes());
        wire.push(4);

        let decoded = MasteryLevelDownResponse::try_from(Bytes::from(wire.clone())).unwrap();

        assert_eq!(
            decoded,
            MasteryLevelDownResponse::Success {
                mastery_id: 257,
                new_level: 4,
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(&back[..], &wire[..]);
    }

    /// `02 <code>` parses as `Failure`, while a lone `02` falls through to
    /// `Unknown` rather than being misread: that is the `pos == len` guard.
    #[test]
    fn level_down_failure_shapes_both_degrade_safely() {
        let mut with_code = vec![2u8];
        with_code.extend_from_slice(&0x7406u16.to_le_bytes());
        assert_eq!(
            MasteryLevelDownResponse::try_from(Bytes::from(with_code)).unwrap(),
            MasteryLevelDownResponse::Failure(0x7406)
        );

        let lone = Bytes::from_static(&[2]);
        assert_eq!(
            MasteryLevelDownResponse::try_from(lone).unwrap(),
            MasteryLevelDownResponse::Unknown {
                result: 2,
                tail: Bytes::new(),
            }
        );

        // Same for the skill half.
        assert_eq!(
            MasterySkillLevelDownResponse::try_from(Bytes::from_static(&[2])).unwrap(),
            MasterySkillLevelDownResponse::Unknown {
                result: 2,
                tail: Bytes::new(),
            }
        );
    }

    /// A success body of the wrong length must not be accepted as a success.
    #[test]
    fn a_short_level_down_success_body_is_not_read_as_success() {
        let decoded =
            MasteryLevelDownResponse::try_from(Bytes::from_static(&[1, 0x01, 0x01])).unwrap();

        assert!(matches!(
            decoded,
            MasteryLevelDownResponse::Unknown { result: 1, .. }
        ));
    }

    #[test]
    fn teleport_recall_request_is_a_lone_unique_id() {
        let req = TeleportRecallRequest {
            teleport_unique_id: 4242,
        };
        let wire: Bytes = req.clone().into();

        assert_eq!(&wire[..], &4242u32.to_le_bytes());
        assert_eq!(TeleportRecallRequest::try_from(wire).unwrap(), req);
    }

    /// 0xB059: `01` alone, or `02` and the code; a body of another shape is
    /// kept whole.
    #[test]
    fn teleport_recall_response_is_a_result_and_a_code() {
        let cases = [
            (&[1][..], TeleportRecallResponse::Success),
            (&[2, 0x04, 0x00], TeleportRecallResponse::Failure(4)),
            (
                &[1, 0xAA],
                TeleportRecallResponse::Unknown {
                    result: 1,
                    tail: Bytes::from_static(&[0xAA]),
                },
            ),
        ];
        for (body, answer) in cases {
            let body = Bytes::copy_from_slice(body);
            assert_eq!(
                TeleportRecallResponse::try_from(body.clone()).unwrap(),
                answer
            );
            assert_eq!(Bytes::from(answer), body);
        }
    }
    /// 0x70A7 is one byte — the original's builder writes exactly one
    /// [V original builder].
    #[test]
    fn hwan_action_request_is_a_single_byte() {
        let wire: Bytes = HwanActionRequest::berserk().into();
        assert_eq!(&wire[..], &[HWAN_ACTION_BERSERK]);
        assert_eq!(
            HwanActionRequest::try_from(wire).unwrap(),
            HwanActionRequest { action: 1 }
        );
    }

    /// 0xB0A7's error code is conditional: the handler reads the `u16` only when
    /// the result byte is not `1`, so a success body is a lone byte and a
    /// failure body carries the code.
    #[test]
    fn hwan_action_response_reads_the_error_code_only_on_failure() {
        let ok = HwanActionResponse::try_from(Bytes::from_static(&[0x01])).unwrap();
        assert!(ok.is_success());
        assert_eq!(ok.error_code, None);
        let back: Bytes = ok.into();
        assert_eq!(&back[..], &[0x01]);

        let failed = HwanActionResponse::try_from(Bytes::from_static(&[0x02, 0x34, 0x12])).unwrap();
        assert!(!failed.is_success());
        assert_eq!(failed.error_code, Some(0x1234));
        let back: Bytes = failed.into();
        assert_eq!(&back[..], &[0x02, 0x34, 0x12]);
    }

    /// 0x30DF is `{ u32 unique id, u8 level }` [V original handler]; the u32 goes
    /// through the object registry before the byte is applied.
    #[test]
    fn hwan_level_update_is_an_id_and_a_level() {
        let wire = Bytes::from_static(&[0xBE, 0xAB, 0x01, 0x00, 0x03]);
        let decoded = HwanLevelUpdate::try_from(wire.clone()).unwrap();
        assert_eq!(
            decoded,
            HwanLevelUpdate {
                unique_id: 0x1ABBE,
                level: 3,
            }
        );
        let back: Bytes = decoded.into();
        assert_eq!(back, wire);
    }
    /// Real `packet_dump/0x30bf.log` bodies from the 2026-08-12 death capture:
    /// the four state deltas a death and the
    /// following resurrection produce for the local player `111483`.
    #[test]
    fn death_and_resurrect_state_deltas_decode_from_the_capture() {
        let decode = |hex: &[u8; 6]| {
            EntityStateUpdate::try_from(Bytes::copy_from_slice(hex)).expect("decodes")
        };

        // 13:58:23.185 — combat flag drops in the same millisecond as the death
        let combat_off = decode(&[0x7b, 0xb3, 0x01, 0x00, 0x08, 0x00]);
        assert_eq!(combat_off.unique_id, 111_483);
        assert_eq!(combat_off.kind, STATE_KIND_COMBAT);
        assert_eq!(combat_off.value, 0);
        assert!(!combat_off.is_death(), "kind 8 is not the death signal");

        // 13:58:23.185 — the authoritative death
        let died = decode(&[0x7b, 0xb3, 0x01, 0x00, 0x00, 0x02]);
        assert!(died.is_death());

        // 13:58:24.635 — revive, plus the untouchable window
        let revived = decode(&[0x7b, 0xb3, 0x01, 0x00, 0x00, 0x01]);
        assert!(revived.is_revive());
        let untouchable = decode(&[0x7b, 0xb3, 0x01, 0x00, 0x04, 0x02]);
        assert_eq!(untouchable.value, BODY_STATE_UNTOUCHABLE);
        // it is a body state, but not one that hides the player
        assert_eq!(untouchable.body_invisibility(), Some(false));

        // 13:58:30.920 — cleared 6.29 s later
        let cleared = decode(&[0x7b, 0xb3, 0x01, 0x00, 0x04, 0x00]);
        assert_eq!(cleared.value, BODY_STATE_NONE);
    }

    /// The EXP penalty rides the same opcode as an EXP gain, with a negative
    /// value — `packet_dump/0x3056.log`, both captured deaths.
    #[test]
    fn death_charges_a_negative_experience_delta() {
        let body = Bytes::from_static(&[
            0x80, 0xab, 0x01, 0x00, // exp_origin = the dying player's own uid
            0x5d, 0xf3, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, // experience = -3235
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // sp_exp
            0x00,
        ]);
        let decoded = ReceiveExperience::try_from(body).expect("decodes");
        assert_eq!(decoded.exp_origin, 109_440);
        assert_eq!(decoded.experience, -3235);
        assert_eq!(decoded.stat_points, None, "no level-up tail on a death");
    }
}
