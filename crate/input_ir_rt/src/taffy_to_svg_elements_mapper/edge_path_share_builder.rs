use disposition_ir_model::{
    edge::{EdgeGroup, EdgeId, EdgePathShares, EdgeRouteReversals},
    entity::{EntityType, EntityTypes},
};
use disposition_model_common::{edge::EdgeGroupId, Id, Map};

use crate::{
    taffy_to_svg_elements_mapper::{edge_model::EdgePathInfo, SvgEdgeInfosBuilder},
    AbsoluteCoordinates, EdgeIdGenerator,
};

/// Gives edges that share a path the routing results of the edge that was
/// routed.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgePathShareBuilder;

impl EdgePathShareBuilder {
    /// Returns the path information of every edge in the edge group, in the
    /// edge group's order.
    ///
    /// `edge_path_infos` only contains the routed edges. Each follower edge is
    /// inserted with its leader's path, reversed when the follower travels in
    /// the opposite direction.
    pub(super) fn edge_path_infos_followers_insert<'edge, 'id>(
        edge_group_id: &EdgeGroupId<'id>,
        edge_group: &'edge EdgeGroup<'id>,
        entity_types: &EntityTypes<'id>,
        edge_path_shares: &EdgePathShares<'id>,
        edge_route_reversals: &EdgeRouteReversals<'id>,
        edge_path_infos: Vec<EdgePathInfo<'edge, 'id>>,
    ) -> Vec<EdgePathInfo<'edge, 'id>> {
        if edge_path_shares.is_empty() {
            return edge_path_infos;
        }

        let mut edge_path_infos_routed = edge_path_infos.into_iter().peekable();
        let edge_path_infos_all = Vec::with_capacity(edge_group.len());

        edge_group.iter().enumerate().fold(
            edge_path_infos_all,
            |mut edge_path_infos_all, (edge_index, edge)| {
                let edge_id = EdgeIdGenerator::generate(edge_group_id, edge_index);
                let Some(edge_id_leader) = edge_path_shares.get(&edge_id) else {
                    let edge_path_info = edge_path_infos_routed
                        .next_if(|edge_path_info| edge_path_info.edge_id == edge_id);
                    edge_path_infos_all.extend(edge_path_info);
                    return edge_path_infos_all;
                };
                let Some(edge_path_info_leader) = edge_path_infos_all
                    .iter()
                    .find(|edge_path_info| edge_path_info.edge_id == *edge_id_leader)
                else {
                    return edge_path_infos_all;
                };

                let is_opposite_direction = if edge.is_self_loop() {
                    // The nodes are the same in both directions, so the edge
                    // types determine the direction.
                    Self::is_reverse_edge(&edge_id, entity_types)
                        != Self::is_reverse_edge(edge_id_leader, entity_types)
                } else {
                    let node_id_from = if edge_route_reversals.contains(&edge_id) {
                        &edge.to
                    } else {
                        &edge.from
                    };
                    let edge_leader = edge_path_info_leader.edge;
                    let node_id_from_leader = if edge_route_reversals.contains(edge_id_leader) {
                        &edge_leader.to
                    } else {
                        &edge_leader.from
                    };
                    node_id_from != node_id_from_leader
                };
                let path = if is_opposite_direction {
                    edge_path_info_leader.path.reverse_subpaths()
                } else {
                    edge_path_info_leader.path.clone()
                };
                let edge_type = SvgEdgeInfosBuilder::edge_type_determine(&edge_id, entity_types);
                let path_length = edge_path_info_leader.path_length;
                let ortho_protrusion_params = edge_path_info_leader.ortho_protrusion_params.clone();

                edge_path_infos_all.push(EdgePathInfo {
                    edge_id,
                    edge,
                    edge_type,
                    path,
                    path_length,
                    preceding_travel: 0.0,
                    ortho_protrusion_params,
                });
                edge_path_infos_all
            },
        )
    }

    /// Copies each leader's description position to its followers.
    ///
    /// Only descriptions that routing moves have an entry in
    /// `edge_description_positions`.
    pub(super) fn description_positions_share<'id>(
        edge_path_shares: &EdgePathShares<'id>,
        edge_description_positions: &mut Map<EdgeId<'id>, AbsoluteCoordinates>,
    ) {
        edge_path_shares
            .iter()
            .for_each(|(edge_id_follower, edge_id_leader)| {
                if let Some(&position) = edge_description_positions.get(edge_id_leader) {
                    edge_description_positions.insert(edge_id_follower.clone(), position);
                }
            });
    }

    /// Returns whether the edge is the response direction of a `symmetric`
    /// edge group.
    fn is_reverse_edge(edge_id: &EdgeId<'_>, entity_types: &EntityTypes<'_>) -> bool {
        entity_types
            .get(AsRef::<Id<'_>>::as_ref(edge_id))
            .is_some_and(|edge_entity_types| {
                edge_entity_types.contains(&EntityType::InteractionEdgeSymmetricReverseDefault)
            })
    }
}
