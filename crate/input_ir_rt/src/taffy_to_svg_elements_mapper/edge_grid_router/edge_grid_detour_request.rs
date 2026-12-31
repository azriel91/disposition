use super::edge_grid_columns::EdgeGridLeg;

/// A leg of an edge that has to go around the description boxes of a rank gap.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDetourRequest {
    /// Index of the edge being routed.
    pub(super) edge_index: usize,
    /// Index of the leg of the edge that passes the boxes.
    pub(super) leg_index: usize,
    /// The leg that passes the boxes.
    pub(super) leg: EdgeGridLeg,
    /// Column of the edge at the low rank coordinate end of the leg, e.g.
    /// `54.0`.
    pub(super) column_low: f32,
    /// Column of the edge at the high rank coordinate end of the leg, e.g.
    /// `139.0`.
    pub(super) column_high: f32,
    /// Indices of the zones that the leg passes.
    pub(super) zone_indices: Vec<usize>,
    /// Zone that the edge steps around by turning before the zone.
    pub(super) zone_index_before: Option<usize>,
    /// Zone that the edge steps back from by turning after the zone.
    pub(super) zone_index_after: Option<usize>,
}

impl EdgeGridDetourRequest {
    /// Returns the cross axis coordinate between the two columns.
    pub(super) fn column_middle(&self) -> f32 {
        (self.column_low + self.column_high) / 2.0
    }
}
