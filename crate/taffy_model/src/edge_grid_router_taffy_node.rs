use disposition_ir_model::edge::EdgeId;

/// An `EdgeGridRouter` leaf beside one or between two node ranks.
///
/// The leaf reserves one row for each edge in `edge_ids`.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeGridRouterTaffyNode<'id> {
    /// `taffy` node ID of the router leaf.
    pub taffy_node_id: taffy::NodeId,
    /// Edges that reserve a row in the router, e.g.
    /// `["edge_dep_a__b__0", "edge_dep_a__c__0"]`.
    pub edge_ids: Vec<EdgeId<'id>>,
    /// Pixels from the middle of the leaf to the middle of its rows, along the
    /// rank axis, e.g. `-12.0`.
    ///
    /// Non-zero for a leaf between two items, whose space includes the flex
    /// `gap` before the leaf.
    pub center_offset: f32,
}
