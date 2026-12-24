//! Row types of the game's reference tables (the `textdata` folder), shared by
//! the client and the server so that each table's columns are named in one
//! place. A table moves here when a second user needs it (decision 0017 of the
//! studio; the client reached them first). The Bevy asset derive is behind the
//! `bevy` feature, which only the client turns on. [`Table`] and
//! `#[derive(Row)]` are the one reader of those tables, [`decode_textdata`]
//! their one decoder (C-BESCHLUSS E-06).

// The derive names this crate by path, here as in its users.
extern crate self as sro_textdata;

pub mod characterdata;
pub mod decode;
pub mod itemdata;
pub mod leveldata;
pub mod manifest;
pub mod nest;
pub mod npcpos;
pub mod shops;
pub mod siegefortress;
pub mod skilldata;
pub mod spawn;
mod table;
pub mod teleport;
pub mod teleportbuilding;

pub use decode::decode_textdata;
pub use sro_macro_derive::Row;
pub use table::{Fields, FromField, LoadError, Row, RowError, Source, Table};
