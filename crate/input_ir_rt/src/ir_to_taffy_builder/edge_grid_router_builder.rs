use std::{collections::BTreeMap, ops::Range};

use disposition_ir_model::{
    edge::{Edge, EdgeId},
    entity::EntityType,
    layout::{NodeLayout, NodeLayouts},
    node::{NodeFace, NodeId, NodeInbuilt, NodeRank},
};
use disposition_model_common::{Id, RankDir};
use disposition_taffy_model::{
    taffy::{self, style::FlexDirection, AlignSelf, LengthPercentageAuto, Size, Style, TaffyTree},
    EdgeGridRouterTaffyNode, TaffyNodeCtx, TaffyNodeKind,
};

use crate::{edge_face_assigner::EdgeFaceAssigner, EdgeIdGenerator};

use super::{
    taffy_build_ctx::TaffyBuildCtx, taffy_build_state::TaffyBuildState,
    taffy_container_builder::flex_direction_invert,
};

/// Pixels between each end of an `EdgeGridRouter` and its nearest row, which
/// keeps bends clear of arrow heads.
const EDGE_GRID_END_MARGIN: f32 = 11.0;

/// Side of a flex item along its parent's main axis.
#[derive(Clone, Copy, Debug)]
enum FlexSide {
    /// Towards the previous item.
    Before,
    /// Towards the next item.
    After,
}

/// Level of the node hierarchy whose ranks `EdgeGridRouter`s sit between.
#[derive(Clone, Copy, Debug)]
pub(crate) enum EdgeGridLevel<'level> {
    /// The first level nodes of one entity type, within an inbuilt container.
    Inbuilt {
        /// The inbuilt container, e.g. `NodeInbuilt::ThingsContainer`.
        node_inbuilt: NodeInbuilt,
        /// Entity type of the nodes in the inbuilt container, e.g.
        /// `EntityType::ThingDefault`.
        entity_type: &'level EntityType,
    },
    /// The direct children of a diagram node.
    Container {
        /// ID of the diagram node, e.g. `t_outer`.
        node_id: &'level NodeId<'static>,
    },
}

/// Inserts an `EdgeGridRouter` leaf into each rank gap that orthogonal edges
/// cross.
///
/// Each router reserves one row for each crossing edge, so the gap between two
/// ranks grows with the number of edges crossing the gap. The rows are assigned
/// to edges after layout.
///
/// Gap positions are numbered from `0`, the position before the first rank, to
/// `ranks.len()`, the position after the last rank.
pub(crate) struct EdgeGridRouterBuilder;

