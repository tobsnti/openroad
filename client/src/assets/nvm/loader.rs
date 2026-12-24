//! The Bevy side of `.nvm`: the asset type and its loader. The parser
//! (`JMXVNVM::try_from`) knows nothing of Bevy; `NvmAsset` wraps its result so
//! only this file names Bevy's asset traits.

use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use thiserror::Error;

use crate::assets::nvm::{NvmParseError, JMXVNVM};

/// A parsed `.nvm` as a Bevy asset.
#[derive(Asset, TypePath, Clone)]
pub struct NvmAsset(pub JMXVNVM);

impl Deref for NvmAsset {
    type Target = JMXVNVM;

    fn deref(&self) -> &JMXVNVM {
        &self.0
    }
}

impl From<JMXVNVM> for NvmAsset {
    fn from(nvm: JMXVNVM) -> Self {
        Self(nvm)
    }
}

#[derive(Default, TypePath)]
pub struct NvmLoader;

#[derive(Error, Debug)]
pub enum NvmLoaderError {
    #[error("could not read the navmesh: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] NvmParseError),
}

impl AssetLoader for NvmLoader {
    type Asset = NvmAsset;
    type Settings = ();
    type Error = NvmLoaderError;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        Ok(NvmAsset(JMXVNVM::try_from(buf.as_slice())?))
    }

    fn extensions(&self) -> &[&str] {
        &["nvm"]
    }
}
