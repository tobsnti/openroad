pub use sro_textdata::actionwnddata;
pub use sro_textdata::characterdata;
pub use sro_textdata::collectionbook;
pub mod decode;
pub use sro_textdata::dungeoninfo;
pub use sro_textdata::effectsound;
pub use sro_textdata::eventguide;
pub use sro_textdata::gameguide;
pub use sro_textdata::itemdata;
pub use sro_textdata::itemkinds;
pub mod job;
pub use sro_textdata::leveldata;
pub use sro_textdata::magicoption;
pub use sro_textdata::magicoptionassign;
pub use sro_textdata::mall;
pub use sro_textdata::mallmenu;
pub use sro_textdata::masterydata;
pub use sro_textdata::messagetip;
pub use sro_textdata::names;
pub use sro_textdata::npcchat;
pub mod npcpos;
pub use sro_textdata::optionalteleport;
pub use sro_textdata::quest;
pub use sro_textdata::questreward;
pub use sro_textdata::regiontitles;
pub use sro_textdata::shops;
pub mod siegefortressreward;
pub mod siegeplaces;
pub use sro_textdata::skillchange;
pub use sro_textdata::skilldata;
pub mod skilleffect;
pub use sro_textdata::skillgroup;
pub mod specialty;
pub use sro_textdata::teleport;
pub use sro_textdata::tradescale;
pub use sro_textdata::uisystem;
pub use sro_textdata::visualchange;
pub use sro_textdata::worldmap;
pub use sro_textdata::zonenames;
pub mod zonesound;

/// A table row from its columns, read the way its table reads it (tests).
#[cfg(test)]
pub(crate) fn test_row<R: sro_textdata::Row>(columns: Vec<String>) -> R {
    let table = sro_textdata::Table::<R>::parse(&columns.join("\t")).unwrap();
    table.into_rows().remove(0)
}
