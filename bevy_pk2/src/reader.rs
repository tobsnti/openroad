//! The Bevy side of a PK2 archive: an `AssetReader` over the Bevy-free
//! reader in `sro_formats::pk2`. A newtype, because Bevy's trait and the archive type would
//! otherwise have to live in the same crate.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::asset::io::{AssetReader, AssetReaderError, PathStream, Reader, VecReader};
use bevy::prelude::debug;
use bevy::reflect::TypePath;

use sro_formats::pk2::{normalize, Error, Pk2Key};

/// A PK2 archive as a Bevy asset source. Everything but the asset reading is
/// the inner archive's, reached through `Deref`.
#[derive(TypePath, Clone)]
pub struct Archive(pub sro_formats::pk2::Archive);

impl Deref for Archive {
    type Target = sro_formats::pk2::Archive;

    fn deref(&self) -> &sro_formats::pk2::Archive {
        &self.0
    }
}

impl Archive {
    /// See [`sro_formats::pk2::Archive::open`].
    pub fn open<P: AsRef<Path>>(path: P, key: &Pk2Key) -> Result<Archive, Error> {
        sro_formats::pk2::Archive::open(path, key).map(Archive)
    }

    /// See [`sro_formats::pk2::Archive::open_or_panic`].
    pub fn open_or_panic<P: AsRef<Path>>(path: P, key: &Pk2Key) -> Self {
        Archive(sro_formats::pk2::Archive::open_or_panic(path, key))
    }

    /// See [`sro_formats::pk2::Archive::configured`].
    pub fn configured<P: AsRef<Path>>(path: P) -> Self {
        Archive(sro_formats::pk2::Archive::configured(path))
    }
}

impl AssetReader for Archive {
    async fn read<'a>(&'a self, path: &'a Path) -> Result<Box<dyn Reader>, AssetReaderError> {
        debug!("reading path: {}", normalize(path).display());
        let entry = self
            .0
            .entry(path)
            .ok_or_else(|| AssetReaderError::NotFound(normalize(path)))?;
        let bytes = self.0.read_entry(path, entry)?;
        let reader: Box<dyn Reader> = Box::new(VecReader::new(bytes));
        Ok(reader)
    }

    async fn read_meta<'a>(&'a self, path: &'a Path) -> Result<Box<dyn Reader>, AssetReaderError> {
        debug!("reading meta path: {}", path.display());
        Err(AssetReaderError::NotFound(path.to_path_buf()))
    }

    async fn read_directory<'a>(
        &'a self,
        path: &'a Path,
    ) -> Result<Box<PathStream>, AssetReaderError> {
        let stripped_path = normalize(path);
        debug!("reading dir path: {}", stripped_path.display());

        let entry = match self.0.entry(path) {
            None => return Err(AssetReaderError::NotFound(path.to_path_buf())),
            Some(entry) => entry,
        };

        if !entry.is_dir() {
            return Err(AssetReaderError::Io(Arc::new(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                format!("{}", path.display()),
            ))));
        }

        // `root.directories` is keyed by the archive's original casing, so a
        // normalized (lowercase) path can miss it on a mixed-case archive;
        // fail gracefully rather than panic (directory listing isn't on the
        // load-by-path hot path).
        let dir = match self.0.root.directories.get(&stripped_path) {
            Some(dir) => dir,
            None => return Err(AssetReaderError::NotFound(path.to_path_buf())),
        };

        let entries: Vec<PathBuf> = dir
            .entries
            .keys()
            .map(|k| {
                let mut pb = path.to_path_buf();
                pb.push(k);
                pb.to_owned()
            })
            .collect();
        let read_dir: Box<PathStream> = Box::new(futures::stream::iter(entries));
        Ok(read_dir)
    }

    async fn is_directory<'a>(&'a self, path: &'a Path) -> Result<bool, AssetReaderError> {
        let stripped_path = normalize(path);
        debug!("is dir path: {}", stripped_path.display());

        let entry = match self.0.entry(path) {
            None => return Err(AssetReaderError::NotFound(path.to_path_buf())),
            Some(entry) => entry,
        };

        Ok(entry.is_dir())
    }
}
