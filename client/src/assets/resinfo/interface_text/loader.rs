use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, AssetPath, LoadContext};
use bevy::log::warn;
use bevy::prelude::{Deref, DerefMut};
use bevy::reflect::TypePath;
use sro_textdata::decode_textdata;
use thiserror::Error;

use crate::assets::resinfo::interface_text::preprocess::{preprocess, Defines, PreprocessError};
use crate::assets::resinfo::interface_text::resinfo::{InterfaceText, DEFINE_FILE};

/// A resinfo file as a Bevy asset; the parsed file is in `sro_layout`.
#[derive(Asset, TypePath, Deref, DerefMut)]
pub struct InterfaceTextAsset(pub InterfaceText);

impl From<InterfaceText> for InterfaceTextAsset {
    fn from(text: InterfaceText) -> Self {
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
    #[error("empty file")]
    EmptyFile,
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
        let text = decode_textdata(bytes);
        match text.lines().next() {
            Some(header) if header.trim() == "Interface Text" => {}
            Some(_) => return Err(InterfaceTextLoaderError::InvalidData),
            None => return Err(InterfaceTextLoaderError::EmptyFile),
        }

        let define_path =
            AssetPath::from(DEFINE_FILE).with_source(load_context.path().source().clone_owned());
        let defines = match load_context.read_asset_bytes(define_path).await {
            Ok(bytes) => Defines::parse(&decode_textdata(&bytes)),
            Err(e) => {
                warn!("resinfo: no {DEFINE_FILE} ({e}); every #ifdef symbol counts as unset");
                Defines::default()
            }
        };
        let text = preprocess(&text, &defines)?;

        let lines = text
            .lines()
            .skip(1)
            .map(|line| String::from(line.trim()))
            .collect::<Vec<String>>();

        Ok(InterfaceText::from(lines).into())
    }

    fn extensions(&self) -> &[&str] {
        &["txt"]
    }
}
