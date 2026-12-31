use disposition_ir_model::edge::EdgeId;

use super::edge_grid_axis_range::EdgeGridAxisRange;

/// A description box in `(cross, rank)` coordinates.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDescBox<'id> {
    /// ID of the described edge, e.g. `"edge_dep_a__c__0"`.
    pub(super) edge_id: EdgeId<'id>,
    /// `taffy` node of the container that the box is stacked in.
    pub(super) container_id: taffy::NodeId,
    /// Index of the router that the described edge turns in, e.g. `Some(0)`.
    ///
    /// `None` for a curved edge.
    pub(super) router_index: Option<usize>,
    /// Stretch of the box along the cross axis.
    pub(super) cross: EdgeGridAxisRange,
    /// Stretch of the box along the rank axis.
    pub(super) rank: EdgeGridAxisRange,
    /// Rank axis coordinate of the furthest face of the nodes in the described
    /// edge's rank, e.g. `84.0`.
    pub(super) rank_face: f32,
}
