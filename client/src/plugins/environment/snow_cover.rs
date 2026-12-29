//! Snow that settles on the ground and on roofs while it snows
//! (`graphics.weather.snow_cover`).
//!
//! **Ours**, a wanted deviation (ADR-0009) the user asked for on 2026-12-28: the
//! original lets the flakes fall through the ground ([`super::precipitation`]) and
//! the ground and the roofs stay bare. `false` gives that back.
//!
//! Idea: no texture and no pass of its own. The ground shader already holds every
//! tile `tile2d.ifo` defines, the Karakorum snow among them
//! (`assets::m::tile_arrays`), so a cover is two numbers — how much has settled,
//! and which tile is snow — in the shared terrain params ([`TerrainSnowCover`]).
//! The shader blends flat ground towards that tile and leaves slopes their own
//! (`terrain_splat.wesl`). Buildings that bring a light picture take the same
//! cover and tile into their own shader ([`super::daylight`]).
//!
//! It snows when [`Weather`] says so: the zone's snow (`0x3809`) and the winter
//! event (`0x34BA`) both end up there.

use bevy::prelude::*;
use packets::agent::ingame::WEATHER_SNOW;

use super::weather::Weather;
use crate::assets::ifo::tile::TileInfoIndex;
use crate::assets::ifo::IFOAsset;
use crate::assets::m::block_splat_material::TerrainSnowCover;
use crate::plugins::config::ClientConfig;
use crate::plugins::map::assets::TileAssets;
use crate::GameState;

/// The tile the snow is drawn with: the plain snow field of the Karakorum set,
/// which `tile2d.ifo` itself types as snow. Found by name, so a drop that
/// numbers its tiles differently still finds it.
const SNOW_TILE: &str = "oakk_snow_sn_00.ddj";

/// Seconds of snowfall until flat ground is white, and seconds without until it
/// is bare again. **Ours**: a minute each reads as snow that settles and goes,
/// and the ground is never white for long after the last flake.
const SETTLES: f32 = 60.0;
const MELTS: f32 = 60.0;

/// The snow tile's id, or `None` where the player's `tile2d.ifo` has none — then
/// the ground stays bare.
#[derive(Resource)]
struct SnowTile(Option<u16>);

pub struct SnowCoverPlugin;

impl Plugin for SnowCoverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                find_snow_tile.run_if(not(resource_exists::<SnowTile>)),
                settle.run_if(resource_exists::<SnowTile>),
            )
                .chain()
                .run_if(in_state(GameState::Game)),
        );
    }
}

/// Looks the snow tile up once `tile2d.ifo` is resident.
fn find_snow_tile(
    tile_assets: Option<Res<TileAssets>>,
    ifo_assets: Res<Assets<IFOAsset>>,
    mut commands: Commands,
) {
    let Some(index) = tile_assets
        .and_then(|tiles| ifo_assets.get(&tiles.tile_index))
        .and_then(|ifo| ifo.tile_info_index.as_ref())
    else {
        return;
    };
    let tile = snow_tile(index);
    if tile.is_none() {
        warn!("snow cover: tile2d.ifo has no {SNOW_TILE}, the ground stays bare");
    }
    commands.insert_resource(SnowTile(tile));
}

fn snow_tile(index: &TileInfoIndex) -> Option<u16> {
    index
        .tiles
        .values()
        .find(|info| info.texture.as_os_str() == SNOW_TILE)
        .map(|info| info.id)
}

fn settle(
    time: Res<Time>,
    weather: Res<Weather>,
    config: Res<ClientConfig>,
    tile: Res<SnowTile>,
    mut cover: ResMut<TerrainSnowCover>,
) {
    let Some(tile) = tile.0 else {
        return;
    };
    let amount = if config.graphics.weather.snow_cover {
        let snowing = weather.kind == WEATHER_SNOW && weather.intensity > 0;
        settled(cover.amount, snowing, time.delta_secs())
    } else {
        0.0
    };
    cover.set_if_neq(TerrainSnowCover { amount, tile });
}

/// The cover `dt` seconds on: up while it snows, down while it does not, within
/// 0..1.
fn settled(amount: f32, snowing: bool, dt: f32) -> f32 {
    let step = if snowing { dt / SETTLES } else { -dt / MELTS };
    (amount + step).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::ifo::tile::TileInfo;

    #[test]
    fn a_minute_of_snow_whitens_the_ground_and_a_minute_without_bares_it() {
        let pass = |mut amount: f32, snowing: bool, seconds: u32| {
            for _ in 0..seconds {
                amount = settled(amount, snowing, 1.0);
            }
            amount
        };
        let almost = pass(0.0, true, 59);
        assert!(almost > 0.9 && almost < 1.0, "{almost}");
        assert_eq!(pass(almost, true, 2), 1.0);
        assert_eq!(pass(1.0, false, 61), 0.0);
    }

    #[test]
    fn the_snow_tile_is_found_by_its_name_not_its_id() {
        fn index(lines: &[&str]) -> TileInfoIndex {
            let tiles = lines.iter().map(|line| TileInfo::from(line.to_string()));
            TileInfoIndex {
                tiles: tiles.map(|info| (info.id, info)).collect(),
            }
        }
        let renumbered = index(&[
            r#"00104 0x00000003 "OAKK" "oakk_stone_01.ddj""#,
            r#"00007 0x00000009 "OAKK" "oakk_snow_sn_00.ddj""#,
        ]);
        assert_eq!(snow_tile(&renumbered), Some(7));
        let without = index(&[r#"00000 0x00000000 "CJfild" "c_dust_fld_01.ddj""#]);
        assert_eq!(snow_tile(&without), None);
    }
}
