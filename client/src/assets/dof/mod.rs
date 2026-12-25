//! JMXVDOF (`*.dof`) dungeon asset: loader shell around the pure parser in
//! [`format`]. Dungeon files live in Data.pk2 (`data://dungeon/**.dof`) and
//! are looked up through the `dungeoninfo.txt` id→path table.

pub use sro_formats::dof as format;

use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use thiserror::Error;

pub use format::JMXVDOF;

/// A parsed `.dof` as a Bevy asset; the parser in [`format`] knows nothing of Bevy.
#[derive(Asset, TypePath, Debug, Clone)]
pub struct DofAsset(pub JMXVDOF);

impl Deref for DofAsset {
    type Target = JMXVDOF;

    fn deref(&self) -> &JMXVDOF {
        &self.0
    }
}

impl From<JMXVDOF> for DofAsset {
    fn from(dof: JMXVDOF) -> Self {
        Self(dof)
    }
}

#[derive(Default, TypePath)]
pub struct DofLoader;

#[derive(Error, Debug)]
pub enum DofLoaderError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("DOF parse error: {0}")]
    Parse(#[from] format::DofError),
}

impl AssetLoader for DofLoader {
    type Asset = DofAsset;
    type Settings = ();
    type Error = DofLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        Ok(DofAsset(format::parse(&buf)?))
    }

    fn extensions(&self) -> &[&str] {
        &["dof"]
    }
}
