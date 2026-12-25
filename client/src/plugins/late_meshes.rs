//! Meshes that reach the GPU late are drawn all the same.
//!
//! `RenderAssetBytesPerFrame` (`main.rs`) spreads the uploads over the frames,
//! so a mesh may be there some frames after the entity that shows it. Bevy looks
//! at an entity when it comes into view. If the material is missing then, Bevy
//! notes the entity for the next frame; if the mesh is missing, it does not
//! (`specialize_material_meshes` in bevy_pbr 0.20.1, and the same for shadows
//! and the prepass). Such an entity stayed invisible until it left the view and
//! came back: in one start out of four the ground of Jangan was missing.
//!
//! Idea: in the frame in which a late mesh is there, its entities count as
//! changed, and Bevy looks at them again.

use std::collections::HashSet;

use bevy::pbr::RenderMeshInstances;
use bevy::prelude::*;
use bevy::render::camera::DirtySpecializations;
use bevy::render::mesh::RenderMesh;
use bevy::render::render_asset::{prepare_assets, ExtractedAssets, RenderAssets};
use bevy::render::{Render, RenderApp, RenderSystems};

pub struct LateMeshesPlugin;

impl Plugin for LateMeshesPlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.init_resource::<UploadedMeshes>().add_systems(
            Render,
            (
                note_extracted.before(prepare_assets::<RenderMesh>),
                show_late
                    .after(RenderSystems::PrepareMeshes)
                    .before(RenderSystems::Specialize),
            ),
        );
    }
}

/// The meshes on their way to the GPU.
#[derive(Resource, Default)]
struct UploadedMeshes {
    /// Of this frame. Most of them are there in the same frame.
    fresh: HashSet<AssetId<Mesh>>,
    /// Of an earlier frame, put off because its bytes were used up.
    late: HashSet<AssetId<Mesh>>,
}

fn note_extracted(
    extracted: Res<ExtractedAssets<RenderMesh>>,
    mut uploaded: ResMut<UploadedMeshes>,
) {
    let fresh = extracted.extracted.iter().map(|(id, _)| *id);
    uploaded.fresh.extend(fresh);
    uploaded.late.retain(|id| !extracted.removed.contains(id));
}

fn show_late(
    mut uploaded: ResMut<UploadedMeshes>,
    there: Res<RenderAssets<RenderMesh>>,
    instances: Res<RenderMeshInstances>,
    mut dirty: ResMut<DirtySpecializations>,
) {
    let UploadedMeshes { fresh, late } = &mut *uploaded;
    let (arrived, waiting): (HashSet<_>, HashSet<_>) =
        late.drain().partition(|id| there.get(*id).is_some());
    *late = waiting;
    late.extend(fresh.drain().filter(|id| there.get(*id).is_none()));
    if arrived.is_empty() {
        return;
    }
    let shows_one = |mesh: AssetId<Mesh>| arrived.contains(&mesh);
    match &*instances {
        RenderMeshInstances::CpuBuilding(instances) => dirty.changed_renderables.extend(
            instances
                .iter()
                .filter(|(_, instance)| shows_one(instance.mesh_asset_id()))
                .map(|(entity, _)| *entity),
        ),
        RenderMeshInstances::GpuBuilding(instances) => dirty.changed_renderables.extend(
            instances
                .iter()
                .filter(|(_, instance)| shows_one(instance.mesh_asset_id()))
                .map(|(entity, _)| *entity),
        ),
    }
}
