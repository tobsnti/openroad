//! The OpenRoad game server (ADR 0013).
//!
//! Idea: one owner for the whole world. A connection only frames bytes and
//! judges them strictly (`packets::judge`); the [`world`] turns the requests it
//! accepts into answers, as the single writer of all game state; and every
//! session drains its answers from a bounded queue ([`outbox`]), so a peer
//! that cannot keep up is cut off instead of buffered without end. A module
//! registers the client's requests it acts on with the [`registrar`], and
//! [`features`] lists the modules. Tests drive the same world in-process,
//! without sockets, one step at a time ([`tick`]).

mod bag;
mod casting;
pub mod clock;
pub mod combat;
mod damage;
mod features;
mod filter;
pub mod gateway;
pub mod ground;
mod join;
mod lobby;
pub mod monster;
mod movement;
pub mod outbox;
pub mod pg_store;
pub mod placed;
mod question;
pub mod refdata;
mod registrar;
mod reward;
pub mod runtime;
mod shop;
mod sight;
mod storage;
pub mod store;
pub mod tick;
pub mod transport;
mod values;
pub mod walk;
pub mod wirelog;
pub mod world;

/// What the program needs of the features for its admin commands and fixtures.
pub use features::combat::api::kill;
pub use features::npc::api::{start_teleport, FIRST_RETURN_POINT};
pub use features::progress::api::grant_exp;
