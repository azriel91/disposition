use super::edge_grid_columns::EdgeGridLeg;

/// A leg of an edge that has to go around the description boxes of a rank gap.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeGridDetourRequest {
    /// Index of the edge being routed.
    pub(super) edge_index: usize,
    /// Index of the leg of the edge that passes the gap.
    pub(super) leg_index: usize,
    /// The leg that passes the gap.
    pub(super) leg: EdgeGridLeg,
    /// Column of the edge on the low rank side of the gap, e.g. `54.0`.
    pub(super) column_low: f32,
    /// Column of the edge on the high rank side of the gap, e.g. `139.0`.
    pub(super) column_high: f32,
}

impl EdgeGridDetourRequest {
    /// Returns the cross axis coordinate between the two columns.
    pub(super) fn column_middle(&self) -> f32 {
        (self.column_low + self.column_high) / 2.0
    }
}
