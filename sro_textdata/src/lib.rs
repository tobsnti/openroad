//! Row types of the game's reference tables (the `textdata` folder), shared by
//! the client and the server so that each table's columns are named in one
//! place; every table the client reads lives here. The Bevy asset derive is
//! behind the `bevy` feature, which only the client turns on. [`Table`] and
//! `#[derive(Row)]` are the one reader of those tables, [`decode_textdata`]
//! their one decoder (C-BESCHLUSS E-06).

// The derive names this crate by path, here as in its users.
extern crate self as sro_textdata;

pub mod actionwnddata;
pub mod characterdata;
pub mod climate;
pub mod collectionbook;
pub mod decode;
pub mod drops;
pub mod dungeoninfo;
pub mod effectsound;
pub mod eventguide;
pub mod gameguide;
pub mod gameworld;
pub mod itemdata;
pub mod itemkinds;
pub mod leveldata;
pub mod levelgold;
pub mod magicoption;
pub mod magicoptionassign;
pub mod mall;
pub mod mallmenu;
pub mod manifest;
pub mod masterydata;
pub mod messagetip;
pub mod names;
pub mod nest;
pub mod npcchat;
pub mod npcpos;
pub mod optionalteleport;
pub mod quest;
pub mod questreward;
pub mod quotation;
pub mod regiontitles;
pub mod shops;
pub mod siegefortress;
pub mod skilldata;
pub mod skilleffect;
pub mod skillgroup;
pub mod spawn;
pub mod structeffect;
mod table;
pub mod teleport;
pub mod teleportbuilding;
pub mod text;
pub mod tradescale;
pub mod uisystem;
pub mod visualchange;
pub mod worldmap;
pub mod zonenames;
pub mod zonesound;

pub use decode::decode_textdata;
pub use sro_macro_derive::Row;
pub use table::{Fields, FromField, LoadError, Row, RowError, Source, Table};
