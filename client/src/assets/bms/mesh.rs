use bevy::math::Vec3;

use crate::assets::bms::navmesh::BmsNavMesh;
use crate::assets::bms::skeleton::MeshBones;
use crate::assets::bms::vertex::VertexData;

pub struct JMXVBMS {
    pub name: String,
    pub vertex_data: VertexData,
    pub indices: Vec<(u16, u16, u16)>,
    pub bounding_box: (Vec3, Vec3),
    pub navmesh: Option<BmsNavMesh>,
    pub material: String,
    pub bone_data: Option<MeshBones>,
}

impl JMXVBMS {
    /// True when this mesh carries usable per-vertex skinning data (bone weights
    /// for every vertex). The single authoritative predicate: spawn sites must
    /// insert `SkinnedMesh` iff they also built the mesh with `with_skinning`.
    pub fn has_skinning_data(&self) -> bool {
        self.bone_data
            .as_ref()
            .is_some_and(|bd| bd.bone_data.len() == self.vertex_data.vertices.len())
    }
}
