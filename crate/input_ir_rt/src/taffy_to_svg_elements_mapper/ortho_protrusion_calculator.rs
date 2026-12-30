use disposition_ir_model::{
    entity::EntityTypes,
    node::{NodeId, NodeNestingInfos, NodeRank, NodeRanksNested},
};
use disposition_model_common::{
    edge::{ARC_RADIUS, MAX_GAP_FRACTION, MIN_PROTRUSION_PX, TO_PROTRUSION_MIN_PX},
    entity::EntityType,
    Map, RankDir,
};
use disposition_svg_model::{OrthoProtrusionParams, SpacerProtrusionParams, SvgNodeInfo};
use disposition_taffy_model::{
    taffy::TaffyTree, EdgeIdToEdgeDescriptionTaffyNodes, EdgeIdToEdgeSpacerTaffyNodes, TaffyNodeCtx,
};

use disposition_ir_model::node::NodeFace;

use super::svg_edge_infos_builder::{EdgeGroupPass1, EdgePass1Info};

use crate::taffy_to_svg_elements_mapper::{
    edge_model::{NodeIdAndFace, NodeIdAndFaceToContactPointOffsets},
    edge_path_builder_pass_1::SpacerCoordinates,
    SpacerCoordinatesResolver, SvgNodeInfoByNodeId,
};

use self::ortho_protrusion_geometry::OrthoProtrusionGeometry;

mod ortho_protrusion_geometry;

/// The high-level category of a node for grouping protrusion calculations.
///
/// Protrusions and spacer computations are independent per category:
/// thing-node edges only consider other thing nodes when computing rank
/// gap boundaries and sibling extents; tag-node edges only consider tag nodes;
/// process-node edges only consider process and process step nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum NodeCategory {
    Thing,
    Tag,
    Process,
    Other,
}

/// Which endpoint of an edge a divergent-sibling adjustment applies to.
#[derive(Clone, Copy, Debug)]
enum AdjustEndpoint {
    From,
    To,
}

/// A single endpoint queued for divergent-sibling staggering.
///
/// Collected per [`DivergentSiblingRowKey`] in
/// `protrusions_adjust_for_divergent_siblings` so endpoints clearing the same
/// row receive distinct, staggered protrusion depths.
struct EndpointAdjustment {
    /// Index into `all_pass1_groups`.
    group_idx: usize,
    /// Index into the group's `pass1_infos`.
    edge_idx: usize,
    /// Whether the `from` or `to` protrusion field is written.
    endpoint: AdjustEndpoint,
    /// Cross-axis coordinate of the endpoint's node, used to order the stagger
    /// (deepest-first, descending).
    cross_axis_coord: f32,
    /// The endpoint's own divergent-sibling clearance.
    min_protrusion: f32,
}

/// Identifies a single divergent-ancestor sibling row that an endpoint's
/// protrusion must clear.
///
/// Endpoints that share the same row key clear the **same** set of sibling
/// nodes in the same direction, so their divergent-sibling clearance is
/// (near-)identical. Without staggering they collapse to the same protrusion
/// depth and their lateral routing segments overlap. Grouping by this key lets
/// `protrusions_adjust_for_divergent_siblings` assign each a distinct depth.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DivergentSiblingRowKey<'id> {
    /// Parent container of the divergent ancestor (`None` for the root level).
    parent_container: Option<NodeId<'id>>,
    /// Rank of the divergent ancestor within `parent_container`.
    div_ancestor_rank: NodeRank,
    /// Face the endpoint protrudes from (separates from-side and to-side rows).
    face: NodeFace,
    /// Category of the endpoint node (thing / tag / process / other).
    category: NodeCategory,
}

/// The divergent-sibling clearance for one endpoint, plus the sibling row it
/// clears.
///
/// Returned by
/// [`OrthoProtrusionCalculator::min_protrusion_divergent_sibling_extent`].
struct DivergentSiblingExtent<'id> {
    /// Minimum protrusion (from the node's inner face) needed to clear the
    /// divergent-ancestor sibling row.
    min_protrusion: f32,
    /// The sibling row this endpoint clears (used to group endpoints that must
    /// be staggered to distinct depths).
    row_key: DivergentSiblingRowKey<'id>,
}

/// Computes orthogonal protrusion parameters for edges that are not routed
/// through an edge grid.
///
/// The protrusion is a short perpendicular stub drawn when an orthogonal edge
/// exits a node face, before the path turns. `EdgeGridRouter` determines the
/// turns of edges that cross rank gaps, so this calculator covers:
///
/// * Cycle edges and self loops on faces across the rank axis, e.g. `Left` /
///   `Right` for `RankDir::TopToBottom`. Edges on the same face and rank are
///   stacked at distinct depths.
/// * Same rank edges that pass through spacers.
/// * Edges between entity types, which do not share a rank gap.
pub(super) struct OrthoProtrusionCalculator;

