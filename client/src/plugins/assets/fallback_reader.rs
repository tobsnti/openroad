use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bevy::asset::io::{AssetReader, AssetReaderError, PathStream, Reader, VecReader};
use bevy::log::warn;

use bevy_pk2::prelude::Archive;

use crate::assets::ddj::placeholder_ddj_bytes;

/// The picture that the original shows for an item or a skill whose own picture the archive does
/// not have `[F OpenVSRO, e404152d5: CIFSlotWithHelp::SetPrimaryTextureName]`.
const DEFAULT_ICON: &str = "icon/icon_default.ddj";

/// Wraps a PK2 [`Archive`] and substitutes a warned-about placeholder for a
/// `.ddj`/`.wav` path the archive doesn't have, instead of the plain
/// [`AssetReaderError::NotFound`] `Archive` itself returns for every path.
///
/// Why this exists: `bevy_asset_loader`'s `AssetCollection` only creates its
/// resource and lets `SceneState::Loading` advance once *every* handle in
/// the collection reaches `LoadState::Loaded` — a single `Failed` handle
/// (e.g. one missing UI button `.ddj`, and `IntroV2Assets` alone names
/// nearly a hundred of them) leaves that collection, and therefore the whole
/// loading screen, stuck forever with nothing logged anywhere
/// (`bevy_asset_loader-0.27.0/src/loading_state/systems.rs`:
/// `count_loaded_handles` never removes a failed collection from the pending
/// set, and no `.on_failure_continue_to_state` is configured for
/// `SceneState::Loading`). Substituting a real, decodable placeholder for
/// the file kinds where that's safe keeps the load succeeding instead.
///
/// Deliberately scoped to `ddj`/`wav`: substituting bytes for a `.txt` path
/// would silently feed garbage into a structured parser rather than producing
/// an obviously-fake result, so those keep surfacing `NotFound` unchanged.
///
/// An icon has a stand-in in the archive itself, [`DEFAULT_ICON`].
#[derive(Clone)]
pub struct FallbackAssetReader {
    pub inner: Archive,
    warned: WarnedPaths,
}

impl FallbackAssetReader {
    pub fn new(inner: Archive) -> Self {
        Self {
            inner,
            warned: WarnedPaths::default(),
        }
    }
}

impl AssetReader for FallbackAssetReader {
    async fn read<'a>(&'a self, path: &'a Path) -> Result<Box<dyn Reader>, AssetReaderError> {
        match self.inner.read(path).await {
            Err(AssetReaderError::NotFound(missing)) => {
                match missing.extension().and_then(|ext| ext.to_str()) {
                    Some("ddj") => {
                        if self.warned.first_time(&missing) {
                            warn!(
                                "asset missing, using placeholder texture: {}",
                                missing.display()
                            );
                        }
                        if missing.starts_with("icon") {
                            if let Ok(icon) = self.inner.read(Path::new(DEFAULT_ICON)).await {
                                return Ok(icon);
                            }
                        }
                        Ok(Box::new(VecReader::new(placeholder_ddj_bytes())))
                    }
                    Some("wav") => {
                        if self.warned.first_time(&missing) {
                            warn!(
                                "asset missing, using silent placeholder audio: {}",
                                missing.display()
                            );
                        }
                        Ok(Box::new(VecReader::new(placeholder_wav_bytes())))
                    }
                    _ => Err(AssetReaderError::NotFound(missing)),
                }
            }
            other => other,
        }
    }

    async fn read_meta<'a>(&'a self, path: &'a Path) -> Result<Box<dyn Reader>, AssetReaderError> {
        self.inner.read_meta(path).await
    }

    async fn read_directory<'a>(
        &'a self,
        path: &'a Path,
    ) -> Result<Box<PathStream>, AssetReaderError> {
        self.inner.read_directory(path).await
    }

    async fn is_directory<'a>(&'a self, path: &'a Path) -> Result<bool, AssetReaderError> {
        self.inner.is_directory(path).await
    }
}

/// The paths this reader has already warned about. The asset server frees a
/// sound once its last handle is gone, so each play asks the archive for the
/// same file again, and a file the archive lacks would warn on every play.
/// Every `.ddj`/`.wav` of a source passes through this reader, so one set here
/// covers all callers, with no special case for any file. Clones share the
/// set, because an asset source clones its reader each time it builds one.
#[derive(Clone, Default)]
struct WarnedPaths(Arc<Mutex<HashSet<PathBuf>>>);

impl WarnedPaths {
    /// True the first time `path` is seen, false on every repeat.
    fn first_time(&self, path: &Path) -> bool {
        self.0.lock().unwrap().insert(path.to_path_buf())
    }
}

/// A minimal valid silent WAV file (44-byte header, zero PCM frames) — the
/// audio counterpart of `placeholder_ddj_bytes`, for the handful of `.wav`
/// sounds an asset collection can name.
fn placeholder_wav_bytes() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44100;
    const BITS_PER_SAMPLE: u16 = 16;
    const CHANNELS: u16 = 1;
    let byte_rate = SAMPLE_RATE * CHANNELS as u32 * (BITS_PER_SAMPLE as u32 / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);

    let mut bytes = Vec::with_capacity(44);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&36u32.to_le_bytes()); // file size - 8, no data frames
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&CHANNELS.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&0u32.to_le_bytes()); // zero PCM bytes
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_wav_is_a_well_formed_44_byte_header() {
        let bytes = placeholder_wav_bytes();
        assert_eq!(bytes.len(), 44);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 0);
    }

    #[test]
    fn a_missing_path_is_reported_once() {
        let warned = WarnedPaths::default();
        let path = Path::new("snd/a.wav");
        assert!(warned.first_time(path), "the first miss is reported");
        assert!(!warned.first_time(path), "the same path again is not");
        assert!(warned.first_time(Path::new("snd/b.wav")), "another path is");
        assert!(!warned.clone().first_time(path), "a clone shares the set");
    }
}
