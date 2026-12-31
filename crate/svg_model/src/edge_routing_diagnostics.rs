use serde::{Deserialize, Serialize};

use crate::{EdgeGridRowDiagnostic, EdgeRoutingDiagnostic};

/// Diagnostic intermediate data produced while routing edges.
///
/// Contains the pass-1, offset, slot index, protrusion, and edge grid row
/// values that edge routing computes and does not render.
///
/// The CLI's `edge-routing` data kind and the playground's "Edge Routing" tab
/// show this data, for diagnosing the routing algorithm.
///
/// # Example values
///
/// ```rust,ignore
/// EdgeRoutingDiagnostics {
///     edge_entries: vec![/* one EdgeRoutingDiagnostic per edge */],
///     edge_grid_rows: vec![/* one EdgeGridRowDiagnostic per turn */],
/// }
/// ```
#[cfg_attr(
    all(feature = "schemars", not(feature = "test")),
    derive(schemars::JsonSchema)
)]
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct EdgeRoutingDiagnostics<'id> {
    /// Per edge pass-1, offset, and protrusion diagnostics, in edge group then
    /// edge order.
    pub edge_entries: Vec<EdgeRoutingDiagnostic<'id>>,
    /// Rows that edges turn on, in router then row order.
    pub edge_grid_rows: Vec<EdgeGridRowDiagnostic<'id>>,
}

impl<'id> EdgeRoutingDiagnostics<'id> {
    /// Creates a new `EdgeRoutingDiagnostics`.
    pub fn new(
        edge_entries: Vec<EdgeRoutingDiagnostic<'id>>,
        edge_grid_rows: Vec<EdgeGridRowDiagnostic<'id>>,
    ) -> Self {
        Self {
            edge_entries,
            edge_grid_rows,
        }
    }
}
