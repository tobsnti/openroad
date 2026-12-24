use crate::nvm::link_edge::LinkEdges;
use crate::nvm::map_object::MapObject;

#[derive(Clone)]
#[allow(dead_code)]
pub struct NavMeshObjInst {
    pub object: MapObject,
    pub link_edges: LinkEdges,
}
