use disposition_ir_model::{edge::EdgeId, node::NodeId};

use super::edge_grid_row_group::EdgeGridRowGroup;

/// An edge that reserves a row in a rank gap.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridRouterEdge {
    /// ID of the edge, e.g. `"edge_dep_a__b__0"`.
    pub(super) edge_id: EdgeId<'static>,
    /// Node that the edge leaves, e.g. `"a"`.
    pub(super) node_id_from: NodeId<'static>,
    /// Node that the edge enters, e.g. `"b"`.
    pub(super) node_id_to: NodeId<'static>,
    /// Rows of the gap that the edge turns on.
    pub(super) row_group: EdgeGridRowGroup,
}

impl EdgeGridRouterEdge {
    /// Returns whether the two edges connect to a common node.
    pub(super) fn shares_node(&self, other: &Self) -> bool {
        [&self.node_id_from, &self.node_id_to]
            .into_iter()
            .any(|node_id| *node_id == other.node_id_from || *node_id == other.node_id_to)
    }
}
