use std::collections::BTreeMap;

use disposition_ir_model::{
    edge::{Edge, EdgeId},
    entity::EntityType,
    node::{NodeId, NodeRank},
};
use disposition_model_common::{Id, Map, RankDir};
use disposition_taffy_model::{
    taffy::{self, style::FlexDirection, AlignItems, AlignSelf, Rect, Style, TaffyTree},
    DiagramLod, EdgeDescPlacement, EdgeDescriptionCtx, EdgeDescriptionTaffyNodes, TaffyNodeCtx,
    TEXT_FONT_SIZE,
};
use taffy::LengthPercentageAuto;

use crate::{
    edge_face_assigner::EdgeFaceAssigner,
    taffy_to_svg_elements_mapper::EdgeSpacerCoordinatesCalculator, EdgeIdGenerator,
};

use crate::md_text::md_blocks_parser::MdBlocksParser;

use super::{
    edge_grid_router_builder::{EdgeGridRouterBuilder, UTurnContainerIds},
    edge_spacer_builder::LcaDepthCalculator,
    md_node_builder::MdNodeBuilder,
    rank_and_sibling_index_middle::RankAndSiblingIndexMiddle,
    rank_sibling_inserter::RankSiblingInserter,
    taffy_build_ctx::TaffyBuildCtx,
    taffy_container_builder::flex_direction_invert,
    taffy_stack_builder::TaffyStackBuilder,
};

use self::{
    edge_desc_build_params::EdgeDescBuildParams, edge_desc_position::EdgeDescPosition,
    edge_id_and_taffy_description_node::EdgeIdAndTaffyDescriptionNode,
    follower_description_node::FollowerDescriptionNode,
    sibling_index_middle_and_edge_id::SiblingIndexMiddleAndEdgeId,
    u_turn_desc_position::UTurnDescPosition,
};

mod edge_desc_build_params;
mod edge_desc_position;
mod edge_id_and_taffy_description_node;
mod follower_description_node;
mod sibling_index_middle_and_edge_id;
mod u_turn_desc_position;

/// Builds `edge_description_container` and `edge_description` leaf taffy nodes
/// for all described edges at a single LCA level.
///
/// Each described edge at the target LCA level gets:
///
/// 1. A leaf node with `TaffyNodeCtx::EdgeDescription` whose size is measured
///    from the description text (placeholder zero size until Phase 3).
/// 2. A shared container node (styled like a rank container) that wraps all
///    leaf nodes at the same insertion position and is interleaved between
///    existing rank containers.
pub(crate) struct EdgeDescriptionBuilder;

