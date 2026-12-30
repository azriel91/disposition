use disposition_ir_model::edge::EdgeId;

use super::edge_grid_axis_range::EdgeGridAxisRange;

/// A description box in `(cross, rank)` coordinates.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDescBox<'id> {
    /// ID of the described edge, e.g. `"edge_dep_a__c__0"`.
    pub(super) edge_id: EdgeId<'id>,
    /// Index of the router in the box's rank gap, e.g. `Some(0)`.
    ///
    /// `None` when no orthogonal edge turns in or crosses the gap.
    pub(super) router_index: Option<usize>,
    /// Cross axis coordinate of the middle of the edge's turn, e.g. `179.0`.
    pub(super) turn_middle: f32,
    /// Rank axis coordinate where the edge leaves the node, e.g. `66.0`.
    pub(super) rank_contact: f32,
    /// Stretch of the box's container along the cross axis.
    pub(super) cross_bounds: EdgeGridAxisRange,
    /// Pixels the box takes up along the cross axis.
    pub(super) cross_length: f32,
    /// Stretch of the box along the rank axis.
    pub(super) rank: EdgeGridAxisRange,
    /// Stretch of the rank gap's router and description containers along the
    /// rank axis.
    pub(super) band: EdgeGridAxisRange,
}
