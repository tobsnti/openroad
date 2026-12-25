use std::env;
use std::path::{Path, PathBuf};

use bevy::app::{App, Plugin};
use bevy::asset::io::AssetSourceBuilder;
use bevy::asset::AssetApp;
use bevy::ecs::resource::Resource;

use bevy_pk2::prelude::{Archive, Pk2Key};
use sro_formats::pk2::stamp::{stamp, ARCHIVES};

use crate::plugins::assets::fallback_reader::FallbackAssetReader;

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

pub struct SroAssetPlugin;

impl Plugin for SroAssetPlugin {
    fn build(&self, app: &mut App) {
        let sro_path = pk2_dir();
        println!("PK2 directory: {}", sro_path.display());

        // The archive key is the user's, not ours: it is not compiled in, so a
        // missing one is a configuration error rather than a fallback. This
        // runs before the window exists, so the message is all the user gets.
        let key = Pk2Key::resolve().unwrap_or_else(|err| panic!("{err}"));

        let archives = ARCHIVES.map(|name| Archive::open_or_panic(sro_path.join(name), &key));
        println!("PK2 stamp: {}", pk2_stamp(&sro_path, &archives));
        let [media_archive, map_archive, data_archive, music_archive, particles_archive] = archives;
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
