//! The Silkroad wire codec, shared by the client and the server (ADR 0013 §4):
//! framing, Blowfish, the CRC and sequence bytes, the security state they
//! share, and the handshake of both roles. Nothing here does I/O.

pub mod blowfish;
pub mod codec;
pub mod crc;
pub mod frame;
pub mod handshake;
pub mod key_exchange;
pub mod security;
pub mod sequence;
pub mod stream;
