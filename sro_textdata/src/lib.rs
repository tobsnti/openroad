//! Row types of the game's reference tables (the `textdata` folder), shared by
//! the client and the server so that each table's columns are named in one
//! place; every table the client reads lives here. The Bevy asset derive is
//! behind the `bevy` feature, which only the client turns on. [`Table`] and
//! `#[derive(Row)]` are the one reader of those tables, [`decode_textdata`]
//! their one decoder (C-BESCHLUSS E-06), [`media_path`] the one way from a path
//! in them to an asset.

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
pub mod hwanleveldata;
pub mod itemdata;
pub mod itemeffect;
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
pub mod optlevel;
pub mod quest;
pub mod questreward;
pub mod quotation;
pub mod regiontitles;
pub mod setitem;
pub mod shops;
pub mod siegefortress;
pub mod siegereward;
pub mod skillchange;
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

/// A file path as the data spells it, as an asset path of the `media://`
/// source (KONZEPT/06 §6.6.1).
///
/// The data spells such paths relative to the Media root, with backslashes (in
/// resinfo sometimes doubled) and in mixed case. The archive looks every path
/// up in ASCII lower case (`sro_formats::pk2::normalize`), so the lower case
/// here changes no load: it makes one file one asset, where Bevy would load
/// each spelling of it again.
pub fn media_path(path: &str) -> String {
    let path = path.replace("\\\\", "/").replace('\\', "/");
    format!("media://{}", path.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::media_path;

    #[test]
    fn a_path_of_the_data_becomes_one_asset_path() {
        // (the path as the data spells it, the asset path)
        let table = [
            (r"interface\\ifcommon\\x.ddj", "interface/ifcommon/x.ddj"),
            (r"icon\item\Icon_Spear.ddj", "icon/item/icon_spear.ddj"),
            ("interface/x.ddj", "interface/x.ddj"),
        ];
        for (data, asset) in table {
            assert_eq!(media_path(data), format!("media://{asset}"), "{data}");
        }
    }
}