impl EdgeDescriptionBuilder {
    /// Builds `edge_description_container` and leaf taffy nodes for all
    /// described edges at a single LCA level.
    ///
    /// Returns the new taffy node IDs and the positions at which each
    /// `edge_description_container` should be interleaved with rank containers.
    ///
    /// One container node is created per insertion position, holding all
    /// description leaf nodes for edges at that position. Positions with no
    /// described edges produce no container.
    ///
    /// At `DiagramLod::Normal`, the single description leaf is replaced by an
    /// `md_content_node` sub-tree built via `MdNodeBuilder`.
    ///
    /// Edges whose divergent ancestors share a rank (cycle edges) do not go
    /// through the position-based interleaving above -- their container is
    /// inserted directly into `rank_to_taffy_ids[rank]`, between the two
    /// divergent ancestors' sibling subtrees, mirroring how
    /// `EdgeSpacerBuilder` places same-level cross-rank spacers. This
    /// requires mutable access to the same `rank_to_taffy_ids` map the caller
    /// passes to `EdgeSpacerBuilder::build`.
    ///
    /// Orthogonal U shaped edges are an exception. Their container is
    /// interleaved between rank containers, in the gap where the edge turns.
    pub(crate) fn build(
        ctx: TaffyBuildCtx<'_>,
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        target_entity_type: &EntityType,
        lca_node_id: Option<&NodeId<'static>>,
        rank_container_style: &Style,
        rank_to_taffy_ids: &mut BTreeMap<NodeRank, Vec<taffy::NodeId>>,
    ) -> EdgeDescriptionBuildResult {
        let edge_groups = ctx.edge_groups;

        let mut edge_description_taffy_nodes: Map<EdgeId<'static>, EdgeDescriptionTaffyNodes> =
            Map::new();

        // Collect per-edge description leaf nodes grouped by insertion
        // position.
        //
        // Inner BTreeMap key: `SiblingIndexMiddleAndEdgeId` -- sorted so
        // descriptions at the same position are ordered by sibling proximity
        // and then by edge ID as a tiebreaker.
        //
        // Inner BTreeMap value: `EdgeIdAndTaffyDescriptionNode` so we can
        // build `EdgeDescriptionTaffyNodes` after the shared container is
        // created.
        //
        // Edges whose divergent ancestors sit at different ranks
        // (`EdgeDescPosition::BetweenRanks`) are grouped here. Edges whose
        // divergent ancestors share a rank (`EdgeDescPosition::SameRank`,
        // cycle edges) are grouped in `same_rank_to_sorted_descriptions`
        // instead, since their container is inserted at a sibling index
        // within a rank rather than interleaved between ranks.
        let mut position_to_sorted_descriptions: BTreeMap<
            Option<NodeRank>,
            BTreeMap<SiblingIndexMiddleAndEdgeId, EdgeIdAndTaffyDescriptionNode>,
        > = BTreeMap::new();
        let mut same_rank_to_sorted_descriptions: BTreeMap<
            RankAndSiblingIndexMiddle,
            BTreeMap<SiblingIndexMiddleAndEdgeId, EdgeIdAndTaffyDescriptionNode>,
        > = BTreeMap::new();
        let mut u_turn_to_sorted_descriptions: BTreeMap<
            UTurnDescPosition,
            BTreeMap<SiblingIndexMiddleAndEdgeId, EdgeIdAndTaffyDescriptionNode>,
        > = BTreeMap::new();
        let ranks = rank_to_taffy_ids.keys().copied().collect::<Vec<_>>();

        edge_groups.iter().for_each(|(edge_group_id, edge_group)| {
            ctx.edges_routed(edge_group_id, edge_group)
                .for_each(|(edge_index, edge)| {
                    let edge_id = EdgeIdGenerator::generate(edge_group_id, edge_index);

                    let edge_desc_build_params = EdgeDescBuildParams {
                        edge_group_id,
                        edge_id: &edge_id,
                        edge,
                        target_entity_type,
                        lca_node_id,
                        ranks: &ranks,
                    };

                    if let Some((position, sort_key, description_node)) =
                        Self::edge_desc_build(ctx, taffy_tree, edge_desc_build_params)
                    {
                        match position {
                            EdgeDescPosition::BetweenRanks(rank) => {
                                position_to_sorted_descriptions
                                    .entry(Some(rank))
                                    .or_default()
                                    .insert(sort_key, description_node);
                            }
                            EdgeDescPosition::SameRank(rank_and_sibling_index_middle) => {
                                same_rank_to_sorted_descriptions
                                    .entry(rank_and_sibling_index_middle)
                                    .or_default()
                                    .insert(sort_key, description_node);
                            }
                            EdgeDescPosition::BesideUTurn(u_turn_desc_position) => {
                                u_turn_to_sorted_descriptions
                                    .entry(u_turn_desc_position)
                                    .or_default()
                                    .insert(sort_key, description_node);
                            }
                        }
                    }
                });
        });

        // For each position create one shared container holding all description
        // leaf nodes at that position (in sort order). Then record each edge's
        // `EdgeDescriptionTaffyNodes` with the shared container.
        let mut position_to_container_ids: BTreeMap<Option<NodeRank>, Vec<taffy::NodeId>> =
            position_to_sorted_descriptions
                .into_iter()
                .map(|(position, sorted)| {
                    let description_nodes: Vec<EdgeIdAndTaffyDescriptionNode> =
                        sorted.into_values().collect();
                    let container_taffy_node_id = Self::container_from_description_nodes_build(
                        taffy_tree,
                        rank_container_style,
                        ctx.char_width,
                        description_nodes,
                        EdgeDescPlacement::BetweenRanks,
                        &mut edge_description_taffy_nodes,
                    );

                    (position, vec![container_taffy_node_id])
                })
                .collect();

        // For each same-rank group, create one shared container and insert it
        // directly into the shared rank's sibling list, between the two
        // divergent ancestors -- mirroring how `EdgeSpacerBuilder` inserts
        // same-level cross-rank spacers. Grouping (and inserting) in
        // ascending `(rank, sibling_index_middle)` order, guaranteed by
        // `BTreeMap` iteration, keeps `same_rank_insertion_counts` accounting
        // for earlier insertions correctly.
        let mut same_rank_insertion_counts: BTreeMap<NodeRank, Vec<usize>> = BTreeMap::new();
        let mut same_rank_position_to_container_ids: BTreeMap<
            RankAndSiblingIndexMiddle,
            Vec<taffy::NodeId>,
        > = BTreeMap::new();
        same_rank_to_sorted_descriptions.into_iter().for_each(
            |(
                rank_and_sibling_index_middle @ RankAndSiblingIndexMiddle {
                    rank,
                    sibling_index_middle,
                },
                sorted,
            )| {
                let description_nodes: Vec<EdgeIdAndTaffyDescriptionNode> =
                    sorted.into_values().collect();
                let container_taffy_node_id = Self::container_from_description_nodes_build(
                    taffy_tree,
                    rank_container_style,
                    ctx.char_width,
                    description_nodes,
                    EdgeDescPlacement::BetweenSiblings,
                    &mut edge_description_taffy_nodes,
                );

                let insertion_base_index = sibling_index_middle + 1;
                RankSiblingInserter::node_insert(
                    rank_to_taffy_ids,
                    &mut same_rank_insertion_counts,
                    rank,
                    insertion_base_index,
                    container_taffy_node_id,
                );

                same_rank_position_to_container_ids
                    .entry(rank_and_sibling_index_middle)
                    .or_default()
                    .push(container_taffy_node_id);
            },
        );

        let mut u_turn_container_ids = UTurnContainerIds::default();
        u_turn_to_sorted_descriptions
            .into_iter()
            .for_each(|(u_turn_desc_position, sorted)| {
                let description_nodes: Vec<EdgeIdAndTaffyDescriptionNode> =
                    sorted.into_values().collect();
                let container_taffy_node_id = Self::container_from_description_nodes_build(
                    taffy_tree,
                    rank_container_style,
                    ctx.char_width,
                    description_nodes,
                    EdgeDescPlacement::BesideUTurn,
                    &mut edge_description_taffy_nodes,
                );

                let UTurnDescPosition {
                    rank_below,
                    is_after_rank,
                } = u_turn_desc_position;
                position_to_container_ids
                    .entry(rank_below)
                    .or_default()
                    .push(container_taffy_node_id);
                if is_after_rank {
                    u_turn_container_ids
                        .after_rank
                        .push(container_taffy_node_id);
                } else {
                    u_turn_container_ids
                        .before_rank
                        .push(container_taffy_node_id);
                }
            });

        EdgeDescriptionBuildResult {
            edge_description_taffy_nodes,
            position_to_container_ids,
            same_rank_position_to_container_ids,
            u_turn_container_ids,
        }
    }