impl EdgeGridRouterBuilder {
    /// Creates the router leaves for one level, and appends each leaf to
    /// `position_to_container_ids` so that the leaf is interleaved between
    /// the rank containers.
    ///
    /// # Parameters
    ///
    /// * `ranks`: ranks that have a rank container at this level, in ascending
    ///   order, e.g. `[NodeRank::new(0), NodeRank::new(1)]`.
    /// * `rank_flex_direction`: flex direction of each rank container, e.g.
    ///   `FlexDirection::Row` when ranks are stacked top to bottom.
    /// * `container_ids_after_router`: description containers that stay after
    ///   the router in the same gap.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        level: EdgeGridLevel<'_>,
        ranks: &[NodeRank],
        rank_flex_direction: FlexDirection,
        position_to_container_ids: &mut BTreeMap<Option<NodeRank>, Vec<taffy::NodeId>>,
        container_ids_after_router: &[taffy::NodeId],
    ) {
        if ranks.is_empty() {
            return;
        }

        let mut position_to_edge_ids: BTreeMap<usize, Vec<EdgeId<'static>>> = BTreeMap::new();
        ctx.edge_groups
            .iter()
            .for_each(|(edge_group_id, edge_group)| {
                edge_group
                    .iter()
                    .enumerate()
                    .for_each(|(edge_index, edge)| {
                        let edge_id = EdgeIdGenerator::generate(edge_group_id, edge_index);
                        let positions = Self::edge_positions(ctx, level, ranks, &edge_id, edge);
                        positions.for_each(|position| {
                            position_to_edge_ids
                                .entry(position)
                                .or_default()
                                .push(edge_id.clone());
                        });
                    });
            });

        let layout_id: Id<'static> = match level {
            EdgeGridLevel::Inbuilt { node_inbuilt, .. } => node_inbuilt.id(),
            EdgeGridLevel::Container { node_id } => AsRef::<Id<'static>>::as_ref(node_id).clone(),
        };
        let edge_grid_size = ctx.render_options.edge_grid_size_effective();

        position_to_edge_ids
            .into_iter()
            .for_each(|(position, edge_ids)| {
                let length = Self::length_needed(edge_ids.len(), edge_grid_size);
                let style = Self::router_style(rank_flex_direction, length);
                let taffy_node_id = state
                    .taffy_tree
                    .new_leaf(style)
                    .expect("`TaffyTree::new_leaf` should be infallible.");

                let rank_below = position.checked_sub(1).map(|index| ranks[index]);
                let container_id = NodeId::from(layout_id.clone());
                let taffy_node_kind = TaffyNodeKind::EdgeGridRouter {
                    container_id,
                    rank_below,
                };
                state
                    .taffy_id_to_kind
                    .insert(taffy_node_id, taffy_node_kind);
                let container_ids = position_to_container_ids.entry(rank_below).or_default();
                container_ids.push(taffy_node_id);
                // The sort is stable, so this only moves containers past the
                // router.
                container_ids.sort_by_key(|id| container_ids_after_router.contains(id));

                let edge_grid_router_taffy_node = EdgeGridRouterTaffyNode {
                    taffy_node_id,
                    edge_ids,
                    center_offset: 0.0,
                };
                state
                    .edge_grid_router_taffy_nodes
                    .push(edge_grid_router_taffy_node);
            });
    }

    /// Overlaps the flex `gap` around each router among `sibling_ids`, the
    /// items of one flex container in order.
    ///
    /// The space that a router takes up is:
    ///
    /// * Between two items: the larger of the `gap` and the router's needed
    ///   length.
    /// * Before the first item, or after the last item: the router's needed
    ///   length, so the router's rows stay within the parent.
    ///
    /// The negative margin is set on the neighbouring item instead of the
    /// router, because `taffy` sizes a parent wrongly when an item's size plus
    /// margins is negative.
    ///
    /// # Parameters
    ///
    /// * `layout_id`: ID whose layout has the flex `gap` of the container, e.g.
    ///   `"_things_container"`.
    /// * `rank_flex_direction`: flex direction of each rank container.
    pub(crate) fn gaps_overlap(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        node_layouts: &NodeLayouts<'static>,
        layout_id: &Id<'static>,
        rank_flex_direction: FlexDirection,
        sibling_ids: &[taffy::NodeId],
        edge_grid_router_taffy_nodes: &mut [EdgeGridRouterTaffyNode<'static>],
    ) {
        let gap = match node_layouts.get(layout_id) {
            Some(NodeLayout::Flex(flex_layout)) => flex_layout.gap(),
            _ => 0.0,
        };
        let flex_direction = flex_direction_invert(rank_flex_direction);

        sibling_ids
            .iter()
            .enumerate()
            .for_each(|(index, &sibling_id)| {
                let Some(router) = edge_grid_router_taffy_nodes
                    .iter_mut()
                    .find(|router| router.taffy_node_id == sibling_id)
                else {
                    return;
                };
                let previous_id = index.checked_sub(1).map(|index| sibling_ids[index]);
                let next_id = sibling_ids.get(index + 1).copied();

                match (previous_id, next_id) {
                    (Some(_), Some(next_id)) => {
                        Self::router_length_reduce(taffy_tree, sibling_id, flex_direction, gap);
                        Self::margin_set(
                            taffy_tree,
                            next_id,
                            flex_direction,
                            FlexSide::Before,
                            -gap,
                        );

                        // The router covers the end of the space, so the middle
                        // of the space is half a gap towards the previous item.
                        router.center_offset = match flex_direction {
                            FlexDirection::Row | FlexDirection::Column => -gap / 2.0,
                            FlexDirection::RowReverse | FlexDirection::ColumnReverse => gap / 2.0,
                        };
                    }
                    (None, Some(next_id)) => {
                        Self::margin_set(
                            taffy_tree,
                            next_id,
                            flex_direction,
                            FlexSide::Before,
                            -gap,
                        );
                    }
                    (Some(previous_id), None) => {
                        Self::margin_set(
                            taffy_tree,
                            previous_id,
                            flex_direction,
                            FlexSide::After,
                            -gap,
                        );
                    }
                    (None, None) => {}
                }
            });
    }

    /// Returns the pixels needed along the rank axis for one row per edge.
    fn length_needed(edge_count: usize, edge_grid_size: f32) -> f32 {
        let rows_after_first = edge_count.saturating_sub(1) as f32;
        2.0 * EDGE_GRID_END_MARGIN + rows_after_first * edge_grid_size
    }

    /// Shortens a router by the `gap` that is added to it.
    fn router_length_reduce(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        router_id: taffy::NodeId,
        flex_direction: FlexDirection,
        gap: f32,
    ) {
        let mut style = taffy_tree
            .style(router_id)
            .expect("`TaffyTree::style` should be infallible.")
            .clone();
        let length = match flex_direction {
            FlexDirection::Column | FlexDirection::ColumnReverse => &mut style.size.height,
            FlexDirection::Row | FlexDirection::RowReverse => &mut style.size.width,
        };
        *length = taffy::style::Dimension::length((length.value() - gap).max(0.0));
        taffy_tree
            .set_style(router_id, style)
            .expect("`TaffyTree::set_style` should be infallible.");
    }

    /// Sets the margin on one side of a flex item along the main axis.
    fn margin_set(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        taffy_node_id: taffy::NodeId,
        flex_direction: FlexDirection,
        flex_side: FlexSide,
        margin: f32,
    ) {
        let mut style = taffy_tree
            .style(taffy_node_id)
            .expect("`TaffyTree::style` should be infallible.")
            .clone();
        let side = match (flex_direction, flex_side) {
            (FlexDirection::Column, FlexSide::Before)
            | (FlexDirection::ColumnReverse, FlexSide::After) => &mut style.margin.top,
            (FlexDirection::Column, FlexSide::After)
            | (FlexDirection::ColumnReverse, FlexSide::Before) => &mut style.margin.bottom,
            (FlexDirection::Row, FlexSide::Before)
            | (FlexDirection::RowReverse, FlexSide::After) => &mut style.margin.left,
            (FlexDirection::Row, FlexSide::After)
            | (FlexDirection::RowReverse, FlexSide::Before) => &mut style.margin.right,
        };
        *side = LengthPercentageAuto::length(margin);
        taffy_tree
            .set_style(taffy_node_id, style)
            .expect("`TaffyTree::set_style` should be infallible.");
    }

    /// Returns the gap positions at `level` that the edge crosses.
    ///
    /// Only orthogonal edges that contact node faces along the rank axis cross
    /// gaps through a router.
    fn edge_positions(
        ctx: TaffyBuildCtx<'_>,
        level: EdgeGridLevel<'_>,
        ranks: &[NodeRank],
        edge_id: &EdgeId<'static>,
        edge: &Edge<'static>,
    ) -> Range<usize> {
        let none = 0..0;
        if !Self::edge_is_orthogonal(ctx, edge_id) {
            return none;
        }
        let (Some(info_from), Some(info_to), Some(assignment)) = (
            ctx.node_nesting_infos.get(&edge.from),
            ctx.node_nesting_infos.get(&edge.to),
            ctx.edge_face_assignments.get(edge_id),
        ) else {
            return none;
        };
        let chain_from = &info_from.ancestor_chain;
        let chain_to = &info_to.ancestor_chain;

        // Edges between a node and its descendant don't cross rank gaps.
        if edge.from != edge.to && (chain_from.contains(&edge.to) || chain_to.contains(&edge.from))
        {
            return none;
        }

        let rank_dir = ctx.render_options.rank_dir;
        let face_from = assignment.from_face;
        let face_to = assignment.to_face.or(assignment.from_face);
        let (Some(face_from), Some(face_to)) = (face_from, face_to) else {
            return none;
        };
        if !Self::face_is_rank_axis(rank_dir, face_from)
            || !Self::face_is_rank_axis(rank_dir, face_to)
        {
            return none;
        }
        let face_forward = EdgeFaceAssigner::forward_faces(rank_dir).0;

        // Depth of the direct children of this level in an ancestor chain, and
        // whether each endpoint is inside this level.
        let (child_depth, from_inside, to_inside) = match level {
            EdgeGridLevel::Inbuilt { entity_type, .. } => {
                let is_entity_type = |node_id: &NodeId<'static>| {
                    ctx.entity_types
                        .get(AsRef::<Id<'_>>::as_ref(node_id))
                        .is_some_and(|entity_types| entity_types.contains(entity_type))
                };
                let from_inside = chain_from.first().is_some_and(is_entity_type);
                let to_inside = chain_to.first().is_some_and(is_entity_type);
                if !(from_inside && to_inside) {
                    return none;
                }
                (0, true, true)
            }
            EdgeGridLevel::Container { node_id } => {
                let Some(info_container) = ctx.node_nesting_infos.get(node_id) else {
                    return none;
                };
                let child_depth = info_container.ancestor_chain.len();
                let is_inside = |chain: &[NodeId<'static>]| {
                    chain.len() > child_depth && chain[child_depth - 1] == *node_id
                };
                (child_depth, is_inside(chain_from), is_inside(chain_to))
            }
        };

        let container_id = match level {
            EdgeGridLevel::Inbuilt { .. } => None,
            EdgeGridLevel::Container { node_id } => Some(node_id),
        };
        let Some(node_ranks) = ctx.node_ranks_nested.ranks_for(container_id) else {
            return none;
        };
        let child_position = |chain: &[NodeId<'static>]| {
            let child_rank = node_ranks
                .get(&chain[child_depth])
                .copied()
                .unwrap_or_default();
            ranks.iter().position(|rank| *rank == child_rank)
        };

        match (from_inside, to_inside) {
            (true, true) => {
                let is_self_loop = edge.from == edge.to;
                let is_same_child = chain_from[child_depth] == chain_to[child_depth];
                // An edge deeper within one child is counted at a deeper level.
                if is_same_child && !(is_self_loop && chain_from.len() == child_depth + 1) {
                    return none;
                }
                let (Some(index_from), Some(index_to)) =
                    (child_position(chain_from), child_position(chain_to))
                else {
                    return none;
                };
                if index_from == index_to {
                    // A U shaped edge runs through the gap that its face
                    // points into.
                    let position = if face_from == face_forward {
                        index_from + 1
                    } else {
                        index_from
                    };
                    position..position + 1
                } else {
                    index_from.min(index_to) + 1..index_from.max(index_to) + 1
                }
            }
            (true, false) | (false, true) => {
                let (chain_inside, chain_outside, face_inside) = if from_inside {
                    (chain_from, chain_to, face_from)
                } else {
                    (chain_to, chain_from, face_to)
                };
                let Some(index_inside) = child_position(chain_inside) else {
                    return none;
                };
                let outside_is_lower = Self::outside_rank_is_lower(
                    ctx,
                    chain_inside,
                    chain_outside,
                    face_inside != face_forward,
                );

                // The gap between the container's label and its nearest rank
                // is on the low rank side for top to bottom diagrams, and on
                // the high rank side for bottom to top diagrams.
                if outside_is_lower {
                    let position_start = usize::from(rank_dir != RankDir::TopToBottom);
                    position_start..index_inside + 1
                } else {
                    let position_end = ranks.len() + usize::from(rank_dir == RankDir::BottomToTop);
                    index_inside + 1..position_end
                }
            }
            (false, false) => none,
        }
    }

    /// Returns whether the endpoint outside a container has a lower rank than
    /// the endpoint inside, compared at their lowest common ancestor.
    ///
    /// Returns `lower_when_equal` when both divergent ancestors have the same
    /// rank.
    fn outside_rank_is_lower(
        ctx: TaffyBuildCtx<'_>,
        chain_inside: &[NodeId<'static>],
        chain_outside: &[NodeId<'static>],
        lower_when_equal: bool,
    ) -> bool {
        let lca_depth = chain_inside
            .iter()
            .zip(chain_outside)
            .take_while(|(node_id_a, node_id_b)| node_id_a == node_id_b)
            .count();
        let lca_id = lca_depth.checked_sub(1).map(|index| &chain_inside[index]);
        let rank_of = |chain: &[NodeId<'static>]| {
            let node_ranks = ctx.node_ranks_nested.ranks_for(lca_id)?;
            let node_id = chain.get(lca_depth)?;
            node_ranks.get(node_id).copied()
        };
        let rank_inside = rank_of(chain_inside).unwrap_or_default();
        let rank_outside = rank_of(chain_outside).unwrap_or_default();

        match rank_outside.cmp(&rank_inside) {
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Greater => false,
            std::cmp::Ordering::Equal => lower_when_equal,
        }
    }

    /// Returns whether the edge is drawn with orthogonal lines.
    pub(super) fn edge_is_orthogonal(ctx: TaffyBuildCtx<'_>, edge_id: &EdgeId<'static>) -> bool {
        let is_interaction_edge = ctx
            .entity_types
            .get(AsRef::<Id<'_>>::as_ref(edge_id))
            .is_some_and(|entity_types| entity_types.iter().any(EntityType::is_interaction_edge));
        let edge_curvature = if is_interaction_edge {
            ctx.render_options.interaction_edge_curvature
        } else {
            ctx.render_options.dependency_edge_curvature
        };

        edge_curvature == disposition_model_common::edge::EdgeCurvature::Orthogonal
    }

    /// Returns whether the face points along the rank axis, e.g. `Top` for
    /// `RankDir::TopToBottom`.
    pub(super) fn face_is_rank_axis(rank_dir: RankDir, face: NodeFace) -> bool {
        match rank_dir {
            RankDir::TopToBottom | RankDir::BottomToTop => {
                matches!(face, NodeFace::Top | NodeFace::Bottom)
            }
            RankDir::LeftToRight | RankDir::RightToLeft => {
                matches!(face, NodeFace::Left | NodeFace::Right)
            }
        }
    }

    /// Returns the style for a router leaf, which spans the cross axis of its
    /// parent.
    fn router_style(rank_flex_direction: FlexDirection, router_length: f32) -> Style {
        let length = taffy::style::Dimension::length(router_length);
        let auto = taffy::style::Dimension::auto();
        let size = match flex_direction_invert(rank_flex_direction) {
            FlexDirection::Column | FlexDirection::ColumnReverse => Size {
                width: auto,
                height: length,
            },
            FlexDirection::Row | FlexDirection::RowReverse => Size {
                width: length,
                height: auto,
            },
        };

        Style {
            size,
            align_self: Some(AlignSelf::STRETCH),
            flex_shrink: 0.0,
            ..Default::default()
        }
    }
}
