#[derive(Clone)]
#[allow(dead_code)]
pub struct LinkEdge {
    pub linked_obj_id: i16,
    pub linked_obj_edge_id: i16,
    pub edge_id: i16,
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct LinkEdges(pub Vec<LinkEdge>);
