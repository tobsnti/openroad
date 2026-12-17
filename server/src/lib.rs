//! The OpenRoad game server (ADR 0013).
//!
//! Idea: one owner for the whole world. A connection only frames bytes and
//! judges them strictly (`packets::judge`); the [`world`] turns the requests it
//! accepts into answers, as the single writer of all game state; and every
//! session drains its answers from a bounded queue ([`outbox`]), so a peer
//! that cannot keep up is cut off instead of buffered without end. What the
//! server does with each client opcode is one table ([`registry`]). Tests
//! drive the same world in-process, without sockets, one step at a time
//! ([`tick`]).

mod bag;
pub mod buff;
mod chat;
pub mod clock;
pub mod combat;
mod consignment;
mod damage;
pub mod death;
pub mod gate;
pub mod gateway;
pub mod ground;
pub mod handshake;
mod join;
mod lobby;
mod logout;
pub mod monster;
mod movement;
pub mod npc;
pub mod outbox;
mod party;
pub mod pg_store;
pub mod progress;
mod question;
mod recovery;
pub mod refdata;
pub mod registry;
mod reward;
pub mod runtime;
mod scroll;
mod shop;
mod sight;
mod skills;
mod storage;
pub mod store;
pub mod teleport;
pub mod tick;
pub mod transport;
mod values;
pub mod wirelog;
pub mod world;
