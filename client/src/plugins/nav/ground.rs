//! What the terrain is made of. The sound of a step and its print go by it
//! [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sro_nav::to_local;

use super::NavLocation;
use crate::assets::ifo::tile::{TileInfo, TileType};
use crate::assets::ifo::IFOAsset;
use crate::assets::nvm::NvmAsset;
use crate::plugins::map::assets::TileAssets;
use crate::plugins::map::terrain::TerrainNavMeshData;

#[derive(SystemParam)]
pub struct Ground<'w, 's> {
    walkers: Query<'w, 's, (&'static GlobalTransform, &'static NavLocation)>,
    regions: Query<'w, 's, (&'static GlobalTransform, &'static TerrainNavMeshData)>,
    nav_meshes: Res<'w, Assets<NvmAsset>>,
    tiles: Option<Res<'w, TileAssets>>,
    ifo: Res<'w, Assets<IFOAsset>>,
}

impl Ground<'_, '_> {
    /// What `who` stands on, `None` where that is not the terrain.
    pub fn under(&self, who: Entity) -> Option<TileType> {
        let (place, location) = self.walkers.get(who).ok()?;
        if *location != NavLocation::Terrain {
            return None;
        }
        self.at(place.translation())?.tile_type()
    }

    /// The tile that lies at this place of the terrain, whatever its height.
    pub fn at(&self, place: Vec3) -> Option<&TileInfo> {
        let texture = self.regions.iter().find_map(|(origin, nav_mesh)| {
            let nav_mesh = self.nav_meshes.get(&nav_mesh.0)?;
            let local = to_local(origin.translation(), place);
            nav_mesh.tile_map.texture_at(local)
        })?;
        let index = self.ifo.get(&self.tiles.as_ref()?.tile_index)?;
        let index = index.tile_info_index.as_ref()?;
        index.tiles.get(&texture)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::assets::ifo::tile::TileInfoIndex;
    use crate::assets::nvm::tile_map::{Tile, TileMap};
    use crate::plugins::nav::spawn_flat_terrain;

    /// A flat region that is all of this ground.
    pub(crate) fn spawn_ground(app: &mut App, ground: TileType) {
        const TEXTURE: u16 = 5;
        app.init_resource::<Assets<NvmAsset>>();
        let region = spawn_flat_terrain(app, 0.0);
        let world = app.world_mut();
        let nav_mesh = world.get::<TerrainNavMeshData>(region).unwrap().0.clone();
        let tile = Tile {
            cell_id: 0,
            flag: 0,
            texture_id: TEXTURE,
        };
        let mut nav_meshes = world.resource_mut::<Assets<NvmAsset>>();
        nav_meshes.get_mut(&nav_mesh).unwrap().0.tile_map = TileMap(vec![tile; 96 * 96]);
        let kind = ground as u32;
        let line = format!("{TEXTURE:05} 0x{kind:08x} \"field\" \"field.ddj\"");
        let tiles = [(TEXTURE, TileInfo::from(line))].into();
        let index = IFOAsset {
            tile_info_index: Some(TileInfoIndex { tiles }),
            ..default()
        };
        let tile_index = world.get_resource_or_init::<Assets<IFOAsset>>().add(index);
        world.insert_resource(TileAssets {
            tiles: Vec::new(),
            tile_index,
        });
    }
}
