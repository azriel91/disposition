use disposition_ir_model::{
    edge::{
        Edge, EdgeFaceAssignment, EdgeFaceAssignments, EdgeGroup, EdgeGroups, EdgeId,
        EdgePathShares,
    },
    entity::{EntityType, EntityTypes},
    node::NodeId,
};
use disposition_model_common::{edge::EdgeGroupId, Id, Map, RenderOptions};

use crate::EdgeIdGenerator;

/// Determines which interaction edges are drawn along the path of another
/// edge.
#[derive(Clone, Copy, Debug)]
pub struct EdgePathSharesCalculator;

impl EdgePathSharesCalculator {
    /// Returns the edges that are drawn along the path of another edge.
    ///
    /// When `interaction_edge_path_mode` is `Single`, the first interaction
    /// edge of an edge group between two nodes is the leader, and the later
    /// edges of the edge group between the same two nodes, in either
    /// direction, are its followers.
    ///
    /// Returns an empty map when `interaction_edge_path_mode` is `Split`.
    pub fn calculate<'id>(
        edge_groups: &EdgeGroups<'id>,
        entity_types: &EntityTypes<'id>,
        render_options: &RenderOptions,
    ) -> EdgePathShares<'id> {
        if !render_options.interaction_edge_path_mode.is_single() {
            return EdgePathShares::new();
        }

        edge_groups
            .iter()
            .flat_map(|(edge_group_id, edge_group)| {
                Self::calculate_edge_group(edge_group_id, edge_group, entity_types)
            })
            .collect()
    }

    /// Returns the `(follower, leader)` edge ID pairs of one edge group.
    fn calculate_edge_group<'id>(
        edge_group_id: &EdgeGroupId<'id>,
        edge_group: &EdgeGroup<'id>,
        entity_types: &EntityTypes<'id>,
    ) -> Vec<(EdgeId<'id>, EdgeId<'id>)> {
        let mut node_pair_to_leader = Map::<(&NodeId<'id>, &NodeId<'id>), EdgeId<'id>>::new();

        edge_group
            .iter()
            .enumerate()
            .filter_map(|(edge_index, edge)| {
                let edge_id = EdgeIdGenerator::generate(edge_group_id, edge_index);
                let is_interaction = entity_types
                    .get(AsRef::<Id<'_>>::as_ref(&edge_id))
                    .is_some_and(|edge_entity_types| {
                        edge_entity_types
                            .iter()
                            .any(EntityType::is_interaction_edge)
                    });
                if !is_interaction {
                    return None;
                }

                let node_pair = Self::node_pair(edge);
                match node_pair_to_leader.get(&node_pair) {
                    Some(edge_id_leader) => Some((edge_id, edge_id_leader.clone())),
                    None => {
                        node_pair_to_leader.insert(node_pair, edge_id);
                        None
                    }
                }
            })
            .collect()
    }

    /// Returns the endpoints of `edge`, in an order that does not depend on the
    /// direction of the edge.
    fn node_pair<'edge, 'id>(edge: &'edge Edge<'id>) -> (&'edge NodeId<'id>, &'edge NodeId<'id>) {
        if edge.from.as_str() <= edge.to.as_str() {
            (&edge.from, &edge.to)
        } else {
            (&edge.to, &edge.from)
        }
    }

    /// Replaces each follower's face assignment with its leader's assignment.
    ///
    /// The faces are swapped when the follower travels from the leader's `to`
    /// node.
    pub fn face_assignments_share<'id>(
        edge_face_assignments: &mut EdgeFaceAssignments<'id>,
        edge_groups: &EdgeGroups<'id>,
        edge_path_shares: &EdgePathShares<'id>,
    ) {
        if edge_path_shares.is_empty() {
            return;
        }

        let edge_id_to_edge: Map<EdgeId<'id>, &Edge<'id>> = edge_groups
            .iter()
            .flat_map(|(edge_group_id, edge_group)| {
                edge_group
                    .iter()
                    .enumerate()
                    .map(move |(edge_index, edge)| {
                        let edge_id = EdgeIdGenerator::generate(edge_group_id, edge_index);
                        (edge_id, edge)
                    })
            })
            .collect();

        edge_path_shares
            .iter()
            .for_each(|(edge_id_follower, edge_id_leader)| {
                let (Some(edge_follower), Some(edge_leader), Some(assignment_leader)) = (
                    edge_id_to_edge.get(edge_id_follower),
                    edge_id_to_edge.get(edge_id_leader),
                    edge_face_assignments.get(edge_id_leader),
                ) else {
                    return;
                };

                let EdgeFaceAssignment { from_face, to_face } = *assignment_leader;
                let assignment_follower = if edge_follower.from == edge_leader.from {
                    EdgeFaceAssignment { from_face, to_face }
                } else {
                    EdgeFaceAssignment {
                        from_face: to_face,
                        to_face: from_face,
                    }
                };
                edge_face_assignments.insert(edge_id_follower.clone(), assignment_follower);
            });
    }
}