    /// Builds one shared `edge_description_container` from a group of
    /// same-position description nodes, recording each edge's
    /// `EdgeDescriptionTaffyNodes` against the shared container.
    ///
    /// `placement` applies to every node in `description_nodes`, and is stored
    /// on each edge's `EdgeDescriptionTaffyNodes` so that
    /// `SpacerCoordinatesResolver::description_contact_resolve` can determine
    /// the edge's waypoints.
    fn container_from_description_nodes_build(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        rank_container_style: &Style,
        char_width: f32,
        description_nodes: Vec<EdgeIdAndTaffyDescriptionNode>,
        placement: EdgeDescPlacement,
        edge_description_taffy_nodes: &mut Map<EdgeId<'static>, EdgeDescriptionTaffyNodes>,
    ) -> taffy::NodeId {
        let leaf_node_ids: Vec<taffy::NodeId> = description_nodes
            .iter()
            .map(|node| node.description_taffy_node_id)
            .collect();

        let container_style =
            Self::container_style_build(rank_container_style, char_width, placement);

        let container_taffy_node_id = taffy_tree
            .new_with_children(container_style, &leaf_node_ids)
            .expect("Expected to create edge_description_container node.");

        for EdgeIdAndTaffyDescriptionNode {
            edge_id,
            description_taffy_node_id,
            md_node_taffy_ids,
            from_cmp_to,
            follower_description_nodes,
        } in description_nodes
        {
            follower_description_nodes.into_iter().for_each(
                |FollowerDescriptionNode {
                     edge_id,
                     description_taffy_node_id,
                     md_node_taffy_ids,
                 }| {
                    edge_description_taffy_nodes.insert(
                        edge_id,
                        EdgeDescriptionTaffyNodes {
                            container_taffy_node_id,
                            description_taffy_node_id,
                            md_node_taffy_ids,
                            from_cmp_to,
                            placement,
                        },
                    );
                },
            );
            edge_description_taffy_nodes.insert(
                edge_id,
                EdgeDescriptionTaffyNodes {
                    container_taffy_node_id,
                    description_taffy_node_id,
                    md_node_taffy_ids,
                    from_cmp_to,
                    placement,
                },
            );
        }

        container_taffy_node_id
    }

