use std::{fmt::Display, str::FromStr};

use serde::{Deserialize, Serialize};

/// How the paths of interaction edges between the same two nodes are drawn.
///
/// Edges are only drawn along a shared path when they are in the same edge
/// group, such as the request and response of a `symmetric` edge group.
///
/// # Examples
///
/// ```rust
/// use disposition_model_common::InteractionEdgePathMode;
///
/// let split = InteractionEdgePathMode::Split;
/// let single = InteractionEdgePathMode::Single;
/// assert_eq!(InteractionEdgePathMode::default(), split);
/// assert_ne!(split, single);
/// ```
#[cfg_attr(
    all(feature = "schemars", not(feature = "test")),
    derive(schemars::JsonSchema)
)]
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionEdgePathMode {
    /// Each edge is drawn along a separate path.
    #[default]
    Split,
    /// Edges between the same two nodes are drawn along one path, and
    /// animations show one edge at a time.
    ///
    /// The path, arrow head, halo, labels, and description of each edge are
    /// shown from the edge's turn until the next edge's turn.
    Single,
}

impl InteractionEdgePathMode {
    /// Returns `true` if this is the default (`Split`).
    pub fn is_default(&self) -> bool {
        matches!(self, InteractionEdgePathMode::Split)
    }

    /// Returns `true` if edges between the same two nodes share a path.
    pub fn is_single(&self) -> bool {
        matches!(self, InteractionEdgePathMode::Single)
    }
}

impl FromStr for InteractionEdgePathMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "split" => Ok(InteractionEdgePathMode::Split),
            "single" => Ok(InteractionEdgePathMode::Single),
            _ => Err(()),
        }
    }
}

impl Display for InteractionEdgePathMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InteractionEdgePathMode::Split => write!(f, "split"),
            InteractionEdgePathMode::Single => write!(f, "single"),
        }
    }
}
