use std::ops::{Deref, DerefMut};

use disposition_model_common::Map;
use serde::{Deserialize, Serialize};

use crate::edge::EdgeId;

/// Edges that are drawn along the path of another edge.
///
/// Each key is the ID of a follower edge, and each value is the ID of the
/// leader edge whose path the follower edge uses. Only the leader edge is
/// routed, and takes a contact point on each node face.
///
/// This is populated when [`RenderOptions::interaction_edge_path_mode`] is
/// `Single`.
///
/// [`RenderOptions::interaction_edge_path_mode`]:
/// disposition_model_common::RenderOptions::interaction_edge_path_mode
///
/// # Example
///
/// ```yaml
/// edge_path_shares:
///   edge_ix__t_a__t_b__1: edge_ix__t_a__t_b__0
/// ```
#[cfg_attr(
    all(feature = "schemars", not(feature = "test")),
    derive(schemars::JsonSchema)
)]
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct EdgePathShares<'id>(Map<EdgeId<'id>, EdgeId<'id>>);

impl<'id> EdgePathShares<'id> {
    /// Returns a new empty `EdgePathShares` map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the underlying map.
    pub fn into_inner(self) -> Map<EdgeId<'id>, EdgeId<'id>> {
        self.0
    }

    /// Returns true if no edges share a path.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns whether `edge_id` is drawn along another edge's path.
    pub fn is_follower(&self, edge_id: &EdgeId<'id>) -> bool {
        self.0.contains_key(edge_id)
    }

    /// Returns the IDs of the edges drawn along the path of `edge_id_leader`,
    /// in the order that they were inserted.
    pub fn followers_of<'f>(
        &'f self,
        edge_id_leader: &'f EdgeId<'id>,
    ) -> impl Iterator<Item = &'f EdgeId<'id>> {
        self.0
            .iter()
            .filter(move |(_, edge_id)| *edge_id == edge_id_leader)
            .map(|(edge_id_follower, _)| edge_id_follower)
    }

    /// Converts this `EdgePathShares` into one with a `'static` lifetime.
    ///
    /// If any inner `Cow` is borrowed, this will clone the string to create
    /// an owned version.
    pub fn into_static(self) -> EdgePathShares<'static> {
        EdgePathShares(
            self.0
                .into_iter()
                .map(|(edge_id_follower, edge_id_leader)| {
                    (edge_id_follower.into_static(), edge_id_leader.into_static())
                })
                .collect(),
        )
    }
}

impl<'id> Deref for EdgePathShares<'id> {
    type Target = Map<EdgeId<'id>, EdgeId<'id>>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'id> DerefMut for EdgePathShares<'id> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<'id> From<Map<EdgeId<'id>, EdgeId<'id>>> for EdgePathShares<'id> {
    fn from(inner: Map<EdgeId<'id>, EdgeId<'id>>) -> Self {
        Self(inner)
    }
}

impl<'id> FromIterator<(EdgeId<'id>, EdgeId<'id>)> for EdgePathShares<'id> {
    fn from_iter<I: IntoIterator<Item = (EdgeId<'id>, EdgeId<'id>)>>(iter: I) -> Self {
        Self(Map::from_iter(iter))
    }
}
