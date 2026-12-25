//! `.cpd` compound objects. The parser lives in `sro_formats::cpd`; this module
//! adds the Bevy asset and loader.

use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use sro_formats::cpd::{parse, CpdError, JMXVCPD};
use thiserror::Error;

/// A parsed `.cpd` as a Bevy asset.
#[derive(Asset, TypePath, Clone)]
pub struct CpdAsset(pub JMXVCPD);

impl Deref for CpdAsset {
    type Target = JMXVCPD;

    fn deref(&self) -> &JMXVCPD {
        &self.0
    }
}

#[derive(Default, TypePath)]
pub struct CpdLoader;

#[derive(Error, Debug)]
pub enum CpdLoaderError {
    #[error("could not read the .cpd file: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] CpdError),
}

impl AssetLoader for CpdLoader {
    type Asset = CpdAsset;
    type Settings = ();
    type Error = CpdLoaderError;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        Ok(CpdAsset(parse(&buf)?))
    }

    fn extensions(&self) -> &[&str] {
        &["cpd"]
    }
}
