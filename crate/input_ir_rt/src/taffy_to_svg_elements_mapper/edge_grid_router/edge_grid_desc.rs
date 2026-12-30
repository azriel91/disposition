use disposition_ir_model::edge::EdgeId;

/// The description box of a U shaped edge, to be placed beside the edge's turn.
#[derive(Clone, Debug)]
pub(in super::super) struct EdgeGridDesc<'id> {
    /// ID of the described edge, e.g. `"edge_dep_a__c__0"`.
    pub(in super::super) edge_id: EdgeId<'id>,
    /// `taffy` node of the description box.
    pub(in super::super) taffy_node_id: taffy::NodeId,
    /// `(x, y)` where the edge leaves the node.
    pub(in super::super) start: (f32, f32),
    /// `(x, y)` where the edge enters the node.
    pub(in super::super) end: (f32, f32),
    /// Coordinate along the rank axis of the furthest face, on the side that
    /// the edge leaves, of the nodes in the described edge's rank.
    ///
    /// e.g. the `y` of the bottom of the tallest node in the rank, `84.0`.
    pub(in super::super) rank_face: f32,
}
