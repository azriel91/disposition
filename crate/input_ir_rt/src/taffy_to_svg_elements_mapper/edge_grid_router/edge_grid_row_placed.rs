use super::edge_grid_row_order::EdgeGridRowSpan;

/// A row of a router, and the edge that turns on the row.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridRowPlaced {
    /// Edge and columns of the row.
    pub(super) span: EdgeGridRowSpan,
    /// Rank axis coordinate of the row, e.g. `120.0`.
    pub(super) row_coordinate: f32,
}
