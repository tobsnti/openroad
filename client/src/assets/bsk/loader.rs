//! The Bevy side of `.bsk`: the asset type and its loader. The parser
//! (`JMXVBSK::from`) knows nothing of Bevy; `BskAsset` wraps its result so
//! only this file names Bevy's asset traits.

use std::io::Cursor;
use std::ops::Deref;

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use thiserror::Error;

use crate::assets::bsk::JMXVBSK;
use crate::util::buf_ext::BufExt;

/// `JMXVBSK 0101`.
const SIGNATURE_LEN: usize = 12;

/// A parsed `.bsk` as a Bevy asset.
#[derive(Asset, TypePath, Debug, Clone)]
pub struct BskAsset(pub JMXVBSK);

impl Deref for BskAsset {
    type Target = JMXVBSK;

    fn deref(&self) -> &JMXVBSK {
        &self.0
    }
}

impl From<JMXVBSK> for BskAsset {
    fn from(bsk: JMXVBSK) -> Self {
        Self(bsk)
    }
}

#[derive(Default, TypePath)]
pub struct BskLoader;

#[derive(Error, Debug)]
pub enum BskLoaderError {
    #[error("invalid signature: {0}")]
    Signature(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// Shorter than the 12-byte signature - 4 zero-byte `.bsk` files ship in
    /// the corpus (e.g. `Data/Prim/ani/dun/demon/demon_air rock01.bsk`).
    #[error("truncated bsk: {0} bytes")]
    Truncated(usize),
}

impl AssetLoader for BskLoader {
    type Asset = BskAsset;
    type Settings = ();
    type Error = BskLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        if buf.len() < SIGNATURE_LEN {
            return Err(BskLoaderError::Truncated(buf.len()));
        }
        let bytes = &buf;
        let mut cursor = Cursor::new(bytes);
        let sig = cursor.get_fixed_size_string(SIGNATURE_LEN);
        if sig != "JMXVBSK 0101" {
            return Err(BskLoaderError::Signature(sig));
        }
        Ok(BskAsset(JMXVBSK::from(&mut cursor)))
    }

    fn extensions(&self) -> &[&str] {
        &["bsk"]
    }
}
