//! The Bevy side of AINavData: the asset type and its loader. The parser
//! (`parse`) knows nothing of Bevy; `AinavAsset` wraps its result so only this
//! file names Bevy's asset traits.

use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use thiserror::Error;

use crate::assets::ainav::{parse, AINavData, AinavError};

/// A parsed AINavData file as a Bevy asset.
#[derive(Asset, TypePath, Debug, Clone)]
pub struct AinavAsset(pub AINavData);

impl Deref for AinavAsset {
    type Target = AINavData;

    fn deref(&self) -> &AINavData {
        &self.0
    }
}

impl From<AINavData> for AinavAsset {
    fn from(data: AINavData) -> Self {
        Self(data)
    }
}

#[derive(Default, TypePath)]
pub struct AinavLoader;

#[derive(Error, Debug)]
pub enum AinavLoaderError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("AINavData parse error: {0}")]
    Parse(#[from] AinavError),
}

impl AssetLoader for AinavLoader {
    type Asset = AinavAsset;
    type Settings = ();
    type Error = AinavLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        Ok(AinavAsset(parse(&buf)?))
    }

    fn extensions(&self) -> &[&str] {
        // Two corpus files ship as uppercase `.DAT`; Bevy extension matching
        // is case-sensitive, so register both spellings.
        &["dat", "DAT"]
    }
}
