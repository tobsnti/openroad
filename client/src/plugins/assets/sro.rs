use std::env;
use std::path::{Path, PathBuf};

use bevy::app::{App, Plugin};
use bevy::asset::io::AssetSourceBuilder;
use bevy::asset::AssetApp;
use bevy::ecs::resource::Resource;

use bevy_pk2::prelude::{Archive, Pk2Key, ResolveError};
use sro_formats::pk2::stamp::{stamp, ARCHIVES};
use sro_formats::pk2::{Error, CONFIG_FILE};

use crate::plugins::assets::fallback_reader::FallbackAssetReader;
use crate::start_error::StartError;

/// A shared handle on the opened Media.pk2 for consumers that need direct
/// archive access (directory listings) outside the asset-server path — e.g.
/// the minimap's `minimap_d` group discovery. Cloning shares the file handle
/// and index.
#[derive(Resource, Clone)]
pub struct MediaArchive(pub Archive);

/// The opened Data.pk2, for the two tables that sit outside Media's textdata
/// folder (`plugins::textdata::Tables`).
#[derive(Resource, Clone)]
pub struct DataArchive(pub Archive);

/// Where the user's PK2 archives are: `SRO_PK2_PATH`, else `SRO_PATH`, else
/// `./assets`. Everything that opens one resolves it here.
pub fn pk2_dir() -> PathBuf {
    env::var_os("SRO_PK2_PATH")
        .or_else(|| env::var_os("SRO_PATH"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let mut working_dir = env::current_dir().unwrap_or_default();
            working_dir.push("assets");
            working_dir
        })
}

/// Media.pk2 opened with the user's key, for readers outside the asset server
/// (the division info before the window exists, the headless net check). A
/// missing archive or key is an `Err` for the caller to report, not a panic.
pub fn open_media_pk2() -> Result<(PathBuf, Archive), String> {
    let path = pk2_dir().join("Media.pk2");
    let key = Pk2Key::resolve().map_err(|e| e.to_string())?;
    let archive = Archive::open(&path, &key).map_err(|e| format!("{}: {e:?}", path.display()))?;
    Ok((path, archive))
}

/// The data stamp of the archives (`sro_formats::pk2::stamp`), the hash
/// `data_manifest --pk2` prints for the same folder.
fn pk2_stamp(dir: &Path, archives: &[Archive]) -> String {
    let rows: Vec<_> = ARCHIVES
        .iter()
        .zip(archives)
        .map(|(name, archive)| {
            let len = std::fs::metadata(dir.join(name)).map_or(0, |m| m.len());
            (name.to_string(), len, archive.file_sizes())
        })
        .collect();
    stamp(&rows)
}

/// The game's archives as asset sources. They are opened before the app is
/// built ([`SroAssetPlugin::open`]), so that a missing one is a value `main`
/// can show the player.
pub struct SroAssetPlugin {
    /// In the order of [`ARCHIVES`].
    archives: [Archive; ARCHIVES.len()],
}

impl SroAssetPlugin {
    /// Opens the archives in `dir`, or says which part of the setup is missing.
    pub fn open(dir: &Path, key: Result<Pk2Key, ResolveError>) -> Result<Self, StartError> {
        println!("PK2 directory: {}", dir.display());
        let error = |what: String, help: &str| StartError {
            what,
            looked_in: dir.to_path_buf(),
            help: help.into(),
        };
        let missing: Vec<_> = ARCHIVES
            .into_iter()
            .filter(|name| !dir.join(name).is_file())
            .collect();
        if !missing.is_empty() {
            let what = if dir.is_dir() {
                format!("Archives of the game are missing: {}.", missing.join(", "))
            } else {
                "The folder with the archives of the game does not exist.".into()
            };
            return Err(error(
                what,
                &format!(
                    "Copy {} from your own Silkroad installation into this folder, or set \
                     SRO_PK2_PATH to the folder that holds them.",
                    ARCHIVES.join(", ")
                ),
            ));
        }

        // The archive key is the user's, not ours: it is not compiled in, so a
        // missing one is a configuration error rather than a fallback.
        let key = key.map_err(|why| StartError {
            what: match why {
                ResolveError::NotConfigured { .. } => {
                    "There is no key for the archives of the game.".into()
                }
                why => why.to_string(),
            },
            looked_in: std::path::absolute(CONFIG_FILE).unwrap_or_else(|_| CONFIG_FILE.into()),
            help: KEY_HELP.into(),
        })?;

        let mut archives = Vec::with_capacity(ARCHIVES.len());
        for name in ARCHIVES {
            archives.push(
                Archive::open(dir.join(name), &key).map_err(|why| match why {
                    Error::WrongKey => error(format!("The key does not open {name}."), KEY_HELP),
                    why => error(
                        format!("{name} cannot be read: {why:?}."),
                        "Copy the archive from your Silkroad installation again.",
                    ),
                })?,
            );
        }
        println!("PK2 stamp: {}", pk2_stamp(dir, &archives));
        let Ok::<[Archive; ARCHIVES.len()], _>(archives) = archives.try_into() else {
            unreachable!("one archive for each name");
        };
        Ok(Self { archives })
    }
}

