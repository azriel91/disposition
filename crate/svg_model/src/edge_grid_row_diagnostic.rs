use disposition_ir_model::edge::EdgeId;
use serde::{Deserialize, Serialize};

/// A row of an `EdgeGridRouter` that an edge turns on.
///
/// Columns are cross axis coordinates and rows are rank axis coordinates, e.g.
/// `x` and `y` respectively for `RankDir::TopToBottom`.
///
/// # Example values
///
/// ```rust,ignore
/// EdgeGridRowDiagnostic {
///     router_index: 0,
///     row_index: 1,
///     edge_id: EdgeId::new("edge_dep_alice_bob__0")?,
///     row_coordinate: 120.0,
///     column_from: 54.0,
///     column_to: 139.0,
/// }
/// ```
#[cfg_attr(
    all(feature = "schemars", not(feature = "test")),
    derive(schemars::JsonSchema)
)]
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct EdgeGridRowDiagnostic<'id> {
    /// Index of the router, in the order the routers were added to the layout.
    pub router_index: usize,
    /// Index of the row in the router, counted from the row with the smallest
    /// rank axis coordinate.
    pub row_index: usize,
    /// ID of the edge that turns on the row.
    pub edge_id: EdgeId<'id>,
    /// Rank axis coordinate of the row.
    pub row_coordinate: f32,
    /// Cross axis coordinate the edge arrives at the row on.
    pub column_from: f32,
    /// Cross axis coordinate the edge leaves the row on.
    pub column_to: f32,
}
