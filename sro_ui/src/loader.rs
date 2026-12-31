use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, AssetPath, LoadContext};
use bevy::log::warn;
use bevy::prelude::{Deref, DerefMut};
use bevy::reflect::TypePath;
use sro_layout::tree::{read_resinfo_text, LayoutError};
use sro_textdata::decode_textdata;
use thiserror::Error;

use sro_layout::preprocess::{Defines, PreprocessError};
use sro_layout::resinfo::{InterfaceText, Value, DEFINE_FILE};

use crate::layout::OWN_LAYOUT_DIR;

/// A resinfo file as a Bevy asset; the parsed file is in `sro_layout`.
#[derive(Asset, TypePath, Deref, DerefMut)]
pub struct InterfaceTextAsset(pub InterfaceText);

/// The data has "0" and "L" as the text of some pictures. The original looks every text up by its
/// key and shows nothing for one that it does not find, and no key in a layout is without a `_`.
impl From<InterfaceText> for InterfaceTextAsset {
    fn from(mut text: InterfaceText) -> Self {
        let sections = text.0.iter_mut();
        for control in sections.flat_map(|section| &mut section.structs) {
            let text = control.entries.get("Text");
            if matches!(text, Some(Value::Str(text)) if !text.contains('_')) {
                control.entries.remove("Text");
            }
        }
        Self(text)
    }
}

#[derive(Default, bevy::reflect::TypePath)]
pub struct InterfaceTextLoader;

#[derive(Error, Debug)]
pub enum InterfaceTextLoaderError {
    #[error("unsupported file extension: {0}")]
    UnsupportedFileExtension(&'static str),
    #[error("not an interface text")]
    InvalidData,
    #[error("{0}")]
    Preprocess(#[from] PreprocessError),
    #[error("IO error: {0}")]
    IO(#[from] std::io::Error),
}

impl AssetLoader for InterfaceTextLoader {
    type Asset = InterfaceTextAsset;
    type Settings = ();
    type Error = InterfaceTextLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        let bytes = buf.deref();
        if let Some(ext) = load_context.path().path().extension() {
            match ext.to_str() {
                Some("txt") => {}
                _ => {
                    return Err(InterfaceTextLoaderError::UnsupportedFileExtension("txt"));
                }
            }
        }
        let define_path =
            AssetPath::from(DEFINE_FILE).with_source(load_context.path().source().clone_owned());
        // a layout of our own has no `#ifdef` (KONZEPT/06 §6.1.6)
        let own = load_context.path().path().starts_with(OWN_LAYOUT_DIR);
        let defines = match own {
            true => Defines::default(),
            false => match load_context.read_asset_bytes(define_path).await {
                Ok(bytes) => Defines::parse(&decode_textdata(&bytes)),
                Err(e) => {
                    warn!("resinfo: no {DEFINE_FILE} ({e}); every #ifdef symbol counts as unset");
                    Defines::default()
                }
            },
        };
        match read_resinfo_text(bytes, &defines) {
            Ok(text) => Ok(text.into()),
            Err(LayoutError::Preprocess(e)) => Err(e.into()),
            Err(_) => Err(InterfaceTextLoaderError::InvalidData),
        }
    }

    fn extensions(&self) -> &[&str] {
        &["txt"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_is_no_key_shows_nothing() {
        let control =
            |name: &str, text: &str| format!("{name}:CIFStatic\n{{\nText=STRING,\"{text}\"\n}}\n");
        let controls = control("SPACER", "0") + &control("KIND", "UIIT_STT_KIND");
        let file =
            format!("Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{{\n{controls}}}\n");
        let text = read_resinfo_text(file.as_bytes(), &Defines::default()).unwrap();
        let InterfaceTextAsset(InterfaceText(sections)) = text.into();
        let texts = sections[0].structs.iter();
        let texts: Vec<Option<&Value>> = texts.map(|one| one.entries.get("Text")).collect();
        assert_eq!(texts, [None, Some(&Value::Str("UIIT_STT_KIND".into()))]);
    }
}