const KEY_HELP: &str = "Write the key and the salt that belong to your archives under `pk2:` in \
                        config.yaml, both in quotes. config.example.yaml shows the place.";

impl Plugin for SroAssetPlugin {
    fn build(&self, app: &mut App) {
        let [media_archive, map_archive, data_archive, music_archive, particles_archive] =
            self.archives.clone();
        app.insert_resource(MediaArchive(media_archive.clone()));
        app.insert_resource(DataArchive(data_archive.clone()));
        // Wrapped in `FallbackAssetReader` so one missing `.ddj`/`.wav` file
        // substitutes a warned-about placeholder instead of leaving its
        // `LoadState` `Failed`, which would otherwise hang
        // `bevy_asset_loader`'s `AssetCollection` gate — and therefore the
        // loading screen — forever (see `fallback_reader` module docs).
        let media_reader = Box::new(FallbackAssetReader::new(media_archive));
        let map_reader = Box::new(FallbackAssetReader::new(map_archive));
        let music_reader = Box::new(FallbackAssetReader::new(music_archive));
        let data_reader = Box::new(FallbackAssetReader::new(data_archive));
        let particles_reader = Box::new(FallbackAssetReader::new(particles_archive));

        app.register_asset_source(
            "media",
            AssetSourceBuilder::new(move || media_reader.clone()),
        );
        app.register_asset_source("map", AssetSourceBuilder::new(move || map_reader.clone()));
        app.register_asset_source("data", AssetSourceBuilder::new(move || data_reader.clone()));
        app.register_asset_source(
            "music",
            AssetSourceBuilder::new(move || music_reader.clone()),
        );
        app.register_asset_source(
            "particles",
            AssetSourceBuilder::new(move || particles_reader.clone()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(dir: &Path, key: Result<Pk2Key, ResolveError>) -> StartError {
        match SroAssetPlugin::open(dir, key) {
            Err(error) => error,
            Ok(_) => panic!("{} holds no game", dir.display()),
        }
    }

    /// Folder, archives, key: each is named when it is what is missing.
    #[test]
    fn each_missing_part_of_the_setup_is_named() {
        let dir = std::env::temp_dir().join(format!("openroad-start-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let no_key = || {
            Err(ResolveError::NotConfigured {
                looked_in: CONFIG_FILE.into(),
            })
        };

        let no_folder = refusal(&dir, no_key());
        assert!(no_folder.what.contains("does not exist"), "{no_folder}");
        assert_eq!(no_folder.looked_in, dir);

        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(dir.join("Media.pk2"), "no archive").expect("write");
        let no_archive = refusal(&dir, no_key());
        assert!(no_archive.what.contains("Map.pk2"), "{no_archive}");
        assert!(!no_archive.what.contains("Media.pk2"), "{no_archive}");

        for name in ARCHIVES {
            std::fs::write(dir.join(name), "no archive").expect("write");
        }
        let without = refusal(&dir, no_key());
        assert!(without.what.contains("no key"), "{without}");
        assert!(without.looked_in.ends_with(CONFIG_FILE), "{without}");

        let broken = refusal(&dir, Ok(Pk2Key::from_config("sekret1", "00").unwrap()));
        assert!(broken.what.contains("Media.pk2 cannot be read"), "{broken}");
        assert!(!broken.to_string().contains("sekret1"), "{broken}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
