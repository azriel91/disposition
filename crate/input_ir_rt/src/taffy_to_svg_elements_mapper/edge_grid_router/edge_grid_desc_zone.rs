use super::edge_grid_axis_range::EdgeGridAxisRange;

/// The description boxes stacked in one container.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDescZone {
    /// Indices of the boxes in the zone.
    pub(super) box_indices: Vec<usize>,
    /// Stretch of the boxes along the rank axis.
    pub(super) rank: EdgeGridAxisRange,
}

impl EdgeGridDescZone {
    /// Returns the rank axis coordinate of the middle of the zone.
    pub(super) fn rank_middle(&self) -> f32 {
        (self.rank.start + self.rank.end) / 2.0
    }
}