    /// Builds the `edge_description_container`'s style from the rank
    /// container style, overriding the gap on whichever axis is the
    /// container's actual stacking axis.
    ///
    /// For a **cross-rank** (`BetweenRanks`) container, this mirrors
    /// `rank_container_style` (same `flex_direction` as ordinary rank
    /// containers): the container sits as a sibling of rank containers
    /// (stacked along the rank axis by its parent), so multiple described
    /// edges sharing that position lay out their own descriptions along the
    /// same axis rank siblings use, keeping the gap compact along the
    /// cross-rank axis instead.
    ///
    /// For a **same-rank** (`SameRank`, cycle edge) container, the roles are
    /// reversed: it is inserted *as a rank sibling itself*, directly between
    /// its two divergent ancestors, which sit side by side along
    /// `rank_container_style.flex_direction`. Mirroring that direction would
    /// stack multiple described edges' boxes along the same axis the two
    /// divergent ancestors are laid out on, widening/heightening the gap
    /// between them per extra description. Since the divergent ancestors'
    /// own edges run *along* that axis, the descriptions should instead
    /// stack along the perpendicular (cross) axis -- so `flex_direction` is
    /// inverted (`taffy_container_builder::flex_direction_invert`) before
    /// the gap axis is chosen.
    ///
    /// After the axis is chosen (inverted or not), any `Reverse` variant is
    /// stripped (`RowReverse` -> `Row`, `ColumnReverse` -> `Column`): the
    /// container's children are already inserted in the correct visual order
    /// (ascending `sibling_index_middle`/`EdgeId`, see [`Self::build`]), so a
    /// reversed direction would render them back to front, crossing over
    /// each other. Ordinary rank containers need `Reverse` (their sibling
    /// insertion order is separately corrected for it, see
    /// `edge_paths.md` -- Sibling order for reversed rank directions), but an
    /// `edge_description_container` has no such correction and does not need
    /// one, since its own children are always freshly sorted here.
    ///
    /// A container **beside a U turn** mirrors `rank_container_style` like a
    /// cross-rank container, and centres the descriptions in the gap.
    ///
    /// Either way, the gap component matching the *actual* (possibly
    /// inverted, always non-reversed) stacking axis is overridden:
    /// `Row` stacks children horizontally, so the gap lives on `gap.width`;
    /// `Column` stacks children vertically, so the gap lives on
    /// `gap.height`. Using the wrong axis leaves the *other* axis at the
    /// full rank gap, pushing the edge path far from the description text.
    ///
    /// # Example values
    ///
    /// `rank_container_style.flex_direction = Column` (rank_dir:
    /// left_to_right), `char_width = 8.0`, `placement = BetweenRanks` --
    /// overrides `gap.height` to `LengthPercentage::length(4.0)`, leaving
    /// `gap.width` unchanged. With `placement = BetweenSiblings`,
    /// `flex_direction` is inverted to `Row` first, so `gap.width` is
    /// overridden instead.
    ///
    /// `rank_container_style.flex_direction = ColumnReverse` (rank_dir:
    /// right_to_left), `placement = BetweenRanks` -- `Reverse` is stripped to
    /// `Column`, so `gap.height` is overridden (not `RowReverse`/`gap.width`
    /// as inverting alone, without the strip, would give for the same-rank
    /// case).
    fn container_style_build(
        rank_container_style: &Style,
        char_width: f32,
        placement: EdgeDescPlacement,
    ) -> Style {
        let mut container_style = rank_container_style.clone();
        match placement {
            EdgeDescPlacement::BetweenRanks => {}
            EdgeDescPlacement::BetweenSiblings => {
                container_style.flex_direction =
                    flex_direction_invert(container_style.flex_direction);
            }
            EdgeDescPlacement::BesideUTurn => {
                // Each box is stacked along the rank axis, so that each box can
                // be moved along the cross axis beside its edge after routing.
                container_style.flex_direction =
                    flex_direction_invert(container_style.flex_direction);
                container_style.align_self = Some(AlignSelf::STRETCH);
                container_style.align_items = AlignItems::CENTER;
            }
        }
        // Remove `Reverse` from `flex_direction` to avoid crossing edges.
        container_style.flex_direction = match container_style.flex_direction {
            FlexDirection::RowReverse => FlexDirection::Row,
            FlexDirection::ColumnReverse => FlexDirection::Column,
            _ => container_style.flex_direction,
        };

        let gap_value = taffy::LengthPercentage::length(char_width / 2.0);
        match container_style.flex_direction {
            FlexDirection::Row | FlexDirection::RowReverse => {
                container_style.gap.width = gap_value;
            }
            FlexDirection::Column | FlexDirection::ColumnReverse => {
                container_style.gap.height = gap_value;
            }
        }
        container_style
    }

