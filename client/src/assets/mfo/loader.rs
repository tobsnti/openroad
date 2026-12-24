//! The Bevy side of `.mfo`: the asset type and its loader. The parser
//! (`JMXVMFO::from`) knows nothing of Bevy; `MfoAsset` wraps its result so only
//! this file names Bevy's asset traits.

use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use thiserror::Error;

use crate::assets::mfo::{JMXVMFO, MFO_HEADER_LEN};

/// A parsed `.mfo` as a Bevy asset.
#[derive(Asset, TypePath, Debug)]
pub struct MfoAsset(pub JMXVMFO);

impl Deref for MfoAsset {
    type Target = JMXVMFO;

    fn deref(&self) -> &JMXVMFO {
        &self.0
    }
}

impl From<JMXVMFO> for MfoAsset {
    fn from(mfo: JMXVMFO) -> Self {
        Self(mfo)
    }
}

#[derive(Default, TypePath)]
pub struct MFOLoader;

#[derive(Error, Debug)]
pub enum MFOLoaderError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// Shorter than the 24-byte header, so there is no region bitmap to read.
    #[error("truncated mfo: {0} bytes")]
    Truncated(usize),
}

impl AssetLoader for MFOLoader {
    type Asset = MfoAsset;
    type Settings = ();
    type Error = MFOLoaderError;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        if buf.len() < MFO_HEADER_LEN {
            return Err(MFOLoaderError::Truncated(buf.len()));
        }
        Ok(MfoAsset(JMXVMFO::from(buf.as_slice())))
    }

    fn extensions(&self) -> &[&str] {
        &["mfo"]
    }
}
