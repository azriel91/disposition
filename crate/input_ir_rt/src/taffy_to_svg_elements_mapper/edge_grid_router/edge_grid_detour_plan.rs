use super::{
    edge_grid_detour_count::EdgeGridDetourCount, edge_grid_row_order::EdgeGridRowSpan,
    EdgeGridRouteRow,
};

/// Changes that route edges between ranks around description boxes.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDetourPlan {
    /// Rows of each leg of each edge, with the turns that are moved.
    pub(super) rows: Vec<Vec<Vec<EdgeGridRouteRow>>>,
    /// Rows to add before each zone.
    pub(super) spans_before: Vec<Vec<EdgeGridRowSpan>>,
    /// Rows to add after each zone.
    pub(super) spans_after: Vec<Vec<EdgeGridRowSpan>>,
}

impl EdgeGridDetourPlan {
    /// Returns the number of rows that go around each zone.
    pub(super) fn detour_counts(&self) -> Vec<EdgeGridDetourCount> {
        self.spans_before
            .iter()
            .zip(&self.spans_after)
            .map(|(before, after)| EdgeGridDetourCount {
                before: before.len(),
                after: after.len(),
            })
            .collect()
    }
}