    /// Builds the description leaf or markdown sub-tree taffy nodes for a
    /// single edge, if applicable.
    ///
    /// Applies the following filters in order:
    ///
    /// 1. The edge, or an edge drawn along its path, must have a description in
    ///    `edge_descs`.
    /// 2. Both endpoints must have `NodeNestingInfo` entries.
    /// 3. Neither endpoint may be an ancestor of the other (divergent ancestors
    ///    must exist at `lca_depth`).
    /// 4. Both divergent ancestors must match `target_entity_type`.
    /// 5. The edge's LCA must match the `lca_node_id` filter.
    ///
    /// On success returns `(position, sort_key, description_node)` where:
    /// - `position` -- an [`EdgeDescPosition`]: `BetweenRanks(rank)` when the
    ///   divergent ancestors sit at different ranks, or `SameRank(..)` when
    ///   they share a rank (cycle edge).
    /// - `sort_key` -- [`SiblingIndexMiddleAndEdgeId`] for deterministic
    ///   ordering at the same position.
    /// - `description_node` -- an [`EdgeIdAndTaffyDescriptionNode`] containing:
    ///
    ///     * `description_taffy_node_id`: the newly created leaf node (simple
    ///       path), `md_content_node` container (markdown path), or the stack
    ///       of the description boxes of edges that share the edge's path.
    ///     * `md_node_taffy_ids`: populated at `DiagramLod::Normal` with the
    ///       markdown sub-tree IDs.
    ///     * `from_cmp_to`: order of the divergent ancestors, carried through
    ///       to [`disposition_taffy_model::EdgeDescriptionTaffyNodes`] for the
    ///       routing waypoint calculation.
    ///
    /// The shared container node is created later in `build` once all leaves
    /// at the same position have been collected.
    fn edge_desc_build(
        ctx: TaffyBuildCtx<'_>,
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        edge_desc_build_params: EdgeDescBuildParams<'_>,
    ) -> Option<(
        EdgeDescPosition,
        SiblingIndexMiddleAndEdgeId,
        EdgeIdAndTaffyDescriptionNode,
    )> {
        let EdgeDescBuildParams {
            edge_group_id,
            edge_id,
            edge,
            target_entity_type,
            lca_node_id,
            ranks,
        } = edge_desc_build_params;
        let edge_descs = ctx.edge_descs;
        let node_nesting_infos = ctx.node_nesting_infos;
        let node_ranks_nested = ctx.node_ranks_nested;
        let entity_types = ctx.entity_types;

        // Step 2.2.1 -- Filter by edge_descs (instance ID takes precedence
        // over the edge's group ID).
        let edge_id_and_descs = std::iter::once(edge_id)
            .chain(ctx.edge_path_shares.followers_of(edge_id))
            .filter_map(|edge_id_member| {
                edge_descs
                    .get_for_edge(edge_id_member, edge_group_id)
                    .map(|desc_text| (edge_id_member, desc_text.as_str()))
            })
            .collect::<Vec<(&EdgeId<'static>, &str)>>();
        if edge_id_and_descs.is_empty() {
            return None;
        }

        // Step 2.2.2 -- Resolve nesting infos.
        let info_from = node_nesting_infos.get(&edge.from)?;
        let info_to = node_nesting_infos.get(&edge.to)?;

        // Step 2.2.3 -- Compute LCA depth and divergent ancestors.
        // The divergent ancestor at both ends of a self loop is the node, as
        // the two ancestor chains don't diverge.
        let is_self_loop = edge.from == edge.to;
        let lca_depth = if is_self_loop {
            info_from.ancestor_chain.len().saturating_sub(1)
        } else {
            LcaDepthCalculator::calculate(info_from, info_to)
        };
        let divergent_from = info_from.ancestor_chain.get(lca_depth)?;
        let divergent_to = info_to.ancestor_chain.get(lca_depth)?;

        // Step 2.2.4 -- Entity type filter.
        let from_matches = entity_types
            .get(divergent_from.as_ref())
            .map(|types| types.contains(target_entity_type))
            .unwrap_or(false);
        let to_matches = entity_types
            .get(divergent_to.as_ref())
            .map(|types| types.contains(target_entity_type))
            .unwrap_or(false);
        if !from_matches || !to_matches {
            return None;
        }

        // Step 2.2.5 -- LCA level filter.
        match lca_node_id {
            None => {
                // Top-level: only handle edges whose LCA is the diagram root.
                if lca_depth > 0 {
                    return None;
                }
            }
            Some(expected_lca_node_id) => {
                // Nested: only handle edges whose LCA is this container.
                if lca_depth == 0 {
                    return None;
                }
                let lca_ancestor = info_from.ancestor_chain.get(lca_depth - 1);
                match lca_ancestor {
                    Some(lca_ancestor) if lca_ancestor == expected_lca_node_id => {}
                    _ => return None,
                }
            }
        }

        // Step 2.2.6 -- Look up divergent ancestor ranks.
        let lca_container = lca_depth
            .checked_sub(1)
            .map(|i| &info_from.ancestor_chain[i]);
        let container_ranks = node_ranks_nested.ranks_for(lca_container)?;
        let rank_from = container_ranks
            .get(divergent_from)
            .copied()
            .unwrap_or(NodeRank::new(0));
        let rank_to = container_ranks
            .get(divergent_to)
            .copied()
            .unwrap_or(NodeRank::new(0));

        // Step 2.2.7 -- Compute sibling middle index (sort key). Needed by
        // both branches of Step 2.2.8, since the same-rank branch uses it as
        // the sibling insertion position rather than just a sort key.
        let sibling_index_from = info_from.nesting_path.get(lca_depth).copied().unwrap_or(0);
        let sibling_index_to = info_to.nesting_path.get(lca_depth).copied().unwrap_or(0);
        let sibling_index_middle = (sibling_index_from + sibling_index_to) / 2;
        let sort_key = SiblingIndexMiddleAndEdgeId {
            sibling_index_middle,
            edge_id: edge_id.as_str().to_string(),
        };

        // Step 2.2.8 -- Compute insertion position.
        let u_turn_desc_position = (rank_from == rank_to)
            .then(|| Self::edge_desc_u_turn_position(ctx, edge_id, edge, rank_from, ranks))
            .flatten();
        let position = if let Some(u_turn_desc_position) = u_turn_desc_position {
            EdgeDescPosition::BesideUTurn(u_turn_desc_position)
        } else if rank_from == rank_to {
            // Cycle edge: insert directly into the shared rank's sibling
            // list, between the two divergent ancestors (see
            // `EdgeDescriptionBuilder::build`'s same-rank handling).
            //
            // This must NOT reuse `sibling_index_middle` above -- that is the
            // GLOBAL sibling index (position among ALL siblings at
            // `lca_depth`, regardless of rank), needed only for `sort_key`'s
            // cross-position ordering. The `SameRank` insertion position
            // instead needs the LOCAL index among only same-entity-type nodes
            // sharing `rank_from` -- the position within
            // `rank_to_taffy_ids[rank_from]`'s own bucket -- otherwise a
            // differently-ranked sibling declared earlier (e.g. `t_aws`,
            // declared before the `t_github`/`t_localhost` cyclic pair, but
            // ranked *after* them), or a same-rank sibling of a *different*
            // entity type (e.g. a tag or process sharing the diagram root's
            // `NodeRanks`, which is not scoped per entity type), skews the
            // computed middle past the end of the two-node bucket, appending
            // the container after both instead of between them.
            let sibling_index_from_local = RankSiblingInserter::rank_local_sibling_index_compute(
                container_ranks,
                rank_from,
                entity_types,
                target_entity_type,
                divergent_from,
            )
            .unwrap_or(0);
            let sibling_index_to_local = RankSiblingInserter::rank_local_sibling_index_compute(
                container_ranks,
                rank_to,
                entity_types,
                target_entity_type,
                divergent_to,
            )
            .unwrap_or(0);

            EdgeDescPosition::SameRank(RankAndSiblingIndexMiddle {
                rank: rank_from,
                sibling_index_middle: (sibling_index_from_local + sibling_index_to_local) / 2,
            })
        } else {
            let rank_low = rank_from.min(rank_to);
            let rank_high = rank_from.max(rank_to);
            EdgeDescPosition::BetweenRanks(NodeRank::new(
                rank_low.value() + (rank_high.value() - rank_low.value()) / 2,
            ))
        };

        // A cross-rank edge's path is built from one rank to the other, so
        // the ranks determine which end of the box the path enters. The
        // declaration order of the two nodes can disagree with the ranks.
        let from_cmp_to = match &position {
            EdgeDescPosition::BetweenRanks(_) => rank_from.cmp(&rank_to),
            EdgeDescPosition::SameRank(_) | EdgeDescPosition::BesideUTurn(_) => {
                sibling_index_from.cmp(&sibling_index_to)
            }
        };

        // Step 2.2.8b -- Compute halo-clearance margin.
        //
        // Mirrors `TaffyEnvelopeBuilder::build`'s edge label margins: the
        // description box gets `margin` (not `padding`) of `halo_pad_px +
        // label_margin_px` on *both* sides of whichever axis the routing path
        // (`EdgeSpacerCoordinatesCalculator::calculate_description_thread`/
        // `calculate_description_thread_same_rank`) runs flush against, so
        // the wide interaction-edge halo doesn't visually overlap the box's
        // rendered content, and adjacent description boxes sharing that axis
        // (see below) keep visual separation.
        //
        // Both sides get the *same* margin (rather than only the far side)
        // so the routing-path side still reserves `label_margin_px` of
        // breathing room even after the routing calculation cancels out the
        // `halo_pad_px` component (see below) -- otherwise a dependency edge
        // (whose `halo_pad_px` is `0.0`) would end up with no margin at all on
        // that side, losing the separation from whatever sits before it
        // along the packing axis (typically the previous sibling description
        // box sharing the same position, or the container's own edge).
        //
        // The routing calculation (`EdgeSpacerCoordinatesCalculator::
        // description_thread_from_rect`) only pulls the axis back by
        // `halo_pad_px`, not the full margin, so the path ends up
        // `label_margin_px` further out from the box's pre-margin position --
        // this is intentional (mirrors `SvgEdgeInfosBuilder::
        // label_face_span_compute`'s label pullback, which likewise only
        // ever cancels `halo_pad_px`), so the description reads as visually
        // associated with its edge rather than flush against it.
        //
        // That axis is also the axis multiple described edges sharing the
        // same position are packed along (`container_style_build` mirrors --
        // or, for same-rank boxes, inverts -- `rank_container_style`'s
        // `flex_direction` onto the same axis the fixed-axis choice below
        // uses).
        //
        // `halo_pad_px` is `0.0` for dependency edges (`EntityType::
        // is_dependency_edge`): only interaction edges render the wide
        // interaction-edge halo, so a dependency edge's description has
        // nothing to clear on the routing-path side. `label_margin_px`
        // applies unconditionally to both dependency and interaction edges.
        //
        // Same-rank (cycle edge) boxes are threaded on the *rotated* axis
        // (see `EdgeSpacerCoordinatesCalculator::rank_dir_same_rank_rotate`),
        // so the margin side is chosen from the rotated direction to match --
        // reusing that same rotation fn (rather than re-deriving the mapping
        // here) so the two can't drift apart. The axis choice below mirrors
        // `description_thread_from_rect`'s fixed-axis selection: `left_x` for
        // `TopToBottom`/`BottomToTop`, `top_y` for `LeftToRight`/`RightToLeft`.
        let margin_rank_dir = match &position {
            EdgeDescPosition::BetweenRanks(_) => ctx.render_options.rank_dir,
            EdgeDescPosition::SameRank(_) | EdgeDescPosition::BesideUTurn(_) => {
                EdgeSpacerCoordinatesCalculator::rank_dir_same_rank_rotate(
                    ctx.render_options.rank_dir,
                )
            }
        };
        // Dependency edges have no interaction edge halo, so their
        // descriptions don't need clearance from one -- only interaction
        // edges get the `halo_pad_px` component of the margin.
        let is_dependency_edge = entity_types
            .get(AsRef::<Id<'_>>::as_ref(edge_id))
            .map(|edge_entity_types| edge_entity_types.iter().any(EntityType::is_dependency_edge))
            .unwrap_or(false);
        let halo_pad_px = if is_dependency_edge {
            0.0
        } else {
            ctx.interaction_edge_halo_stroke_width / 2.0
        };
        let label_margin_px = TEXT_FONT_SIZE / 2.0;
        let description_margin_px = halo_pad_px + label_margin_px;
        let description_margin = match margin_rank_dir {
            RankDir::TopToBottom | RankDir::BottomToTop => Rect {
                left: LengthPercentageAuto::length(description_margin_px),
                right: LengthPercentageAuto::length(description_margin_px),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            RankDir::LeftToRight | RankDir::RightToLeft => Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::length(description_margin_px),
                bottom: LengthPercentageAuto::length(description_margin_px),
            },
        };

        // Step 2.2.9 -- Create the description leaf or markdown sub-tree.
        let (description_taffy_node_id, md_node_taffy_ids, follower_description_nodes) =
            match edge_id_and_descs.as_slice() {
                [(edge_id_described, desc_text)] if *edge_id_described == edge_id => {
                    let (description_taffy_node_id, md_node_taffy_ids) = Self::edge_desc_box_build(
                        ctx,
                        taffy_tree,
                        edge_id,
                        desc_text,
                        description_margin,
                    );
                    (description_taffy_node_id, md_node_taffy_ids, Vec::new())
                }
                edge_id_and_descs => Self::edge_desc_box_stack_build(
                    ctx,
                    taffy_tree,
                    edge_id,
                    edge_id_and_descs,
                    description_margin,
                ),
            };

        let description_node = EdgeIdAndTaffyDescriptionNode {
            edge_id: edge_id.clone(),
            description_taffy_node_id,
            md_node_taffy_ids,
            from_cmp_to,
            follower_description_nodes,
        };

        Some((position, sort_key, description_node))
    }

    /// Stacks the description boxes of edges that share a path, so that every
    /// box has the same position and size.
    ///
    /// Returns the stack node, the markdown sub-tree IDs of the leader edge
    /// when the leader edge has a description, and the followers' boxes.
    ///
    /// The margin is on the stack node instead of on each box, so that the
    /// routing waypoints calculated from the stack node exclude the margin.
    fn edge_desc_box_stack_build(
        ctx: TaffyBuildCtx<'_>,
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        edge_id_leader: &EdgeId<'static>,
        edge_id_and_descs: &[(&EdgeId<'static>, &str)],
        description_margin: Rect<LengthPercentageAuto>,
    ) -> (
        taffy::NodeId,
        Option<disposition_taffy_model::MdNodeTaffyIds>,
        Vec<FollowerDescriptionNode>,
    ) {
        let mut md_node_taffy_ids_leader = None;
        let mut follower_description_nodes = Vec::new();
        let box_node_ids = edge_id_and_descs
            .iter()
            .map(|&(edge_id, desc_text)| {
                let (description_taffy_node_id, md_node_taffy_ids) =
                    Self::edge_desc_box_build(ctx, taffy_tree, edge_id, desc_text, Rect::zero());
                if edge_id == edge_id_leader {
                    md_node_taffy_ids_leader = md_node_taffy_ids;
                } else {
                    follower_description_nodes.push(FollowerDescriptionNode {
                        edge_id: edge_id.clone(),
                        description_taffy_node_id,
                        md_node_taffy_ids,
                    });
                }
                description_taffy_node_id
            })
            .collect::<Vec<taffy::NodeId>>();

        let stack_style = Style {
            align_self: Some(AlignSelf::STRETCH),
            margin: description_margin,
            ..Default::default()
        };
        let stack_node_id = TaffyStackBuilder::build(taffy_tree, stack_style, &box_node_ids);

        (
            stack_node_id,
            md_node_taffy_ids_leader,
            follower_description_nodes,
        )
    }

    /// Builds the description leaf or markdown sub-tree for one edge.
    ///
    /// Returns the node of the description box, and the markdown sub-tree IDs
    /// at `DiagramLod::Normal`.
    fn edge_desc_box_build(
        ctx: TaffyBuildCtx<'_>,
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        edge_id: &EdgeId<'static>,
        desc_text: &str,
        description_margin: Rect<LengthPercentageAuto>,
    ) -> (
        taffy::NodeId,
        Option<disposition_taffy_model::MdNodeTaffyIds>,
    ) {
        match ctx.lod {
            DiagramLod::Simple => {
                // Legacy path: single leaf with EdgeDescription context.
                let description_style = Style {
                    align_self: Some(AlignSelf::STRETCH),
                    margin: description_margin,
                    ..Default::default()
                };

                let description_taffy_node_id = taffy_tree
                    .new_leaf_with_context(
                        description_style,
                        TaffyNodeCtx::EdgeDescription(EdgeDescriptionCtx {
                            edge_id: edge_id.clone(),
                        }),
                    )
                    .expect("Expected to create edge description leaf node.");

                (description_taffy_node_id, None)
            }
            DiagramLod::Normal => {
                // Markdown path: parse markdown and build token sub-tree.
                let blocks = MdBlocksParser::parse(desc_text);
                let md_node_taffy_ids = MdNodeBuilder::build(taffy_tree, &blocks, ctx.char_width);
                let description_taffy_node_id = md_node_taffy_ids.content_node_id;

                // Halo clearance: `MdNodeBuilder::build`'s `content_node_style`
                // has no margin of its own (it's shared with node content and
                // edge labels, which must NOT get this margin unconditionally),
                // so it is re-styled here rather than threading a margin
                // parameter into `MdNodeBuilder::build` -- mirrors
                // `TaffyEnvelopeBuilder::build`'s re-style of
                // `diagram_node_wrapper_node`.
                let content_style = taffy_tree
                    .style(description_taffy_node_id)
                    .expect("Expected md_content_node to have a style.")
                    .clone();
                taffy_tree
                    .set_style(
                        description_taffy_node_id,
                        Style {
                            margin: description_margin,
                            ..content_style
                        },
                    )
                    .expect("Expected to set halo-clearance margin on md_content_node.");

                (description_taffy_node_id, Some(md_node_taffy_ids))
            }
        }
    }

    /// Returns the gap beside `rank` where an orthogonal U shaped edge, or a
    /// self loop of any curvature, turns.
    ///
    /// Returns `None` for other edges, and when `rank` is not in `ranks`.
    fn edge_desc_u_turn_position(
        ctx: TaffyBuildCtx<'_>,
        edge_id: &EdgeId<'static>,
        edge: &Edge<'static>,
        rank: NodeRank,
        ranks: &[NodeRank],
    ) -> Option<UTurnDescPosition> {
        let assignment = ctx.edge_face_assignments.get(edge_id)?;
        let face_from = assignment.from_face?;
        // Self loops don't have a `to_face`.
        let face_to = assignment.to_face.unwrap_or(face_from);
        let rank_dir = ctx.render_options.rank_dir;
        // A self loop doesn't pass between two nodes, so its description can't
        // be placed there.
        let is_beside_u_turn =
            edge.from == edge.to || EdgeGridRouterBuilder::edge_is_orthogonal(ctx, edge_id);
        if face_from != face_to
            || !EdgeGridRouterBuilder::face_is_rank_axis(rank_dir, face_from)
            || !is_beside_u_turn
        {
            return None;
        }

        let rank_index = ranks.iter().position(|rank_other| *rank_other == rank)?;
        let face_forward = EdgeFaceAssigner::forward_faces(rank_dir).0;
        let is_after_rank = face_from == face_forward;
        let rank_below = if is_after_rank {
            Some(rank)
        } else {
            rank_index.checked_sub(1).map(|index| ranks[index])
        };

        let u_turn_desc_position = UTurnDescPosition {
            rank_below,
            is_after_rank,
        };
        Some(u_turn_desc_position)
    }
}

/// Result returned by [`EdgeDescriptionBuilder::build`].
pub(crate) struct EdgeDescriptionBuildResult {
    /// Maps each described edge ID to its newly created taffy node IDs.
    pub(crate) edge_description_taffy_nodes: Map<EdgeId<'static>, EdgeDescriptionTaffyNodes>,

    /// Ordered map from insertion position to the `edge_description_container`
    /// taffy node IDs to insert there.
    ///
    /// Key `None` means before all rank containers; `Some(rank)` means after
    /// `rank_container[rank]`.
    pub(crate) position_to_container_ids: BTreeMap<Option<NodeRank>, Vec<taffy::NodeId>>,

    /// Map from `(rank, sibling_index_middle)` to the same-rank (cycle edge)
    /// `edge_description_container` taffy node IDs inserted there.
    ///
    /// These containers are inserted directly into `rank_to_taffy_ids` as rank
    /// siblings (see [`EdgeDescriptionBuilder::build`]'s same-rank handling),
    /// so they are tracked separately from `position_to_container_ids`
    /// (`BetweenRanks` containers, interleaved between rank containers).
    /// `EdgeSpacerBuilder::build_edge_desc_container_spacers` consults this map
    /// so that other same-rank edges sharing the rank -- e.g. the reverse
    /// direction of the same cyclic pair -- get a spacer routing around a
    /// container they do not themselves own.
    pub(crate) same_rank_position_to_container_ids:
        BTreeMap<RankAndSiblingIndexMiddle, Vec<taffy::NodeId>>,

    /// Containers of the descriptions of U shaped edges.
    pub(crate) u_turn_container_ids: UTurnContainerIds,
}