impl OrthoProtrusionCalculator {
    /// Returns the protrusion parameters of every edge in every group.
    ///
    /// The returned `Vec` is parallel to `all_pass1_groups`, and each inner
    /// `Vec` is parallel to the group's `pass1_infos`.
    ///
    /// # Parameters
    ///
    /// * `all_pass1_groups`: all edge groups with pass-1 metadata.
    /// * `face_offsets_by_node_face`: per-face offset vectors from
    ///   `face_offsets_compute`.
    /// * `group_is_direct`: whether each group is drawn with a direct
    ///   curvature, which does not use protrusions.
    /// * `interaction_edge_halo_stroke_width`: stroke width in pixels of the
    ///   interaction edge halo, e.g. `8.0`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn calculate<'id>(
        rank_dir: RankDir,
        all_pass1_groups: &[EdgeGroupPass1<'_, 'id>],
        from_slot_indices_all: &[Vec<Option<usize>>],
        to_slot_indices_all: &[Vec<Option<usize>>],
        face_offsets_by_node_face: &NodeIdAndFaceToContactPointOffsets<'id>,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
        edge_spacer_taffy_nodes: &EdgeIdToEdgeSpacerTaffyNodes<'id>,
        edge_description_taffy_nodes: &EdgeIdToEdgeDescriptionTaffyNodes<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        entity_types: &EntityTypes<'id>,
        group_is_direct: &[bool],
        interaction_edge_halo_stroke_width: f32,
    ) -> Vec<Vec<OrthoProtrusionParams>> {
        let mut result: Vec<Vec<OrthoProtrusionParams>> = all_pass1_groups
            .iter()
            .map(|group| vec![OrthoProtrusionParams::default(); group.pass1_infos.len()])
            .collect();

        let mut all_spacer_coordinates = Vec::with_capacity(all_pass1_groups.len());
        for (group_idx, group) in all_pass1_groups.iter().enumerate() {
            let group_spacer_coordinates = group
                .pass1_infos
                .iter()
                .map(|pass1_info| {
                    // Dependency edges have no interaction edge halo, so their
                    // description contact does not need a halo clearance
                    // pullback.
                    let description_halo_stroke_width = if pass1_info.is_interaction {
                        interaction_edge_halo_stroke_width
                    } else {
                        0.0
                    };
                    SpacerCoordinatesResolver::resolve(
                        rank_dir,
                        &pass1_info.edge_id,
                        taffy_tree,
                        edge_spacer_taffy_nodes,
                        edge_description_taffy_nodes,
                        description_halo_stroke_width,
                    )
                })
                .collect::<Vec<_>>();

            if !group_is_direct[group_idx] {
                group
                    .pass1_infos
                    .iter()
                    .zip(&group_spacer_coordinates)
                    .enumerate()
                    .for_each(|(edge_idx, (pass1_info, spacer_coordinates))| {
                        result[group_idx][edge_idx].spacer_protrusions =
                            vec![SpacerProtrusionParams::default(); spacer_coordinates.len()];

                        if pass1_info.is_cycle_edge {
                            return;
                        }
                        if pass1_info.rank_from == pass1_info.rank_to {
                            if !spacer_coordinates.is_empty() {
                                Self::same_rank_edge_protrusions_write(
                                    group_idx,
                                    edge_idx,
                                    pass1_info,
                                    spacer_coordinates,
                                    svg_node_info_map,
                                    node_nesting_infos,
                                    &mut result,
                                );
                            }
                            return;
                        }
                        let params = &mut result[group_idx][edge_idx];
                        params.from_protrusion = MIN_PROTRUSION_PX;
                        params.to_protrusion = TO_PROTRUSION_MIN_PX;
                    });
            }
            all_spacer_coordinates.push(group_spacer_coordinates);
        }

        Self::protrusions_adjust_for_divergent_siblings(
            all_pass1_groups,
            &all_spacer_coordinates,
            node_nesting_infos,
            node_ranks_nested,
            svg_node_info_map,
            entity_types,
            &mut result,
        );

        Self::protrusions_nest_symmetric_pair_bends(
            all_pass1_groups,
            &all_spacer_coordinates,
            from_slot_indices_all,
            to_slot_indices_all,
            face_offsets_by_node_face,
            svg_node_info_map,
            &mut result,
        );

        Self::protrusions_assign_cycle_edges(
            all_pass1_groups,
            from_slot_indices_all,
            face_offsets_by_node_face,
            &mut result,
        );

        result
    }

    /// Sets both protrusions of each cycle edge to one depth, forming a U
    /// shape.
    ///
    /// Edges that do not have sibling nodes to clear are grouped by face and
    /// rank, and stacked `MIN_PROTRUSION_PX` apart, starting at
    /// `TO_PROTRUSION_MIN_PX` to leave room for the arrow head.
    fn protrusions_assign_cycle_edges<'id>(
        all_pass1_groups: &[EdgeGroupPass1<'_, 'id>],
        from_slot_indices_all: &[Vec<Option<usize>>],
        face_offsets_by_node_face: &NodeIdAndFaceToContactPointOffsets<'id>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        struct UnstackedEntry {
            group_idx: usize,
            edge_idx: usize,
            face_offset: f32,
            cross_axis: f32,
            face_order: u8,
            rank_from: NodeRank,
        }

        let mut unstacked: Vec<UnstackedEntry> = Vec::new();

        for (group_idx, group) in all_pass1_groups.iter().enumerate() {
            let from_slot_indices = &from_slot_indices_all[group_idx];
            for (edge_idx, pass1_info) in group.pass1_infos.iter().enumerate() {
                if !pass1_info.is_cycle_edge {
                    continue;
                }
                let Some(from_face) = pass1_info.from_face else {
                    continue;
                };

                let params = &mut result[group_idx][edge_idx];
                if params.to_protrusion > 0.0 || params.from_protrusion > 0.0 {
                    let depth = params
                        .to_protrusion
                        .max(params.from_protrusion)
                        .max(MIN_PROTRUSION_PX);
                    params.from_protrusion = depth;
                    params.to_protrusion = depth;
                    continue;
                }

                let face_offset = Self::face_offset_resolve(
                    pass1_info,
                    from_slot_indices[edge_idx],
                    true,
                    face_offsets_by_node_face,
                );
                let cross_axis = OrthoProtrusionGeometry::cross_axis_coord(
                    pass1_info.from_node_x,
                    pass1_info.from_node_y,
                    from_face,
                );
                let face_order = match from_face {
                    NodeFace::Top => 0,
                    NodeFace::Bottom => 1,
                    NodeFace::Left => 2,
                    NodeFace::Right => 3,
                };
                unstacked.push(UnstackedEntry {
                    group_idx,
                    edge_idx,
                    face_offset,
                    cross_axis,
                    face_order,
                    rank_from: pass1_info.rank_from,
                });
            }
        }

        unstacked.sort_by(|a, b| {
            (a.face_order, a.rank_from)
                .cmp(&(b.face_order, b.rank_from))
                .then_with(|| a.face_offset.total_cmp(&b.face_offset))
                .then_with(|| a.cross_axis.total_cmp(&b.cross_axis))
        });

        unstacked
            .chunk_by(|a, b| (a.face_order, a.rank_from) == (b.face_order, b.rank_from))
            .for_each(|entries| {
                let entry_count = entries.len();
                entries.iter().enumerate().for_each(|(slot, entry)| {
                    // The first sorted entry draws the outermost arc.
                    let depth =
                        TO_PROTRUSION_MIN_PX + (entry_count - 1 - slot) as f32 * MIN_PROTRUSION_PX;
                    let params = &mut result[entry.group_idx][entry.edge_idx];
                    params.from_protrusion = depth;
                    params.to_protrusion = depth;
                });
            });
    }

    /// Sets the minimum `from_protrusion` / `to_protrusion` for a same rank,
    /// non cycle edge that passes through spacers, e.g. through its
    /// `edge_description_container`.
    ///
    /// Without a `to_protrusion`, the last bend can be drawn inside the arrow
    /// head.
    fn same_rank_edge_protrusions_write<'id>(
        group_idx: usize,
        edge_idx: usize,
        pass1_info: &EdgePass1Info<'_, 'id>,
        spacer_coordinates: &[SpacerCoordinates],
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        let params = &mut result[group_idx][edge_idx];

        if let Some(from_face) = pass1_info.from_face {
            let from_rank_gap_px = Self::rank_gap_px(
                pass1_info,
                from_face,
                true,
                svg_node_info_map,
                spacer_coordinates,
                node_nesting_infos,
            );
            let from_envelope_clearance =
                Self::envelope_clearance_for(&pass1_info.edge.from, from_face, svg_node_info_map);
            let from_floor = MIN_PROTRUSION_PX
                .min((from_rank_gap_px + from_envelope_clearance) * MAX_GAP_FRACTION);
            params.from_protrusion = from_floor + from_envelope_clearance;
        }

        if let Some(to_face) = pass1_info.to_face {
            let to_rank_gap_px = Self::rank_gap_px(
                pass1_info,
                to_face,
                false,
                svg_node_info_map,
                spacer_coordinates,
                node_nesting_infos,
            );
            let to_envelope_clearance =
                Self::envelope_clearance_for(&pass1_info.edge.to, to_face, svg_node_info_map);
            let to_protrusion_min = TO_PROTRUSION_MIN_PX
                .min((to_rank_gap_px + to_envelope_clearance) * MAX_GAP_FRACTION);
            params.to_protrusion = to_envelope_clearance.max(to_protrusion_min);
        }
    }

    /// Resolves the face offset for a single endpoint.
    fn face_offset_resolve<'id>(
        pass1_info: &EdgePass1Info<'_, 'id>,
        slot_index: Option<usize>,
        is_from: bool,
        face_offsets_by_node_face: &NodeIdAndFaceToContactPointOffsets<'id>,
    ) -> f32 {
        let (node_id, face) = if is_from {
            (&pass1_info.edge.from, pass1_info.from_face)
        } else {
            (&pass1_info.edge.to, pass1_info.to_face)
        };

        let Some(face) = face else { return 0.0 };
        let Some(slot_index) = slot_index else {
            return 0.0;
        };

        let node_id_and_face = NodeIdAndFace {
            node_id: node_id.clone(),
            face,
        };

        face_offsets_by_node_face
            .get(&node_id_and_face)
            .and_then(|offsets| offsets.get(slot_index))
            .unwrap_or(0.0)
    }

    /// Computes the pixel distance in the rank direction for one
    /// endpoint of an edge.
    ///
    /// For the "from" endpoint, this is the distance from the
    /// from-node's face center to the first spacer entry (or the
    /// to-node's face center if there are no spacers), capped at the
    /// distance to the other node's divergent ancestor boundary.
    ///
    /// For the "to" endpoint, this is the distance from the to-node's
    /// face center to the last spacer exit (or the from-node's face
    /// center if there are no spacers), capped at the distance to the
    /// other node's divergent ancestor boundary.
    ///
    /// Capping at the divergent ancestor boundary prevents the
    /// slot-assigned protrusion from exceeding the actual inter-rank
    /// gap when nodes are deeply nested inside containers. Without the
    /// cap, the protrusion tip can land at or past the destination
    /// container boundary, and combined with the divergent-sibling
    /// adjustment on the opposite endpoint, both protrusion tips end
    /// up at the same coordinate. This suppresses proper Z/S bends and
    /// arc-rounded corners.
    fn rank_gap_px<'id>(
        pass1_info: &EdgePass1Info<'_, 'id>,
        face: NodeFace,
        is_from: bool,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        spacer_coordinates: &[SpacerCoordinates],
        node_nesting_infos: &NodeNestingInfos<'id>,
    ) -> f32 {
        // Get node coordinates.
        let from_info = svg_node_info_map.get(&pass1_info.edge.from);
        let to_info = svg_node_info_map.get(&pass1_info.edge.to);

        let (from_x, from_y) = from_info
            .map(|info| {
                OrthoProtrusionGeometry::face_center(
                    info,
                    pass1_info.from_face.unwrap_or(NodeFace::Bottom),
                )
            })
            .unwrap_or((pass1_info.from_node_x, pass1_info.from_node_y));

        let (to_x, to_y) = to_info
            .map(|info| {
                OrthoProtrusionGeometry::face_center(
                    info,
                    pass1_info.to_face.unwrap_or(NodeFace::Top),
                )
            })
            .unwrap_or((pass1_info.to_node_x, pass1_info.to_node_y));

        let full_dist = if is_from {
            if spacer_coordinates.is_empty() {
                OrthoProtrusionGeometry::axis_distance(from_x, from_y, to_x, to_y, face)
            } else {
                let first_spacer = &spacer_coordinates[0];
                OrthoProtrusionGeometry::axis_distance(
                    from_x,
                    from_y,
                    first_spacer.entry_x,
                    first_spacer.entry_y,
                    face,
                )
            }
        } else {
            if spacer_coordinates.is_empty() {
                OrthoProtrusionGeometry::axis_distance(to_x, to_y, from_x, from_y, face)
            } else {
                let last_spacer = &spacer_coordinates[spacer_coordinates.len() - 1];
                OrthoProtrusionGeometry::axis_distance(
                    to_x,
                    to_y,
                    last_spacer.exit_x,
                    last_spacer.exit_y,
                    face,
                )
            }
        };

        // Cap at the boundary of the other divergent ancestor.
        //
        // When from/to nodes are deeply nested inside containers, the
        // full face-to-face distance inflates `max_protrusion` beyond
        // the actual inter-rank gap. The slot-assigned protrusion can
        // then exceed the gap distance, and combined with the
        // divergent-sibling adjustment on the opposite endpoint, both
        // protrusion tips land at the same coordinate. This suppresses
        // the proper Z/S bend and its arc-rounded corners.
        //
        // The fix: cap the distance at the boundary of the other
        // node's divergent ancestor facing this node. For a Bottom-face
        // protrusion, this is the Top face of the other divergent
        // ancestor. This limits `max_protrusion` to the inter-rank gap
        // between the two outermost containers.
        let (this_node_id, other_node_id) = if is_from {
            (&pass1_info.edge.from, &pass1_info.edge.to)
        } else {
            (&pass1_info.edge.to, &pass1_info.edge.from)
        };
        let lca_depth = Self::lca_depth(this_node_id, other_node_id, node_nesting_infos);
        let dist = if let Some(other_div_ancestor_id) =
            Self::divergent_ancestor_id(other_node_id, lca_depth, node_nesting_infos)
            && let Some(&other_ancestor_info) = svg_node_info_map.get(other_div_ancestor_id)
        {
            let (this_face_x, this_face_y) = if is_from {
                (from_x, from_y)
            } else {
                (to_x, to_y)
            };
            // The other ancestor's face pointing toward this node
            // is the opposite of the protrusion direction.
            let other_opposite_face = match face {
                NodeFace::Bottom => NodeFace::Top,
                NodeFace::Top => NodeFace::Bottom,
                NodeFace::Right => NodeFace::Left,
                NodeFace::Left => NodeFace::Right,
            };
            let (other_bx, other_by) =
                OrthoProtrusionGeometry::face_center(other_ancestor_info, other_opposite_face);
            let capped = OrthoProtrusionGeometry::axis_distance(
                this_face_x,
                this_face_y,
                other_bx,
                other_by,
                face,
            );
            full_dist.min(capped)
        } else {
            full_dist
        };

        // For spacer crossing edges, the gap starts at the envelope face, so
        // the node's edge label wrapper is not part of it.
        if spacer_coordinates.is_empty() {
            dist
        } else {
            let own_clearance = Self::envelope_clearance_for(this_node_id, face, svg_node_info_map);
            (dist - own_clearance).max(0.0)
        }
    }

    /// Returns the own edge-label wrapper width (envelope clearance) on `face`
    /// for the node identified by `node_id`, or `0.0` when its layout is not
    /// available.
    ///
    /// This is the depth of the node's own edge-label slot on that face -- the
    /// distance from the inner node face to the envelope face.
    fn envelope_clearance_for<'id>(
        node_id: &NodeId<'id>,
        face: NodeFace,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
    ) -> f32 {
        svg_node_info_map
            .get(node_id)
            .map(|&info| Self::own_envelope_clearance(info, face))
            .unwrap_or(0.0)
    }

    /// Returns the depth of a node's own edge-label slot on `face` -- the
    /// distance from the node's inner face to its envelope face along the
    /// protrusion axis.
    ///
    /// An endpoint protrusion must be at least this long so the Z/S bend
    /// clears the node's own edge label (including the markdown content
    /// padding) rather than overlapping it.
    ///
    /// Also reused by `EdgePathBuilderPass2::build` to size the envelope
    /// stub for direct-curvature edges, which otherwise get no protrusion at
    /// all -- see `doc/src/edge_paths.md`'s "Edge Curvature" section.
    pub(super) fn own_envelope_clearance(info: &SvgNodeInfo<'_>, face: NodeFace) -> f32 {
        let face_sign: f32 = match face {
            NodeFace::Bottom | NodeFace::Right => 1.0,
            NodeFace::Top | NodeFace::Left => -1.0,
        };
        (face_sign
            * (Self::face_coord_for_endpoint(info, face) - Self::face_coord_for_node(info, face)))
        .max(0.0)
    }

    /// Adjusts protrusion values to clear sibling nodes of the Divergent
    /// ancestor of each edge endpoint, staggering endpoints that clear the
    /// **same** sibling row so they do not collapse to one depth.
    ///
    /// For each edge, the from-endpoint's protrusion must be large enough
    /// that the routing segment is in the gap between the tallest sibling
    /// node (at the same rank as the Divergent ancestor) and the to-node.
    /// Symmetric logic applies for the to-endpoint.
    ///
    /// # Why staggering is needed
    ///
    /// Two edges between nested nodes can share the same inter-rank gap and
    /// both clear the **same** divergent-ancestor sibling row (e.g. two edges
    /// from different sibling containers into a third nested container). The
    /// per-endpoint clearance is then (near-)identical for both, so a naive
    /// per-edge `max` puts both edges on
    /// one depth -- their lateral routing segments then overlap.
    ///
    /// To avoid this, endpoints are grouped by [`DivergentSiblingRowKey`] (the
    /// sibling row they clear). Within each group the protrusions are staggered
    /// `MIN_PROTRUSION_PX` apart, deepest-first by cross-axis coordinate. A
    /// group of size one reduces to `max(protrusion, min_clearance)`.
    ///
    /// Cycle edges are excluded from the grouping and keep the independent
    /// `max` path; they are equalised / stacked separately in
    /// `protrusions_assign_cycle_edges`.
    ///
    /// # Future alternative (not implemented)
    ///
    /// Staggering every endpoint that clears a row is conservative: edges whose
    /// lateral (cross-axis) spans do not actually intersect could safely share
    /// a depth. A tighter packing would compute each edge's lateral span
    /// and only force differing depths for edges whose spans overlap
    /// (interval-graph coloring), at the cost of materially more complexity
    /// and harder cross-rank-direction determinism.
    fn protrusions_adjust_for_divergent_siblings<'id>(
        all_pass1_groups: &[EdgeGroupPass1<'_, 'id>],
        all_spacer_coordinates: &[Vec<Vec<SpacerCoordinates>>],
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        entity_types: &EntityTypes<'id>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        // Non-cycle endpoint adjustments, grouped by the sibling row they
        // clear. Endpoints in the same group are staggered to distinct
        // depths.
        let mut row_groups: Map<DivergentSiblingRowKey<'id>, Vec<EndpointAdjustment>> = Map::new();

        for (group_idx, group) in all_pass1_groups.iter().enumerate() {
            for (edge_idx, pass1_info) in group.pass1_infos.iter().enumerate() {
                // Same-rank non-cycle edges that share the same direct parent
                // (adjacent siblings) use nearest-face routing with zero
                // protrusion and do not need the divergent-sibling adjustment.
                //
                // Cross-container same-rank non-cycle edges (e.g. a nested node
                // connecting to an adjacent sibling container or root-level
                // node) still need the adjustment so the protrusion exits the
                // source container. These edges have endpoints at different
                // nesting depths or in different parent containers.
                if pass1_info.rank_from == pass1_info.rank_to && !pass1_info.is_cycle_edge {
                    let same_parent = {
                        let from_chain = node_nesting_infos
                            .get(&pass1_info.edge.from)
                            .map(|ni| ni.ancestor_chain.as_slice())
                            .unwrap_or(&[]);
                        let to_chain = node_nesting_infos
                            .get(&pass1_info.edge.to)
                            .map(|ni| ni.ancestor_chain.as_slice())
                            .unwrap_or(&[]);
                        // Same parent: equal depth AND identical ancestor chain
                        // up to (but not including) the node itself.
                        let from_parent = from_chain.len().saturating_sub(1);
                        let to_parent = to_chain.len().saturating_sub(1);
                        from_parent == to_parent
                            && from_chain.get(..from_parent) == to_chain.get(..to_parent)
                    };
                    if same_parent {
                        continue;
                    }
                }
                // When the edge has spacers (rank-based LCA-gap spacers or
                // cross-container spacers), they already handle routing through
                // the from-node's and to-node's containers. The from / to
                // protrusion then only needs to reach the nearest spacer, not
                // exit the entire container. Applying the divergent-sibling
                // adjustment in this case would force the protrusion all the
                // way to the container's far boundary, causing
                // the path to overshoot the spacer and produce
                // a zigzag.
                let edge_has_spacers = all_spacer_coordinates
                    .get(group_idx)
                    .and_then(|g| g.get(edge_idx))
                    .map(|spacers| !spacers.is_empty())
                    .unwrap_or(false);

                // === From endpoint === //
                if !edge_has_spacers
                    && let Some(from_face) = pass1_info.from_face
                    && let Some(extent) = Self::min_protrusion_divergent_sibling_extent(
                        &pass1_info.edge.from,
                        &pass1_info.edge.to,
                        from_face,
                        node_nesting_infos,
                        node_ranks_nested,
                        svg_node_info_map,
                        entity_types,
                    )
                {
                    Self::divergent_sibling_adjustment_record(
                        pass1_info,
                        group_idx,
                        edge_idx,
                        AdjustEndpoint::From,
                        from_face,
                        extent,
                        &mut row_groups,
                        result,
                    );
                }

                // === To endpoint === //
                if !edge_has_spacers
                    && let Some(to_face) = pass1_info.to_face
                    && let Some(extent) = Self::min_protrusion_divergent_sibling_extent(
                        &pass1_info.edge.to,
                        &pass1_info.edge.from,
                        to_face,
                        node_nesting_infos,
                        node_ranks_nested,
                        svg_node_info_map,
                        entity_types,
                    )
                {
                    Self::divergent_sibling_adjustment_record(
                        pass1_info,
                        group_idx,
                        edge_idx,
                        AdjustEndpoint::To,
                        to_face,
                        extent,
                        &mut row_groups,
                        result,
                    );
                }
            }
        }

        // === Apply staggered depths per sibling row === //
        Self::protrusions_adjust_stagger_row_groups(row_groups, result);
    }

    /// Records one endpoint's divergent-sibling adjustment.
    ///
    /// Cycle edges keep the independent `max(protrusion, min_clearance)` path
    /// (they are equalised in `protrusions_assign_cycle_edges`); non-cycle
    /// endpoints are queued into `row_groups` for staggering. Endpoints whose
    /// clearance is `0.0` already extend past their sibling row and need no
    /// adjustment.
    #[allow(clippy::too_many_arguments)]
    fn divergent_sibling_adjustment_record<'id>(
        pass1_info: &EdgePass1Info<'_, 'id>,
        group_idx: usize,
        edge_idx: usize,
        endpoint: AdjustEndpoint,
        face: NodeFace,
        extent: DivergentSiblingExtent<'id>,
        row_groups: &mut Map<DivergentSiblingRowKey<'id>, Vec<EndpointAdjustment>>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        if extent.min_protrusion <= 0.0 {
            return;
        }

        if pass1_info.is_cycle_edge {
            // Cycle edges keep the independent max path; they are equalised
            // in `protrusions_assign_cycle_edges`.
            let params = &mut result[group_idx][edge_idx];
            match endpoint {
                AdjustEndpoint::From => {
                    params.from_protrusion = params.from_protrusion.max(extent.min_protrusion);
                }
                AdjustEndpoint::To => {
                    params.to_protrusion = params.to_protrusion.max(extent.min_protrusion);
                }
            }
            return;
        }

        let (node_x, node_y) = match endpoint {
            AdjustEndpoint::From => (pass1_info.from_node_x, pass1_info.from_node_y),
            AdjustEndpoint::To => (pass1_info.to_node_x, pass1_info.to_node_y),
        };
        let cross_axis_coord = OrthoProtrusionGeometry::cross_axis_coord(node_x, node_y, face);

        row_groups
            .entry(extent.row_key)
            .or_default()
            .push(EndpointAdjustment {
                group_idx,
                edge_idx,
                endpoint,
                cross_axis_coord,
                min_protrusion: extent.min_protrusion,
            });
    }

    /// Staggers the queued endpoint adjustments so endpoints clearing the same
    /// sibling row receive distinct protrusion depths.
    ///
    /// Each endpoint's base clearance is its **own** `min_protrusion`, which
    /// already encodes reaching the shared sibling-row extreme coordinate from
    /// that endpoint's own face. Endpoints are ordered deepest-first by
    /// cross-axis coordinate (descending, matching the `side_sort` tie-break in
    /// `side_sort`) and spaced `MIN_PROTRUSION_PX` apart so endpoints
    /// landing at the same extreme coordinate get distinct depths. The result
    /// is `max`-ed onto the existing protrusion so a larger existing value is
    /// kept.
    ///
    /// The per-endpoint base (rather than a group-wide `max` of clearances) is
    /// required because `min_protrusion` is a *relative* delta from each
    /// endpoint's own face to a shared absolute target. Endpoints in one row
    /// group can sit at different face coordinates (e.g. nodes nested in
    /// containers of different widths), so `max`-ing the relative deltas and
    /// applying the result to every endpoint over-shoots the endpoints that are
    /// closer to the target -- driving their protrusion tips far past the
    /// sibling row.
    fn protrusions_adjust_stagger_row_groups<'id>(
        mut row_groups: Map<DivergentSiblingRowKey<'id>, Vec<EndpointAdjustment>>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        for endpoints in row_groups.values_mut() {
            // Deepest-first by cross-axis descending; break ties by edge
            // identity for determinism.
            endpoints.sort_by(|a, b| {
                b.cross_axis_coord
                    .partial_cmp(&a.cross_axis_coord)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.group_idx.cmp(&b.group_idx))
                    .then(a.edge_idx.cmp(&b.edge_idx))
            });

            let n = endpoints.len();
            for (i, endpoint) in endpoints.iter().enumerate() {
                // Each endpoint clears its own sibling-row extent, then is
                // staggered apart so endpoints landing at the same extreme
                // coordinate receive distinct depths.
                let staggered = endpoint.min_protrusion + (n - 1 - i) as f32 * MIN_PROTRUSION_PX;
                let params = &mut result[endpoint.group_idx][endpoint.edge_idx];
                match endpoint.endpoint {
                    AdjustEndpoint::From => {
                        params.from_protrusion = params.from_protrusion.max(staggered);
                    }
                    AdjustEndpoint::To => {
                        params.to_protrusion = params.to_protrusion.max(staggered);
                    }
                }
            }
        }
    }

    /// Computes the minimum protrusion needed for `node_id`'s endpoint to
    /// clear all sibling nodes of the node's Divergent ancestor at the LCA
    /// level, along with the [`DivergentSiblingRowKey`] identifying that
    /// sibling row.
    ///
    /// The Divergent ancestor is the ancestor of `node_id` that is a direct
    /// child of the LCA of (`node_id`, `other_node_id`).
    ///
    /// Returns `None` when no adjustment applies (e.g. the node has no
    /// divergent ancestor, its rank or layout is unavailable, or it has no
    /// same-rank siblings). The returned `min_protrusion` may still be `0.0`
    /// when the endpoint already extends past its sibling row.
    ///
    /// # Parameters
    ///
    /// * `node_id_from`: the endpoint node whose protrusion is being computed.
    /// * `node_id_to`: the opposite endpoint of the edge (used to find the
    ///   LCA).
    /// * `face`: the face at which `node_id_from` protrudes.
    fn min_protrusion_divergent_sibling_extent<'id>(
        node_id_from: &NodeId<'id>,
        node_id_to: &NodeId<'id>,
        face: NodeFace,
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        entity_types: &EntityTypes<'id>,
    ) -> Option<DivergentSiblingExtent<'id>> {
        // 1. Compute LCA depth.
        let lca_depth = Self::lca_depth(node_id_from, node_id_to, node_nesting_infos);

        // 2. Find divergent ancestor of node_id.
        let divergent_ancestor_id_from =
            Self::divergent_ancestor_id(node_id_from, lca_depth, node_nesting_infos)?;

        // 3. Find parent container of divergent ancestor (None = root level).
        let divergent_ancestor_parent_id_from = node_nesting_infos
            .get(divergent_ancestor_id_from)
            .and_then(|node_nesting_info| {
                node_nesting_info
                    .ancestor_chain
                    .len()
                    .checked_sub(2)
                    .map(|parent_index| &node_nesting_info.ancestor_chain[parent_index])
            });

        // 4. Get rank of divergent ancestor in its parent container.
        let node_ranks = node_ranks_nested.ranks_for(divergent_ancestor_parent_id_from)?;
        let &div_ancestor_rank = node_ranks.get(divergent_ancestor_id_from)?;

        // 5. Collect same-rank siblings of the same node category (including
        //    the divergent ancestor). Nodes from other categories (e.g. process
        //    nodes) are excluded so that thing-node edges are not routed around
        //    process nodes.
        //
        //    The divergent ancestor of `other_node_id` at the LCA level is also
        //    excluded. For forward-facing cross-container edges (adjacent
        // divergent    ancestors), the protrusion only needs to clear
        // the source's own container    boundary, not route around the
        // target container. Excluding the target's    divergent
        // ancestor prevents over-protrusion that would make
        //    `from_protrusion_capped` zero out the source protrusion.
        //
        //    Additionally, siblings outside the range between the `from` and
        // `to`    divergent ancestors (by nesting-path index) are
        // excluded. For adjacent    divergent-ancestor pairs, the
        // protrusion only needs to exit the source    container and
        // reach the gap to the destination -- not route around any
        //    further containers past the destination. Only siblings that lie on
        // the    same side as the `from` ancestor (up to and including
        // the `to` ancestor    position) are considered. The
        // nesting-path index reliably reflects the    structural
        // ordering without relying on layout coordinates.
        //
        //    For cycle edges, `protrusions_assign_cycle_edges` takes the max of
        // both    endpoints' protrusions, so excluding the target's ancestor
        // from the from-    computation is compensated by the to-computation
        // (which excludes the    from-ancestor instead), and the max
        // covers all nodes correctly.
        let node_category = Self::node_category(node_id_from, entity_types);
        let divergent_ancestor_id_to =
            Self::divergent_ancestor_id(node_id_to, lca_depth, node_nesting_infos);
        // Look up the nesting-path index of the `from` divergent ancestor at
        // the LCA level. This bounds the sibling range to nodes structurally
        // between the two divergent ancestors.
        let divergent_ancestor_index_from: Option<usize> = node_nesting_infos
            .get(divergent_ancestor_id_from)
            .and_then(|nni| nni.nesting_path.get(lca_depth).copied());
        // Look up the nesting-path index of the `to` divergent ancestor at the
        // LCA level, if present.
        let divergent_ancestor_index_to: Option<usize> = divergent_ancestor_id_to
            .and_then(|divergent_ancestor_id_to| node_nesting_infos.get(divergent_ancestor_id_to))
            .and_then(|nni| nni.nesting_path.get(lca_depth).copied());
        let same_rank_siblings: Vec<&NodeId<'id>> = node_ranks
            .iter()
            // Only include siblings that are at the same rank as the divergent_ancestor.
            .filter(|&(_, sibling_rank)| *sibling_rank == div_ancestor_rank)
            // Only include siblings that are of the same category as the divergent_ancestor.
            .filter(|(node_id_sibling, _)| {
                Self::node_category(node_id_sibling, entity_types) == node_category
            })
            // Only include siblings that are not the `to` divergent ancestor.
            .filter(|(node_id_sibling, _)| divergent_ancestor_id_to != Some(*node_id_sibling))
            // Only include siblings whose nesting-path index does not lie
            // past the `to` divergent ancestor (i.e., keep siblings on the
            // same side as the `from` ancestor, up to and including the `to`
            // ancestor position). Siblings beyond the `to` ancestor lie past
            // the destination container and should not influence the minimum
            // protrusion.
            .filter(|(node_id_sibling, _)| {
                let (Some(index_from), Some(index_to)) =
                    (divergent_ancestor_index_from, divergent_ancestor_index_to)
                else {
                    return true;
                };
                let Some(sibling_index) = node_nesting_infos
                    .get(*node_id_sibling)
                    .and_then(|nni| nni.nesting_path.get(lca_depth).copied())
                else {
                    return true;
                };
                if index_from <= index_to {
                    sibling_index <= index_to
                } else {
                    sibling_index >= index_to
                }
            })
            .map(|(id, _)| id)
            .collect();

        // 6. Get face coordinate of node_id (the coordinate of the face in the
        //    rank/protrusion direction).
        let &node_info_from = svg_node_info_map.get(node_id_from)?;
        // The protrusion length is applied from the node's inner (geometric)
        // face, not its envelope face, so measure `node_face_coord` from node
        // bounds. The sibling extents below stay on envelope bounds (and the
        // node itself is part of that sibling set), so the protrusion still
        // clears each node's full label area -- including the markdown content
        // padding -- before the Z/S bend.
        let node_face_coord = Self::face_coord_for_node(node_info_from, face);

        // 7. Find extreme sibling coordinate in the protrusion direction.
        let sibling_extreme =
            Self::same_rank_sibling_extreme(&same_rank_siblings, face, svg_node_info_map)?;

        // 8. Compute minimum protrusion:
        //
        //     `face_sign * (sibling_extreme - node_face_coord)`
        //
        //     - For Bottom/Right faces (sign = +1): `min = sibling_extreme -
        //       node_face_coord.`
        //     - For Top/Left faces (sign = -1): `min = node_face_coord -
        //       sibling_extreme.`
        let face_sign: f32 = match face {
            NodeFace::Bottom | NodeFace::Right => 1.0,
            NodeFace::Top | NodeFace::Left => -1.0,
        };
        let min_protrusion = (face_sign * (sibling_extreme - node_face_coord)).max(0.0);

        // The row key groups endpoints that clear this same sibling row so they
        // can be staggered to distinct depths (see
        // `protrusions_adjust_for_divergent_siblings`).
        Some(DivergentSiblingExtent {
            min_protrusion,
            row_key: DivergentSiblingRowKey {
                parent_container: divergent_ancestor_parent_id_from.cloned(),
                div_ancestor_rank,
                face,
                category: node_category,
            },
        })
    }

    /// Returns the coordinate of a node's envelope face along the protrusion
    /// axis.
    ///
    /// Uses envelope bounds (which include edge label wrapper slots) so that
    /// protrusions clear the full label area, not just the inner node
    /// rectangle.
    ///
    /// For `Bottom` face: the bottom edge y-coordinate of the envelope.
    /// For `Top` face: the top edge y-coordinate of the envelope.
    /// For `Right` face: the right edge x-coordinate of the envelope.
    /// For `Left` face: the left edge x-coordinate of the envelope.
    fn face_coord_for_endpoint(info: &SvgNodeInfo<'_>, face: NodeFace) -> f32 {
        match face {
            NodeFace::Bottom => info.envelope_y + info.envelope_height_collapsed,
            NodeFace::Top => info.envelope_y,
            NodeFace::Right => info.envelope_x + info.envelope_width,
            NodeFace::Left => info.envelope_x,
        }
    }

    /// Returns the coordinate of a node's inner (non-envelope) face along the
    /// protrusion axis -- the actual point from which the edge stub protrudes.
    ///
    /// Unlike [`face_coord_for_endpoint`](Self::face_coord_for_endpoint), this
    /// excludes the envelope's edge-label wrapper slots, because the
    /// `from_protrusion` / `to_protrusion` length is applied from the node's
    /// geometric face (see `OrthoProtrusionGeometry::face_center` and the edge
    /// path builder), not from the envelope boundary.
    ///
    /// For `Bottom` face: the bottom edge y-coordinate of the node.
    /// For `Top` face: the top edge y-coordinate of the node.
    /// For `Right` face: the right edge x-coordinate of the node.
    /// For `Left` face: the left edge x-coordinate of the node.
    fn face_coord_for_node(info: &SvgNodeInfo<'_>, face: NodeFace) -> f32 {
        match face {
            NodeFace::Bottom => info.y + info.height_collapsed,
            NodeFace::Top => info.y,
            NodeFace::Right => info.x + info.width,
            NodeFace::Left => info.x,
        }
    }

    /// Returns the extreme coordinate of the same-rank sibling nodes in the
    /// protrusion direction.
    ///
    /// For `Bottom`/`Right` faces: returns the maximum far-edge coordinate
    /// (max of bottom edges or right edges across all siblings).
    ///
    /// For `Top`/`Left` faces: returns the minimum near-edge coordinate
    /// (min of top edges or left edges across all siblings).
    ///
    /// Returns `None` if no sibling has a known layout in `svg_node_info_map`.
    fn same_rank_sibling_extreme<'id>(
        sibling_ids: &[&NodeId<'id>],
        face: NodeFace,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
    ) -> Option<f32> {
        sibling_ids.iter().fold(None, |extreme, id| {
            let Some(&info) = svg_node_info_map.get(*id) else {
                return extreme;
            };
            let coord = Self::face_coord_for_endpoint(info, face);
            Some(match extreme {
                None => coord,
                Some(existing) => match face {
                    NodeFace::Bottom | NodeFace::Right => existing.max(coord),
                    NodeFace::Top | NodeFace::Left => existing.min(coord),
                },
            })
        })
    }

    /// Returns the depth of the Lowest Common Ancestor (LCA) of two nodes.
    ///
    /// The LCA depth is the number of common ancestors the two nodes share.
    /// A depth of 0 means the LCA is the diagram root (no shared ancestors),
    /// so the Divergent ancestors are the nodes' first ancestors (or themselves
    /// for root-level nodes).
    ///
    /// # Examples
    ///
    /// For root-level nodes `a` and `b`: returns `0` (no common ancestors).
    ///
    /// For siblings `c/child_0` and `c/child_1`: returns `1` (one common
    /// ancestor: `c`).
    fn lca_depth<'id>(
        from_id: &NodeId<'id>,
        to_id: &NodeId<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
    ) -> usize {
        let from_chain = match node_nesting_infos.get(from_id) {
            Some(info) => info.ancestor_chain.as_slice(),
            None => return 0,
        };
        let to_chain = match node_nesting_infos.get(to_id) {
            Some(info) => info.ancestor_chain.as_slice(),
            None => return 0,
        };

        // Exclude the nodes themselves (last element of each chain).
        let from_ancestors = from_chain.len().saturating_sub(1);
        let to_ancestors = to_chain.len().saturating_sub(1);

        from_chain[..from_ancestors]
            .iter()
            .zip(to_chain[..to_ancestors].iter())
            .take_while(|(a, b)| a == b)
            .count()
    }

    /// Returns the divergent ancestor ID of `node_id` at the given LCA depth.
    ///
    /// The divergent ancestor is the ancestor of `node_id` that is a direct
    /// child of the LCA. For root-level nodes (LCA is the diagram root, depth
    /// = 0), this is the node's first ancestor (or itself if root-level).
    ///
    /// Returns `None` if the node is not found in `node_nesting_infos` or the
    /// ancestor chain does not have an element at `lca_depth`.
    fn divergent_ancestor_id<'a, 'id>(
        node_id: &'a NodeId<'id>,
        lca_depth: usize,
        node_nesting_infos: &'a NodeNestingInfos<'id>,
    ) -> Option<&'a NodeId<'id>> {
        let chain = &node_nesting_infos.get(node_id)?.ancestor_chain;
        chain.get(lca_depth)
    }

    /// Returns the [`NodeCategory`] of a node from its entity types.
    ///
    /// - `ThingDefault` nodes are [`NodeCategory::Thing`].
    /// - `TagDefault` nodes are [`NodeCategory::Tag`].
    /// - `ProcessDefault` and `ProcessStepDefault` nodes are
    ///   [`NodeCategory::Process`].
    /// - All other nodes are [`NodeCategory::Other`].
    fn node_category<'id>(node_id: &NodeId<'id>, entity_types: &EntityTypes<'id>) -> NodeCategory {
        entity_types
            .get(node_id.as_ref())
            .map_or(NodeCategory::Other, |types| {
                if types.contains(&EntityType::ThingDefault) {
                    NodeCategory::Thing
                } else if types.contains(&EntityType::TagDefault) {
                    NodeCategory::Tag
                } else if types.contains(&EntityType::ProcessDefault)
                    || types.contains(&EntityType::ProcessStepDefault)
                {
                    NodeCategory::Process
                } else {
                    NodeCategory::Other
                }
            })
    }

    /// Nests the bends of a symmetric edge pair so they do not cross.
    ///
    /// A symmetric pair is two opposite-direction edges between the same two
    /// nodes, attached to the same pair of opposite-aligned faces (e.g.
    /// `u.Right` / `v.Left`), at the same rank, non-cycle, and without spacers.
    /// Each edge's bend (the mid-leg of its Z) sits at its to-endpoint's
    /// protrusion tip. When one of the nodes is nested, both bends are forced
    /// into the narrow inter-container gap and can interleave -- each edge's
    /// long routing leg crossing the other's bend, producing a double crossing
    /// (e.g. `0012` in the top/bottom flow).
    ///
    /// When the pair's bends cross, this collapses each edge to a clean nested
    /// Z by setting `to_protrusion = gap - from_protrusion - 2 * ARC_RADIUS`,
    /// so each edge's bend lands just inside its own from-side
    /// container-clearance point (near its from-node). The from-protrusions
    /// already clear their containers and the from-nodes are on opposite
    /// sides of the gap, so the collapsed bends nest instead of
    /// interleaving. The small `2 * ARC_RADIUS` gap between the two
    /// protrusion tips keeps the bend rendering as a rounded
    /// Z. The adjustment is applied only when it removes a crossing the pair
    /// currently has, leaving every other pair untouched.
    fn protrusions_nest_symmetric_pair_bends<'id>(
        all_pass1_groups: &[EdgeGroupPass1<'_, 'id>],
        all_spacer_coordinates: &[Vec<Vec<SpacerCoordinates>>],
        from_slot_indices_all: &[Vec<Option<usize>>],
        to_slot_indices_all: &[Vec<Option<usize>>],
        face_offsets_by_node_face: &NodeIdAndFaceToContactPointOffsets<'id>,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        for (group_idx, group) in all_pass1_groups.iter().enumerate() {
            // Collect this group's edges that can take part in a symmetric
            // pair.
            let candidates: Vec<usize> = group
                .pass1_infos
                .iter()
                .enumerate()
                .filter(|(edge_idx, pass1_info)| {
                    !pass1_info.is_cycle_edge
                        && pass1_info.rank_from == pass1_info.rank_to
                        && pass1_info.from_face.is_some()
                        && pass1_info.to_face.is_some()
                        && all_spacer_coordinates[group_idx][*edge_idx].is_empty()
                })
                .map(|(edge_idx, _)| edge_idx)
                .collect();

            for (i, &edge_idx_a) in candidates.iter().enumerate() {
                for &edge_idx_b in &candidates[i + 1..] {
                    let pass1_a = &group.pass1_infos[edge_idx_a];
                    let pass1_b = &group.pass1_infos[edge_idx_b];

                    // Opposite directions between the same two nodes, sharing
                    // the same face on each node.
                    let opposite_directions = pass1_a.edge.from == pass1_b.edge.to
                        && pass1_a.edge.to == pass1_b.edge.from;
                    if !opposite_directions {
                        continue;
                    }
                    let (from_face_a, to_face_a) =
                        (pass1_a.from_face.unwrap(), pass1_a.to_face.unwrap());
                    let (from_face_b, to_face_b) =
                        (pass1_b.from_face.unwrap(), pass1_b.to_face.unwrap());
                    if from_face_a != to_face_b || to_face_a != from_face_b {
                        continue;
                    }
                    // The faces must be an opposite-aligned pair so both edges
                    // protrude toward each other along one axis (the bend is a
                    // single mid-leg).
                    if !Self::faces_opposite_aligned(from_face_a, to_face_a) {
                        continue;
                    }

                    Self::symmetric_pair_bends_nest(
                        group_idx,
                        edge_idx_a,
                        edge_idx_b,
                        pass1_a,
                        pass1_b,
                        from_face_a,
                        to_face_a,
                        from_slot_indices_all,
                        to_slot_indices_all,
                        face_offsets_by_node_face,
                        svg_node_info_map,
                        result,
                    );
                }
            }
        }
    }

    /// Attempts to nest one detected symmetric pair's bends.
    ///
    /// See [`Self::protrusions_nest_symmetric_pair_bends`]. Applies the
    /// collapse only when the pair's current bends cross and the collapsed
    /// bends do not.
    #[allow(clippy::too_many_arguments)]
    fn symmetric_pair_bends_nest<'id>(
        group_idx: usize,
        edge_idx_a: usize,
        edge_idx_b: usize,
        pass1_a: &EdgePass1Info<'_, 'id>,
        pass1_b: &EdgePass1Info<'_, 'id>,
        from_face_a: NodeFace,
        to_face_a: NodeFace,
        from_slot_indices_all: &[Vec<Option<usize>>],
        to_slot_indices_all: &[Vec<Option<usize>>],
        face_offsets_by_node_face: &NodeIdAndFaceToContactPointOffsets<'id>,
        svg_node_info_map: &SvgNodeInfoByNodeId<'_, 'id>,
        result: &mut [Vec<OrthoProtrusionParams>],
    ) {
        let Some(&from_info_a) = svg_node_info_map.get(&pass1_a.edge.from) else {
            return;
        };
        let Some(&to_info_a) = svg_node_info_map.get(&pass1_a.edge.to) else {
            return;
        };

        // The two faces share one axis; the gap is the distance between them.
        let from_axis_a = Self::face_axis_coord(from_info_a, from_face_a);
        let to_axis_a = Self::face_axis_coord(to_info_a, to_face_a);
        let gap = (to_axis_a - from_axis_a).abs();
        if gap <= MIN_PROTRUSION_PX {
            return;
        }

        // Leave a small gap between the two protrusion tips (rather than
        // letting them meet exactly) so the bend renders as a rounded Z
        // rather than a sharp straight corner. `2 * ARC_RADIUS` keeps
        // each rounded leg clear of the arc-placement guards in
        // `connect_waypoints`.
        let tip_gap = 2.0 * ARC_RADIUS;

        let from_prot_a = result[group_idx][edge_idx_a].from_protrusion;
        let from_prot_b = result[group_idx][edge_idx_b].from_protrusion;
        // Both from-protrusions must be real protrusions that clear their own
        // containers, and must leave room (after the rounding gap) for a
        // positive to-protrusion.
        let to_prot_a_collapsed = gap - from_prot_a - tip_gap;
        let to_prot_b_collapsed = gap - from_prot_b - tip_gap;
        if from_prot_a < MIN_PROTRUSION_PX
            || from_prot_b < MIN_PROTRUSION_PX
            || to_prot_a_collapsed < MIN_PROTRUSION_PX
            || to_prot_b_collapsed < MIN_PROTRUSION_PX
        {
            return;
        }

        let to_offset_a = Self::face_offset_resolve(
            pass1_a,
            to_slot_indices_all[group_idx][edge_idx_a],
            false,
            face_offsets_by_node_face,
        );
        let from_offset_a = Self::face_offset_resolve(
            pass1_a,
            from_slot_indices_all[group_idx][edge_idx_a],
            true,
            face_offsets_by_node_face,
        );
        let to_offset_b = Self::face_offset_resolve(
            pass1_b,
            to_slot_indices_all[group_idx][edge_idx_b],
            false,
            face_offsets_by_node_face,
        );
        let from_offset_b = Self::face_offset_resolve(
            pass1_b,
            from_slot_indices_all[group_idx][edge_idx_b],
            true,
            face_offsets_by_node_face,
        );

        let to_prot_a = result[group_idx][edge_idx_a].to_protrusion;
        let to_prot_b = result[group_idx][edge_idx_b].to_protrusion;

        // Build polylines for the current and the collapsed configurations. The
        // bend sits at the to-protrusion tip (as `connect_waypoints` places
        // it), so each configuration is captured by its to-protrusion
        // value.
        let poly_a_current = Self::symmetric_pair_polyline(
            from_info_a,
            to_info_a,
            from_face_a,
            to_face_a,
            from_offset_a,
            to_offset_a,
            to_prot_a,
        );
        let poly_b_current = Self::symmetric_pair_polyline(
            to_info_a,
            from_info_a,
            to_face_a,
            from_face_a,
            from_offset_b,
            to_offset_b,
            to_prot_b,
        );
        if !Self::polylines_properly_cross(&poly_a_current, &poly_b_current) {
            // Already non-crossing -- do not disturb.
            return;
        }

        let poly_a_collapsed = Self::symmetric_pair_polyline(
            from_info_a,
            to_info_a,
            from_face_a,
            to_face_a,
            from_offset_a,
            to_offset_a,
            to_prot_a_collapsed,
        );
        let poly_b_collapsed = Self::symmetric_pair_polyline(
            to_info_a,
            from_info_a,
            to_face_a,
            from_face_a,
            from_offset_b,
            to_offset_b,
            to_prot_b_collapsed,
        );
        if Self::polylines_properly_cross(&poly_a_collapsed, &poly_b_collapsed) {
            // Collapsing does not help this pair; leave it unchanged.
            return;
        }

        result[group_idx][edge_idx_a].to_protrusion = to_prot_a_collapsed;
        result[group_idx][edge_idx_b].to_protrusion = to_prot_b_collapsed;
    }

    /// Builds the four-point routing polyline for one edge of a symmetric
    /// pair, in absolute `(x, y)` coordinates.
    ///
    /// The bend sits at the to-protrusion tip, matching where
    /// `connect_waypoints` places the edge's lateral mid-leg.
    #[allow(clippy::too_many_arguments)]
    fn symmetric_pair_polyline(
        from_info: &SvgNodeInfo<'_>,
        to_info: &SvgNodeInfo<'_>,
        from_face: NodeFace,
        to_face: NodeFace,
        from_offset: f32,
        to_offset: f32,
        to_prot: f32,
    ) -> [(f32, f32); 4] {
        let axis_is_x = matches!(from_face, NodeFace::Left | NodeFace::Right);

        let from_axis = Self::face_axis_coord(from_info, from_face);
        let from_cross = Self::face_cross_coord(from_info, from_face) + from_offset;
        let to_axis = Self::face_axis_coord(to_info, to_face);
        let to_cross = Self::face_cross_coord(to_info, to_face) + to_offset;

        let bend_axis = to_axis + Self::face_outward_sign(to_face) * to_prot;

        let to_point = |axis: f32, cross: f32| -> (f32, f32) {
            if axis_is_x {
                (axis, cross)
            } else {
                (cross, axis)
            }
        };

        [
            to_point(from_axis, from_cross),
            to_point(bend_axis, from_cross),
            to_point(bend_axis, to_cross),
            to_point(to_axis, to_cross),
        ]
    }

    /// Outward sign of a face along its normal axis: `+1` when a protrusion
    /// increases the axis coordinate (`Right`/`Bottom`), `-1` otherwise.
    fn face_outward_sign(face: NodeFace) -> f32 {
        match face {
            NodeFace::Right | NodeFace::Bottom => 1.0,
            NodeFace::Left | NodeFace::Top => -1.0,
        }
    }

    /// Returns the cross-axis coordinate of a node's face centre (Y for
    /// `Left`/`Right`, X for `Top`/`Bottom`).
    fn face_cross_coord(info: &SvgNodeInfo<'_>, face: NodeFace) -> f32 {
        let (cx, cy) = OrthoProtrusionGeometry::face_center(info, face);
        match face {
            NodeFace::Left | NodeFace::Right => cy,
            NodeFace::Top | NodeFace::Bottom => cx,
        }
    }

    /// Returns the axis coordinate of a node's face along the face's normal
    /// axis (X for `Left`/`Right`, Y for `Top`/`Bottom`).
    fn face_axis_coord(info: &SvgNodeInfo<'_>, face: NodeFace) -> f32 {
        let (cx, cy) = OrthoProtrusionGeometry::face_center(info, face);
        match face {
            NodeFace::Left | NodeFace::Right => cx,
            NodeFace::Top | NodeFace::Bottom => cy,
        }
    }

    /// Whether any segment of polyline `a` properly crosses any segment of
    /// polyline `b` (an interior X-crossing; shared endpoints or collinear
    /// touches do not count).
    fn polylines_properly_cross(a: &[(f32, f32); 4], b: &[(f32, f32); 4]) -> bool {
        for segment_a in a.windows(2) {
            for segment_b in b.windows(2) {
                if Self::segments_properly_cross(
                    segment_a[0],
                    segment_a[1],
                    segment_b[0],
                    segment_b[1],
                ) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether segments `p1`-`p2` and `p3`-`p4` cross at an interior point.
    fn segments_properly_cross(
        p1: (f32, f32),
        p2: (f32, f32),
        p3: (f32, f32),
        p4: (f32, f32),
    ) -> bool {
        let orient = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| -> f32 {
            (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
        };
        let d1 = orient(p3, p4, p1);
        let d2 = orient(p3, p4, p2);
        let d3 = orient(p1, p2, p3);
        let d4 = orient(p1, p2, p4);

        ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
            && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    }

    /// Whether two faces are an opposite-aligned pair (`Left`/`Right` or
    /// `Top`/`Bottom`), so edges attached to them protrude toward each other
    /// along a single axis.
    fn faces_opposite_aligned(face_a: NodeFace, face_b: NodeFace) -> bool {
        matches!(
            (face_a, face_b),
            (NodeFace::Left, NodeFace::Right)
                | (NodeFace::Right, NodeFace::Left)
                | (NodeFace::Top, NodeFace::Bottom)
                | (NodeFace::Bottom, NodeFace::Top)
        )
    }
}
