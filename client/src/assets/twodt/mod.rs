//! The `.2dt` window descriptors as Bevy assets. The reader itself is
//! Bevy-free (`sro_layout::twodt`); this file adds the asset type, the loader and the
//! Bevy views of a record's rect, colour and UVs.

use bevy::asset::{io::Reader, Asset, AssetLoader, LoadContext};
use bevy::color::Color;
use bevy::math::{Rect, Vec2};
use bevy::prelude::{Deref, DerefMut};
use bevy::reflect::TypePath;
use thiserror::Error;

pub use sro_layout::twodt::{Jmxv2dtEntry, Jmxv2dtType, JMXV2DT};

/// A `.2dt` file as a Bevy asset.
#[derive(Debug, Asset, TypePath, Deref, DerefMut)]
pub struct TwoDtAsset(pub JMXV2DT);

/// A record's rect, colour and UVs as Bevy values.
pub trait EntryExt {
    /// The **absolute** rect in the descriptor's flat design space — see
    /// [`TwoDtExt::local_rect`] before positioning anything with it.
    fn rect(&self) -> Rect;
    fn color(&self) -> Color;
    /// Top-left, top-right, bottom-right, bottom-left.
    fn uvs(&self) -> [Vec2; 4];
}

impl EntryExt for Jmxv2dtEntry {
    fn rect(&self) -> Rect {
        let [x, y, w, h] = self.xywh();
        Rect::new(x as f32, y as f32, (x + w) as f32, (y + h) as f32)
    }

    fn color(&self) -> Color {
        let [a, r, g, b] = self.argb().to_be_bytes();
        Color::srgba_u8(r, g, b, a)
    }

    fn uvs(&self) -> [Vec2; 4] {
        self.uv_quad().map(Vec2::from)
    }
}

/// A record's rect relative to the window root, as a Bevy rect.
pub trait TwoDtExt {
    fn local_rect(&self, entry: &Jmxv2dtEntry) -> Rect;
}

impl TwoDtExt for JMXV2DT {
    fn local_rect(&self, entry: &Jmxv2dtEntry) -> Rect {
        let [x, y, w, h] = self.local_xywh(entry).map(|v| v as f32);
        Rect::new(x, y, x + w, y + h)
    }
}

#[derive(Default, bevy::reflect::TypePath)]
pub struct TwoDtLoader;

#[derive(Error, Debug)]
pub enum TwoDtLoaderError {}

impl AssetLoader for TwoDtLoader {
    type Asset = TwoDtAsset;
    type Settings = ();
    type Error = TwoDtLoaderError;
    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await.unwrap();
        let bytes = &buf;
        Ok(TwoDtAsset(JMXV2DT::from_bytes(bytes)))
    }

    fn extensions(&self) -> &[&str] {
        &["2dt"]
    }
}

/// Windows for the tests, which have no archive.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// One record: its control, its id, the id of its parent (0 for the root),
    /// its rect and its art.
    pub(crate) fn record(
        kind: Jmxv2dtType,
        id: u32,
        parent: u32,
        rect: [u32; 4],
        art: &str,
    ) -> [u8; 976] {
        let mut record = [0; 976];
        record[320..320 + art.len()].copy_from_slice(art.as_bytes());
        let [x, y, w, h] = rect;
        for (at, value) in [
            (832, kind as u32),
            (836, id),
            (840, parent),
            (860, x),
            (864, y),
            (868, w),
            (872, h),
            (916, u32::from(parent == 0)),
        ] {
            record[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        record
    }

    /// A file of these records.
    pub(crate) fn window(records: &[[u8; 976]]) -> TwoDtAsset {
        let count = (records.len() as u32).to_le_bytes();
        let file = [&count[..], records.as_flattened()].concat();
        TwoDtAsset(JMXV2DT::from_bytes(&file))
    }
}
