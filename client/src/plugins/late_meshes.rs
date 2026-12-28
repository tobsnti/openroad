//! Meshes that reach the GPU late are drawn all the same.
//!
//! `RenderAssetBytesPerFrame` (`main.rs`) spreads the uploads over the frames,
//! so a mesh may be there some frames after the entity that shows it. Bevy looks
//! at an entity when it comes into view. If the material is missing then, Bevy
//! notes the entity for the next frame; if the mesh is missing, it does not
//! (`specialize_material_meshes` in bevy_pbr 0.20.1, the same for shadows and
//! the prepass, and `specialize_material2d_meshes` for sprites). Such an entity
//! stayed invisible until it left the view and came back: in one start out of
//! four the ground of Jangan was missing. At a render scale the whole view of
//! the world is one sprite (`camera::apply_render_scale`). Its image alone may
//! use up the bytes of a frame, and then the world was a plane of one colour.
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
use bevy::sprite_render::RenderMesh2dInstances;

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
    sprites: Res<RenderMesh2dInstances>,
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
    let sprites = sprites.iter();
    let sprites = sprites.filter(|(_, instance)| shows_one(instance.mesh_asset_id));
    dirty
        .changed_renderables
        .extend(sprites.map(|(entity, _)| *entity));
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::math::Affine3A;
    use bevy::mesh::{BaseMeshPipelineKey, MeshVertexBufferLayouts};
    use bevy::render::mesh::RenderMeshBufferInfo;
    use bevy::render::sync_world::MainEntity;
    use bevy::sprite_render::{Mesh2dTransforms, RenderMesh2dInstance};

    use super::*;

    #[test]
    fn a_sprite_is_looked_at_again_when_its_mesh_comes_late() {
        let shape = Mesh::from(Rectangle::default());
        let quad = Assets::<Mesh>::default().add(shape.clone()).id();
        let on_the_gpu = RenderMesh {
            vertex_count: 4,
            aabb_center: Vec3::ZERO,
            buffer_info: RenderMeshBufferInfo::NonIndexed,
            key_bits: BaseMeshPipelineKey::empty(),
            layout: shape.get_mesh_vertex_buffer_layout(&mut MeshVertexBufferLayouts::default()),
        };
        let mut world = World::new();
        let sprite = MainEntity::from(world.spawn_empty().id());
        let mut sprites = RenderMesh2dInstances::default();
        let shown = RenderMesh2dInstance {
            transforms: Mesh2dTransforms {
                world_from_local: Affine3A::IDENTITY.into(),
                flags: 0,
            },
            material_bindings_index: default(),
            mesh_asset_id: quad,
            automatic_batching: true,
            tag: 0,
        };
        sprites.insert(sprite, shown);
        world.insert_resource(sprites);
        world.insert_resource(RenderMeshInstances::CpuBuilding(default()));
        world.init_resource::<RenderAssets<RenderMesh>>();
        world.init_resource::<DirtySpecializations>();
        world.insert_resource(UploadedMeshes {
            fresh: HashSet::from([quad]),
            late: default(),
        });

        let looked_at = |world: &mut World| {
            world.run_system_once(show_late).unwrap();
            let dirty = world.resource::<DirtySpecializations>();
            dirty.changed_renderables.contains(&sprite)
        };
        assert!(!looked_at(&mut world), "its mesh is not there yet");
        let mut there = world.resource_mut::<RenderAssets<RenderMesh>>();
        there.insert(quad, on_the_gpu);
        assert!(looked_at(&mut world));
    }
}
