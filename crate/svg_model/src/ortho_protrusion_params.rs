use serde::{Deserialize, Serialize};

use crate::SpacerProtrusionParams;

/// Protrusion lengths for the from-node and to-node endpoints of an
/// orthogonal edge path, plus per-spacer protrusion depths.
///
/// A protrusion is the stretch of an edge path that leaves a node face,
/// perpendicular to the face, before the path first turns.
///
/// For edges routed through an edge grid, the protrusion ends on the row that
/// the edge turns on, and is `0.0` for a straight edge.
///
/// # Example values
///
/// ```rust,ignore
/// OrthoProtrusionParams {
///     from_protrusion: 12.0,
///     to_protrusion: 8.0,
///     spacer_protrusions: vec![
///         SpacerProtrusionParams { entry_protrusion: 12.0, exit_protrusion: 5.0 },
///     ],
/// }
/// ```
///
/// Edges that share a rank gap turn on separate rows, so their protrusions
/// differ.
#[cfg_attr(
    all(feature = "schemars", not(feature = "test")),
    derive(schemars::JsonSchema)
)]
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct OrthoProtrusionParams {
    /// Protrusion length in pixels at the from-node endpoint.
    ///
    /// `0.0` means no protrusion (the path routes directly from the
    /// contact point).
    pub from_protrusion: f32,

    /// Protrusion length in pixels at the to-node endpoint.
    ///
    /// `0.0` means no protrusion.
    pub to_protrusion: f32,

    /// Per-spacer protrusion depths, indexed in the same order as the
    /// `spacers` slice passed to `build_spacer_edge_path`.
    ///
    /// When the edge has no spacers, this is empty.
    pub spacer_protrusions: Vec<SpacerProtrusionParams>,
}
