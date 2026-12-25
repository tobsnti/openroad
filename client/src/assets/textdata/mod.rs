use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, LoadContext};
use bevy::prelude::TypePath;
use thiserror::Error;

use crate::assets::textdata::uisystem::UiSystemText;

pub use sro_textdata::actionwnddata;
pub use sro_textdata::characterdata;
pub use sro_textdata::collectionbook;
pub mod decode;
pub use sro_textdata::dungeoninfo;
pub use sro_textdata::effectsound;
pub use sro_textdata::gameguide;
pub use sro_textdata::itemdata;
pub mod job;
pub use sro_textdata::leveldata;
pub use sro_textdata::magicoption;
pub use sro_textdata::magicoptionassign;
pub use sro_textdata::mallmenu;
pub use sro_textdata::masterydata;
pub use sro_textdata::names;
pub use sro_textdata::npcchat;
pub mod npcpos;
pub use sro_textdata::optionalteleport;
pub use sro_textdata::quest;
pub use sro_textdata::questreward;
pub use sro_textdata::shops;
pub mod siegefortressreward;
pub use sro_textdata::skilldata;
pub mod skilleffect;
pub use sro_textdata::skillgroup;
pub mod specialty;
pub use sro_textdata::teleport;
pub use sro_textdata::uisystem;
pub mod worldmap;
pub use sro_textdata::zonenames;
pub mod zonesound;

/// A table row from its columns, read the way its table reads it (tests).
#[cfg(test)]
pub(crate) fn test_row<R: sro_textdata::Row>(columns: Vec<String>) -> R {
    let table = sro_textdata::Table::<R>::parse(&columns.join("\t")).unwrap();
    table.into_rows().remove(0)
}

/// Shared marker for the textdata loader family. Currently unconstructed: the
/// per-file loaders each carry their own type, and this one is the anchor the
/// `read_sibling` helper below hangs off.
#[derive(Default, bevy::reflect::TypePath)]
#[allow(dead_code)]
pub(crate) struct TextdataLoader;

/// Read + decode another textdata file from within a loader (registers it as
/// a load dependency). Used by the ref-shop chain, whose sibling files never
/// load standalone.
#[allow(dead_code)]
async fn read_sibling(
    load_context: &mut LoadContext<'_>,
    name: &str,
) -> Result<String, TextdataError> {
    let path = format!("media://server_dep/silkroad/textdata/{name}");
    let bytes = load_context
        .read_asset_bytes(path)
        .await
        .map_err(|e| TextdataError::UnknownTextdata(format!("shop chain file {name}: {e}")))?;
    Ok(decode::decode_textdata(&bytes))
}

#[derive(Asset, TypePath, Debug, Clone)]
pub enum Textdata {
    UiSystem(UiSystemText),
}

#[derive(Error, Debug)]
pub enum TextdataError {
    #[error("unknown textdata file {0}")]
    UnknownTextdata(String),
    #[error("IO Error: {0}")]
    IO(std::io::Error),
    #[error(transparent)]
    Table(#[from] sro_textdata::LoadError),
}

impl AssetLoader for TextdataLoader {
    type Asset = Textdata;
    type Settings = ();
    type Error = TextdataError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let file_stem = load_context
            .path()
            .path()
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        if !file_stem.starts_with("textuisystem") {
            return Err(TextdataError::UnknownTextdata(format!(
                "{}",
                load_context.path().path().display()
            )));
        }

        let mut buf = Vec::new();
        reader
            .read_to_end(&mut buf)
            .await
            .map_err(TextdataError::IO)?;
        // Shared decoder: BOM-sniff UTF-16 with CP949 fallback (EP-09.1).
        let content = decode::decode_textdata(&buf);

        // single file: UIIT_* UI strings
        Ok(Textdata::UiSystem(UiSystemText::parse(&content)?))
    }

    fn extensions(&self) -> &[&str] {
        &["txt"]
    }
}
