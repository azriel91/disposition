use std::collections::BTreeMap;

use disposition_ir_model::{
    edge::EdgeId,
    entity::EntityType,
    node::{NodeHierarchy, NodeId, NodeRank, NodeShape},
    process::{ProcessStepGraph, ProcessStepLane, ProcessStepPlacement},
};
use disposition_model_common::{Id, Map};
use disposition_taffy_model::{
    taffy::{
        self, AlignItems, Display, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect,
        Size, Style,
    },
    EdgeDescriptionTaffyNodes, EdgeSpacerTaffyNodes, NodeToTaffyNodeIds, ProcessesIncluded,
    TaffyNodeKind, LANE_WIDTH, TEXT_LINE_HEIGHT,
};

use super::{
    edge_description_builder::EdgeDescriptionBuilder,
    edge_grid_router_builder::{EdgeGridLevel, EdgeGridRouterBuilder, UTurnContainerIds},
    edge_spacer_builder::{EdgeSpacerBuilder, TextContentSpacersBuilt},
    md_node_builder::MdNodeBuilder,
    rank_and_sibling_index_middle::RankAndSiblingIndexMiddle,
    taffy_build_ctx::TaffyBuildCtx,
    taffy_build_state::TaffyBuildState,
    taffy_container_builder::{NodeRankToTaffyNodeId, TaffyContainerBuilder},
    taffy_envelope_builder::TaffyEnvelopeBuilder,
    taffy_node_build_context::TaffyWrapperNodeStyles,
};
use crate::md_text::md_blocks_parser::MdBlocksParser;

use self::child_edge_spacers_and_descriptions_build_params::ChildEdgeSpacersAndDescriptionsBuildParams;

mod child_edge_spacers_and_descriptions_build_params;

/// Gap (in pixels) between a described node's text content and its
/// text-content edge spacers, and between adjacent spacers, so the snapped
/// descent columns of multiple traversing edges stay visually separated.
const TEXT_CONTENT_SPACER_GAP_PX: f32 = 12.0;

/// Half a line of vertical breathing room (in pixels) added below a diagram
/// node's markdown text.
///
/// The legacy single-leaf text measurement sized a node's text to
/// `(line_count + 0.5) * line_height`, i.e. a half-line of slack below the last
/// line. Now that every node's text is built through the markdown content path
/// -- whose tokens measure to exactly `line_count * line_height` -- this slack
/// is reapplied as bottom padding on the text wrapper so node heights (and the
/// geometry that depends on them, e.g. self-loop contact gaps and inter-rank
/// jog room) match the previous layout.
const NODE_TEXT_BREATHING_PX: f32 = 0.5 * TEXT_LINE_HEIGHT;

/// Builds taffy nodes for diagram nodes, handling both leaf nodes (no children)
/// and container nodes (with child hierarchies), grouping children by rank.
pub(crate) struct TaffyDiagramNodeBuilder;

/// A process step paired with its [`ProcessStepPlacement`].
///
/// Collected from a [`ProcessStepGraph`] so that step rows can be ordered by
/// their main-axis `row` before their taffy nodes are built, while keeping each
/// step's `lane` available without a second lookup.
struct StepPlacementEntry<'graph> {
    /// The process step node ID.
    step_node_id: &'graph NodeId<'static>,
    /// The step's row and lane within the git-graph layout.
    placement: &'graph ProcessStepPlacement,
}

/// `EdgeSpacer` / `EdgeDescription` taffy nodes produced while building a
/// container node's sub-tree.
///
/// These are created alongside nested diagram nodes and bubble up to the caller
/// so they can be merged into the diagram-wide spacer / description maps.
pub(crate) struct NestedEdgeTaffyNodes {
    /// Spacer taffy nodes inserted to route edge paths, keyed by edge ID.
    pub(crate) edge_spacer_taffy_nodes: Map<EdgeId<'static>, EdgeSpacerTaffyNodes>,
    /// Edge description container taffy nodes, keyed by edge ID.
    pub(crate) edge_description_taffy_nodes: Map<EdgeId<'static>, EdgeDescriptionTaffyNodes>,
}

impl NestedEdgeTaffyNodes {
    /// Returns an empty set of nested edge taffy nodes.
    fn new() -> Self {
        Self {
            edge_spacer_taffy_nodes: Map::new(),
            edge_description_taffy_nodes: Map::new(),
        }
    }

    /// Merges another set of nested edge taffy nodes into this one.
    fn extend(&mut self, other: NestedEdgeTaffyNodes) {
        EdgeSpacerTaffyNodes::map_merge(
            &mut self.edge_spacer_taffy_nodes,
            other.edge_spacer_taffy_nodes,
        );
        self.edge_description_taffy_nodes
            .extend(other.edge_description_taffy_nodes);
    }
}

/// Result of building all first-level diagram nodes.
pub(crate) struct FirstLevelNodesBuilt {
    /// First-level taffy nodes grouped by entity type, then by rank.
    pub(crate) entity_type_to_rank_nodes: Map<EntityType, NodeRankToTaffyNodeId>,
    /// Edge spacer / description taffy nodes created within nested containers.
    pub(crate) nested_edge_taffy_nodes: NestedEdgeTaffyNodes,
}

/// Result of building a container node's child taffy nodes, grouped by rank.
pub(crate) struct ChildNodesByRankBuilt {
    /// Child taffy node IDs grouped by their rank within the container.
    pub(crate) rank_to_taffy_ids: NodeRankToTaffyNodeId,
    /// Edge spacer / description taffy nodes created within nested containers.
    pub(crate) nested_edge_taffy_nodes: NestedEdgeTaffyNodes,
}

/// Result of building a container diagram node and its child hierarchy.
pub(crate) struct NodeWithChildHierarchyBuilt {
    /// The envelope taffy node wrapping the container node.
    pub(crate) envelope_node_id: taffy::NodeId,
    /// Edge spacer / description taffy nodes created within this node.
    pub(crate) nested_edge_taffy_nodes: NestedEdgeTaffyNodes,
}

impl TaffyDiagramNodeBuilder {
    /// Builds taffy nodes for all first-level nodes in the diagram, grouped by
    /// entity type and rank.
    pub(crate) fn build_first_level_nodes(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        processes_included: &ProcessesIncluded,
    ) -> FirstLevelNodesBuilt {
        let mut nested_edge_taffy_nodes = NestedEdgeTaffyNodes::new();

        let entity_type_to_node_rank_to_taffy_node_ids = ctx.node_hierarchy.iter().fold(
            Map::<EntityType, NodeRankToTaffyNodeId>::new(),
            |mut entity_type_to_node_rank_to_taffy_node_ids, (node_id, child_hierarchy)| {
                let node_id: &Id = node_id.as_ref();
                let Some(entity_type) = ctx
                    .entity_types
                    .get(node_id)
                    .and_then(|entity_types| entity_types.first())
                else {
                    // Skip nodes without an entity type -- probably something
                    // extra in the hierarchy without a node
                    // name.
                    return entity_type_to_node_rank_to_taffy_node_ids;
                };

                if matches!(entity_type, EntityType::ProcessDefault) {
                    match processes_included {
                        ProcessesIncluded::All => {}
                        ProcessesIncluded::Filter { process_ids } => {
                            if process_ids.contains(node_id) {
                                // Don't add this process.
                                return entity_type_to_node_rank_to_taffy_node_ids;
                            }
                        }
                    };
                }

                let wrapper_node_id = if child_hierarchy.is_empty() {
                    Self::build_node_without_child_hierarchy(ctx, state, node_id)
                } else {
                    let node_with_child_hierarchy_built = Self::build_node_with_child_hierarchy(
                        ctx,
                        state,
                        child_hierarchy,
                        node_id,
                        entity_type,
                    );
                    nested_edge_taffy_nodes
                        .extend(node_with_child_hierarchy_built.nested_edge_taffy_nodes);
                    node_with_child_hierarchy_built.envelope_node_id
                };

                let ir_node_id = NodeId::from(node_id.clone());
                let rank = ctx
                    .node_ranks_nested
                    .node_rank_for(&ir_node_id, ctx.node_nesting_infos)
                    .unwrap_or(NodeRank::new(0));

                entity_type_to_node_rank_to_taffy_node_ids
                    .entry(entity_type.clone())
                    .or_default()
                    .entry(rank)
                    .or_default()
                    .push(wrapper_node_id);

                entity_type_to_node_rank_to_taffy_node_ids
            },
        );

        FirstLevelNodesBuilt {
            entity_type_to_rank_nodes: entity_type_to_node_rank_to_taffy_node_ids,
            nested_edge_taffy_nodes,
        }
    }

    /// Adds the child taffy nodes for a given IR diagram node, grouped by rank.
    ///
    /// Returns a `BTreeMap` from `NodeRank` to the list of taffy node IDs at
    /// that rank. This allows the caller to create separate child containers
    /// for each rank level.
    pub(crate) fn build_child_nodes_by_rank(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
    ) -> ChildNodesByRankBuilt {
        let mut nested_edge_taffy_nodes = NestedEdgeTaffyNodes::new();

        let rank_to_taffy_ids = ctx.node_hierarchy.iter().fold(
            BTreeMap::new(),
            |mut rank_to_taffy_ids: NodeRankToTaffyNodeId, (node_id, child_hierarchy)| {
                let node_id: &Id = node_id.as_ref();
                let Some(entity_type) = ctx
                    .entity_types
                    .get(node_id)
                    .and_then(|entity_types| entity_types.first())
                else {
                    // Skip nodes without an entity type -- probably something
                    // extra in the hierarchy without a node
                    // name.
                    return rank_to_taffy_ids;
                };

                let taffy_node_id = if child_hierarchy.is_empty() {
                    Self::build_node_without_child_hierarchy(ctx, state, node_id)
                } else {
                    let node_with_child_hierarchy_built = Self::build_node_with_child_hierarchy(
                        ctx,
                        state,
                        child_hierarchy,
                        node_id,
                        entity_type,
                    );
                    nested_edge_taffy_nodes
                        .extend(node_with_child_hierarchy_built.nested_edge_taffy_nodes);
                    node_with_child_hierarchy_built.envelope_node_id
                };

                let ir_node_id = NodeId::from(node_id.clone());

                // Process steps are ordered by their process step rank (derived
                // from process step dependencies), with declaration order as
                // the tiebreaker within a rank. All other nodes
                // use the hierarchy-aware node ranks.
                let rank = if matches!(entity_type, EntityType::ProcessStepDefault) {
                    ctx.process_step_ranks
                        .get(&ir_node_id)
                        .map(|process_step_rank| NodeRank::new(process_step_rank.value()))
                        .unwrap_or(NodeRank::new(0))
                } else {
                    ctx.node_ranks_nested
                        .node_rank_for(&ir_node_id, ctx.node_nesting_infos)
                        .unwrap_or(NodeRank::new(0))
                };

                rank_to_taffy_ids
                    .entry(rank)
                    .or_default()
                    .push(taffy_node_id);

                rank_to_taffy_ids
            },
        );

        ChildNodesByRankBuilt {
            rank_to_taffy_ids,
            nested_edge_taffy_nodes,
        }
    }

    fn build_node_without_child_hierarchy(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        node_id: &Id<'static>,
    ) -> taffy::NodeId {
        let ir_node_id = NodeId::from(node_id.clone());
        let node_shape = ctx
            .node_shapes
            .get(&ir_node_id)
            .unwrap_or_else(|| panic!("There was no node shape for {ir_node_id}."));
        match node_shape {
            NodeShape::Rect(_node_shape_rect) => {
                let taffy_style = TaffyContainerBuilder::taffy_container_style(
                    ctx.node_layouts,
                    node_id,
                    Size::auto(),
                );
                let taffy_text_node_id =
                    Self::text_leaf_build(ctx, state, node_id, &ir_node_id, taffy_style);

                Self::node_envelope_finalize(
                    ctx,
                    state,
                    &ir_node_id,
                    taffy_text_node_id,
                    NodeToTaffyNodeIds::Leaf {
                        text_node_id: taffy_text_node_id,
                    },
                )
            }
            NodeShape::Circle(node_shape_circle) => {
                // Circle leaf:
                //
                // ```yaml
                // label_wrapper_node: # flex row
                //   - circle_node
                //   - text_node
                // ```
                let circle_node_id =
                    Self::circle_leaf_build(state, node_id, node_shape_circle.radius());

                let text_style = Style::default();
                let taffy_text_node_id =
                    Self::text_leaf_build(ctx, state, node_id, &ir_node_id, text_style);

                let label_wrapper_style = TaffyContainerBuilder::taffy_container_style(
                    ctx.node_layouts,
                    node_id,
                    Size::auto(),
                );

                // Override to flex row for circle + text side by side
                let label_wrapper_style = Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    gap: Size::length(4.0f32),
                    ..label_wrapper_style
                };

                let wrapper_node_id = state
                    .taffy_tree
                    .new_with_children(label_wrapper_style, &[circle_node_id, taffy_text_node_id])
                    .unwrap_or_else(|e| {
                        panic!("Expected to create label wrapper node for {node_id}. Error: {e}")
                    });

                Self::node_envelope_finalize(
                    ctx,
                    state,
                    &ir_node_id,
                    wrapper_node_id,
                    NodeToTaffyNodeIds::LeafWithCircle {
                        wrapper_node_id,
                        circle_node_id,
                        text_node_id: taffy_text_node_id,
                    },
                )
            }
        }
    }

    fn build_node_with_child_hierarchy(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        child_hierarchy: &NodeHierarchy<'static>,
        node_id: &Id<'static>,
        entity_type: &EntityType,
    ) -> NodeWithChildHierarchyBuilt {
        let ir_node_id = NodeId::from(node_id.clone());
        let mut nested_edge_taffy_nodes = NestedEdgeTaffyNodes::new();

        // Processes with a git-graph layout lay their step circles out in lanes
        // instead of rank containers. Connectors between steps are drawn later
        // by `ProcessStepGraphEdgesBuilder`, so no edge spacers /
        // descriptions are produced here.
        if matches!(entity_type, EntityType::ProcessDefault)
            && let Some(process_step_graph) = ctx.process_step_graphs.get(&ir_node_id)
        {
            let envelope_node_id = Self::process_node_step_graph_build(
                ctx,
                state,
                node_id,
                &ir_node_id,
                process_step_graph,
            );
            return NodeWithChildHierarchyBuilt {
                envelope_node_id,
                nested_edge_taffy_nodes,
            };
        }

        let TaffyWrapperNodeStyles {
            wrapper_style,
            text_style,
            child_container_style,
        } = TaffyContainerBuilder::taffy_wrapper_node_styles(ctx.node_layouts, node_id);
        let taffy_text_node_id =
            Self::text_leaf_build(ctx, state, node_id, &ir_node_id, text_style);

        // For described nodes, add one "text-content spacer" per
        // cross-container edge that traverses this node, placed to the
        // right of the text content in a `Row` wrapper. This gives
        // those edges a waypoint at the text band so they route around
        // the description rather than across it.
        let TextContentSpacersBuilt {
            spacer_taffy_node_ids: text_content_spacer_ids,
            edge_spacer_taffy_nodes: text_content_spacer_taffy_nodes,
        } = EdgeSpacerBuilder::build_text_content_spacers(
            ctx,
            state.taffy_tree,
            &ir_node_id,
            child_hierarchy,
        );
        EdgeSpacerTaffyNodes::map_merge(
            &mut nested_edge_taffy_nodes.edge_spacer_taffy_nodes,
            text_content_spacer_taffy_nodes,
        );
        let taffy_text_content_node_id = if text_content_spacer_ids.is_empty() {
            taffy_text_node_id
        } else {
            let mut text_content_row_children = vec![taffy_text_node_id];
            text_content_row_children.extend(text_content_spacer_ids);
            let text_content_row_style = Style {
                display: Display::Flex,
                // Text-content spacers are built only for the vertical flows
                // `TopToBottom` / `BottomToTop` (see
                // `EdgeSpacerBuilder::build_text_content_spacers`), where the
                // label band is a horizontal strip and the spacers sit in a row
                // to its right. The label stays above the ranks in both, so the
                // same row layout -- and the `margin.bottom` jog room between
                // the label and the adjacent rank -- applies to each.
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::STRETCH,
                gap: Size::length(TEXT_CONTENT_SPACER_GAP_PX),
                ..Default::default()
            };
            state
                .taffy_tree
                .new_with_children(text_content_row_style, &text_content_row_children)
                .unwrap_or_else(|e| {
                    panic!("Expected to create text content row node for {node_id}. Error: {e}")
                })
        };

        // Build the child nodes within this container's own hierarchy.
        let child_ctx = TaffyBuildCtx {
            node_hierarchy: child_hierarchy,
            ..ctx
        };
        let ChildNodesByRankBuilt {
            mut rank_to_taffy_ids,
            nested_edge_taffy_nodes: child_nested_edge_taffy_nodes,
        } = Self::build_child_nodes_by_rank(child_ctx, state);
        nested_edge_taffy_nodes.extend(child_nested_edge_taffy_nodes);

        // Build the edge spacer + edge-description-container taffy nodes for
        // the edges at this nesting level, inserting rank spacers into
        // `rank_to_taffy_ids` and accumulating taffy nodes into
        // `nested_edge_taffy_nodes`.
        let mut u_turn_container_ids = UTurnContainerIds::default();
        let child_edge_nodes_build_params = ChildEdgeSpacersAndDescriptionsBuildParams {
            child_hierarchy,
            lca_node_id: &ir_node_id,
            child_container_style: &child_container_style,
            rank_to_taffy_ids: &mut rank_to_taffy_ids,
            nested_edge_taffy_nodes: &mut nested_edge_taffy_nodes,
            u_turn_container_ids: &mut u_turn_container_ids,
        };
        let mut position_to_container_ids = Self::child_edge_spacers_and_descriptions_build(
            ctx,
            state,
            child_edge_nodes_build_params,
        );

        // === Build Rank-Based Child Containers === //
        //
        // Instead of a single child container with all children, we create one
        // child container per rank level. This causes higher-ranked nodes to be
        // positioned further along the wrapper's flex direction (down for
        // column, right for row).
        //
        // ```yaml
        // wrapper_node:
        //   text_node: 'node text'
        //   child_container_0: {} # nodes with rank n
        //   child_container_1: {} # nodes with rank n + 1
        //   child_container_2: {} # nodes with rank n + 2
        // ```
        let ranks = rank_to_taffy_ids.keys().copied().collect::<Vec<_>>();
        let edge_grid_level = EdgeGridLevel::Container {
            node_id: &ir_node_id,
        };
        EdgeGridRouterBuilder::build(
            ctx,
            state,
            edge_grid_level,
            &ranks,
            child_container_style.flex_direction,
            &mut position_to_container_ids,
            &u_turn_container_ids,
        );

        TaffyContainerBuilder::rank_taffy_ids_reverse_if_direction_reversed(
            &child_container_style,
            &mut rank_to_taffy_ids,
        );
        let rank_to_container: BTreeMap<NodeRank, taffy::NodeId> = rank_to_taffy_ids
            .into_iter()
            .map(|(rank, taffy_ids)| {
                let container = state
                    .taffy_tree
                    .new_with_children(child_container_style.clone(), &taffy_ids)
                    .unwrap_or_else(|e| {
                        panic!(
                            "Expected to create rank child container node for {node_id}. \
                             Error: {e}"
                        )
                    });
                state.taffy_id_to_kind.insert(
                    container,
                    TaffyNodeKind::RankContainer {
                        node_id: ir_node_id.clone(),
                        rank,
                    },
                );
                (rank, container)
            })
            .collect();
        let rank_container_ids = TaffyContainerBuilder::rank_containers_interleave(
            rank_to_container,
            position_to_container_ids,
        );

        // Stack the per-rank containers along the axis inverted from the
        // within-rank sibling axis, so higher-ranked nodes are positioned
        // further along the diagram's `RankDir`. The wrapper itself stays a
        // flex column so the node label remains above its child ranks.
        //
        // When the rank stacking axis already matches the wrapper's column
        // axis (the default `top_to_bottom`, where within-rank siblings flow
        // along `Row`), the rank containers can be the wrapper's direct
        // children -- a dedicated stacking container would only add a layout
        // level. For every other `RankDir`, the ranks are wrapped in a stacking
        // container so they flow along the rank axis while the label stays on
        // top.
        let rank_stacking_container_style =
            TaffyContainerBuilder::rank_stacking_container_style(&child_container_style);
        let ranks_are_beside_label =
            rank_stacking_container_style.flex_direction == wrapper_style.flex_direction;
        let mut rank_sibling_ids = Vec::new();
        if ranks_are_beside_label {
            rank_sibling_ids.push(taffy_text_content_node_id);
        }
        rank_sibling_ids.extend(rank_container_ids.iter().copied());
        let layout_id: &Id<'static> = ir_node_id.as_ref();
        EdgeGridRouterBuilder::gaps_overlap(
            state.taffy_tree,
            ctx.node_layouts,
            layout_id,
            child_container_style.flex_direction,
            &rank_sibling_ids,
            state.edge_grid_router_taffy_nodes,
        );

        let rank_content_node_ids = if ranks_are_beside_label {
            rank_container_ids
        } else {
            let rank_stacking_container_id = state
                .taffy_tree
                .new_with_children(rank_stacking_container_style, &rank_container_ids)
                .unwrap_or_else(|e| {
                    panic!(
                        "Expected to create rank stacking container node for {node_id}. \
                             Error: {e}"
                    )
                });
            state.taffy_id_to_kind.insert(
                rank_stacking_container_id,
                TaffyNodeKind::RankStackingContainer {
                    node_id: ir_node_id.clone(),
                },
            );
            vec![rank_stacking_container_id]
        };

        let node_shape = ctx
            .node_shapes
            .get(&ir_node_id)
            .unwrap_or_else(|| panic!("There was no node shape for {ir_node_id}."));

        // Build the wrapper node (the envelope's primary child) and the
        // `NodeToTaffyNodeIds` record describing this node's taffy sub-tree.
        let (wrapper_node_id, node_to_taffy_node_ids) = match node_shape {
            NodeShape::Rect(_node_shape_rect) => {
                let mut wrapper_children = vec![taffy_text_content_node_id];
                wrapper_children.extend(rank_content_node_ids);

                let wrapper_node_id = state
                    .taffy_tree
                    .new_with_children(wrapper_style, &wrapper_children)
                    .unwrap_or_else(|e| {
                        panic!("Expected to create wrapper node for {node_id}. Error: {e}")
                    });

                (
                    wrapper_node_id,
                    NodeToTaffyNodeIds::Wrapper {
                        wrapper_node_id,
                        text_node_id: taffy_text_node_id,
                    },
                )
            }
            NodeShape::Circle(node_shape_circle) => {
                // Circle wrapper:
                //
                // ```yaml
                // wrapper_node:
                //   - label_wrapper_node: # flex row
                //     - circle_node
                //     - text_node
                //   - child_container_0  # rank n
                //   - child_container_1  # rank n + 1
                // ```
                let circle_node_id =
                    Self::circle_leaf_build(state, node_id, node_shape_circle.radius());

                let label_wrapper_style = Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    gap: Size::length(4.0f32),
                    ..Default::default()
                };

                let label_wrapper_node_id = state
                    .taffy_tree
                    .new_with_children(
                        label_wrapper_style,
                        &[circle_node_id, taffy_text_content_node_id],
                    )
                    .unwrap_or_else(|e| {
                        panic!("Expected to create label wrapper node for {node_id}. Error: {e}")
                    });

                let mut wrapper_children = vec![label_wrapper_node_id];
                wrapper_children.extend(rank_content_node_ids);

                let wrapper_node_id = state
                    .taffy_tree
                    .new_with_children(wrapper_style, &wrapper_children)
                    .unwrap_or_else(|e| {
                        panic!("Expected to create wrapper node for {node_id}. Error: {e}")
                    });

                (
                    wrapper_node_id,
                    NodeToTaffyNodeIds::WrapperCircle {
                        wrapper_node_id,
                        label_wrapper_node_id,
                        circle_node_id,
                        text_node_id: taffy_text_node_id,
                    },
                )
            }
        };

        let envelope_node_id = Self::node_envelope_finalize(
            ctx,
            state,
            &ir_node_id,
            wrapper_node_id,
            node_to_taffy_node_ids,
        );

        NodeWithChildHierarchyBuilt {
            envelope_node_id,
            nested_edge_taffy_nodes,
        }
    }

    /// Builds the edge spacer and edge-description-container taffy nodes for
    /// the edges at one container's nesting level.
    ///
    /// Rank-based and cross-container spacers are inserted into
    /// `rank_to_taffy_ids`; all created spacer / description taffy nodes are
    /// accumulated into `nested_edge_taffy_nodes`. Returns the
    /// edge-description containers keyed by their interleave position, to be
    /// merged with the rank containers by `rank_containers_interleave`.
    fn child_edge_spacers_and_descriptions_build(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        build_params: ChildEdgeSpacersAndDescriptionsBuildParams<'_>,
    ) -> BTreeMap<Option<NodeRank>, Vec<taffy::NodeId>> {
        let ChildEdgeSpacersAndDescriptionsBuildParams {
            child_hierarchy,
            lca_node_id,
            child_container_style,
            rank_to_taffy_ids,
            nested_edge_taffy_nodes,
            u_turn_container_ids,
        } = build_params;

        // Edges are grouped by the entity type of their endpoints' containers.
        let target_entity_types = [
            EntityType::ThingDefault,
            EntityType::TagDefault,
            EntityType::ProcessDefault,
        ];

        // === Insert spacer nodes for edges nested within this node === //
        target_entity_types.iter().for_each(|target_entity_type| {
            EdgeSpacerTaffyNodes::map_merge(
                &mut nested_edge_taffy_nodes.edge_spacer_taffy_nodes,
                EdgeSpacerBuilder::build(
                    ctx,
                    state.taffy_tree,
                    target_entity_type,
                    rank_to_taffy_ids,
                    Some(lca_node_id),
                ),
            );
        });

        // === Insert spacer nodes for edges crossing this container === //
        //
        // When an edge has one endpoint outside this container and the other
        // deeply nested inside, the edge path needs waypoints alongside the
        // intermediate sibling children so it routes around them instead of
        // drawing over them.
        EdgeSpacerTaffyNodes::map_merge(
            &mut nested_edge_taffy_nodes.edge_spacer_taffy_nodes,
            EdgeSpacerBuilder::build_cross_container_spacers(
                ctx,
                state.taffy_tree,
                rank_to_taffy_ids,
                lca_node_id,
                child_hierarchy,
            ),
        );

        // === Build edge_description_container nodes for described edges at
        // this === level === //
        let mut position_to_container_ids: BTreeMap<Option<NodeRank>, Vec<taffy::NodeId>> =
            BTreeMap::new();
        let mut same_rank_position_to_container_ids: BTreeMap<
            RankAndSiblingIndexMiddle,
            Vec<taffy::NodeId>,
        > = BTreeMap::new();
        let edge_description_container_style = child_container_style;
        target_entity_types.iter().for_each(|target_entity_type| {
            let edge_description_containers_build_result = EdgeDescriptionBuilder::build(
                ctx,
                state.taffy_tree,
                target_entity_type,
                Some(lca_node_id),
                edge_description_container_style,
                rank_to_taffy_ids,
            );
            nested_edge_taffy_nodes
                .edge_description_taffy_nodes
                .extend(edge_description_containers_build_result.edge_description_taffy_nodes);
            u_turn_container_ids.before_rank.extend(
                edge_description_containers_build_result
                    .u_turn_container_ids
                    .before_rank,
            );
            u_turn_container_ids.after_rank.extend(
                edge_description_containers_build_result
                    .u_turn_container_ids
                    .after_rank,
            );
            edge_description_containers_build_result
                .position_to_container_ids
                .into_iter()
                .for_each(|(pos, containers)| {
                    position_to_container_ids
                        .entry(pos)
                        .or_default()
                        .extend(containers);
                });
            edge_description_containers_build_result
                .same_rank_position_to_container_ids
                .into_iter()
                .for_each(|(position, containers)| {
                    same_rank_position_to_container_ids
                        .entry(position)
                        .or_default()
                        .extend(containers);
                });
        });

        // === Build edge_description_container spacers === //
        //
        // For each edge that crosses through an edge_description_container at
        // this nesting level, insert a spacer inside that container. Must run
        // before position_to_container_ids is consumed by
        // `rank_containers_interleave`.
        target_entity_types.iter().for_each(|target_entity_type| {
            let edge_desc_container_spacers = EdgeSpacerBuilder::build_edge_desc_container_spacers(
                ctx,
                state.taffy_tree,
                target_entity_type,
                Some(lca_node_id),
                &position_to_container_ids,
                &same_rank_position_to_container_ids,
                &nested_edge_taffy_nodes.edge_description_taffy_nodes,
            );
            edge_desc_container_spacers
                .into_iter()
                .for_each(|(edge_id, new_spacers)| {
                    nested_edge_taffy_nodes
                        .edge_spacer_taffy_nodes
                        .entry(edge_id)
                        .or_default()
                        .merge(new_spacers);
                });
        });

        position_to_container_ids
    }

    /// Builds a fixed-size circle leaf taffy node of the given radius.
    ///
    /// Used for both circle-shaped leaf nodes and circle-shaped container
    /// wrappers. `node_id` is only used for the panic message.
    fn circle_leaf_build(
        state: &mut TaffyBuildState<'_>,
        node_id: &Id<'static>,
        circle_radius: f32,
    ) -> taffy::NodeId {
        let circle_diameter = circle_radius * 2.0;
        state
            .taffy_tree
            .new_leaf(Style {
                size: Size {
                    width: taffy::style::Dimension::length(circle_diameter),
                    height: taffy::style::Dimension::length(circle_diameter),
                },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .unwrap_or_else(|e| {
                panic!("Expected to create circle leaf node for {node_id}. Error: {e}")
            })
    }

    /// Records a built diagram node's taffy IDs and wraps it in an envelope.
    ///
    /// Common tail shared by every diagram-node builder: records the
    /// `node_to_taffy_node_ids`, builds the envelope around `primary_node_id`
    /// (the text leaf or wrapper that the envelope sizes itself to), registers
    /// any new edge-label leaves and the envelope / taffy-id mappings, then
    /// returns the envelope node ID.
    fn node_envelope_finalize(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        ir_node_id: &NodeId<'static>,
        primary_node_id: taffy::NodeId,
        node_to_taffy_node_ids: NodeToTaffyNodeIds,
    ) -> taffy::NodeId {
        state
            .node_id_to_taffy
            .insert(ir_node_id.clone(), node_to_taffy_node_ids);
        let (envelope_node_id, edge_label_leaf_builts_new) = TaffyEnvelopeBuilder::build(
            state.taffy_tree,
            ir_node_id,
            primary_node_id,
            ctx.node_face_edges,
            state.taffy_id_to_kind,
            ctx,
        );
        state
            .edge_label_leaf_builts
            .extend(edge_label_leaf_builts_new);
        state
            .node_id_to_envelope_taffy_node
            .insert(ir_node_id.clone(), envelope_node_id);
        state
            .taffy_id_to_node
            .insert(primary_node_id, ir_node_id.clone());
        state.taffy_id_to_kind.insert(
            envelope_node_id,
            TaffyNodeKind::Envelope {
                node_id: ir_node_id.clone(),
            },
        );

        envelope_node_id
    }

    /// Builds a process node whose steps use the git-graph lane layout.
    ///
    /// The process `wrapper_node` is a flex column holding the process label
    /// followed by one step row per step (ordered by the step's row in the
    /// graph). Each step row places the step circle in its lane and the step
    /// label in a shared, left-aligned text column. Returns the envelope node
    /// wrapping the process.
    fn process_node_step_graph_build(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        node_id: &Id<'static>,
        ir_node_id: &NodeId<'static>,
        process_step_graph: &ProcessStepGraph<'static>,
    ) -> taffy::NodeId {
        let TaffyWrapperNodeStyles {
            wrapper_style,
            text_style,
            child_container_style: _,
        } = TaffyContainerBuilder::taffy_wrapper_node_styles(ctx.node_layouts, node_id);

        // Process label.
        let process_text_node_id =
            Self::text_leaf_build(ctx, state, node_id, ir_node_id, text_style);

        let lane_count = process_step_graph.lane_count;

        // Steps ordered by row (main-axis position).
        let mut step_entries: Vec<StepPlacementEntry<'_>> = process_step_graph
            .step_placements
            .iter()
            .map(|(step_node_id, placement)| StepPlacementEntry {
                step_node_id,
                placement,
            })
            .collect();
        step_entries.sort_by_key(|step_entry| step_entry.placement.row);

        let mut wrapper_children = vec![process_text_node_id];
        wrapper_children.extend(step_entries.iter().map(|step_entry| {
            Self::process_step_graph_leaf_build(
                ctx,
                state,
                step_entry.step_node_id,
                step_entry.placement.lane,
                lane_count,
            )
        }));

        let wrapper_node_id = state
            .taffy_tree
            .new_with_children(wrapper_style, &wrapper_children)
            .unwrap_or_else(|e| {
                panic!("Expected to create process wrapper node for {node_id}. Error: {e}")
            });

        Self::node_envelope_finalize(
            ctx,
            state,
            ir_node_id,
            wrapper_node_id,
            NodeToTaffyNodeIds::Wrapper {
                wrapper_node_id,
                text_node_id: process_text_node_id,
            },
        )
    }

    /// Builds a single process step row for the git-graph layout.
    ///
    /// The row is a flex row of `[lane_gutter, text]`. The `lane_gutter` has a
    /// fixed width of `lane_count * LANE_WIDTH` and holds the step's circle
    /// offset to its lane, so the text always begins at the same x across steps
    /// (a single left-aligned column). Records the step as a
    /// [`NodeToTaffyNodeIds::LeafWithCircle`].
    fn process_step_graph_leaf_build(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        step_node_id: &NodeId<'static>,
        lane: ProcessStepLane,
        lane_count: u32,
    ) -> taffy::NodeId {
        let step_id: &Id<'static> = step_node_id.as_ref();

        let radius = match ctx.node_shapes.get(step_node_id) {
            Some(NodeShape::Circle(node_shape_circle)) => node_shape_circle.radius(),
            _ => LANE_WIDTH / 2.0 - 4.0,
        };
        let diameter = radius * 2.0;

        // Circle centred within its lane: intra-lane centring + lane offset.
        let circle_margin_left =
            ((LANE_WIDTH - diameter) / 2.0).max(0.0) + lane.value() as f32 * LANE_WIDTH;
        let circle_node_id = state
            .taffy_tree
            .new_leaf(Style {
                size: Size {
                    width: taffy::style::Dimension::length(diameter),
                    height: taffy::style::Dimension::length(diameter),
                },
                flex_shrink: 0.0,
                margin: Rect {
                    left: LengthPercentageAuto::length(circle_margin_left),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .unwrap_or_else(|e| {
                panic!("Expected to create circle leaf node for {step_id}. Error: {e}")
            });

        // Fixed-width gutter holding the lane circle, so the text column
        // aligns.
        let gutter_width = lane_count as f32 * LANE_WIDTH;
        let lane_gutter_node_id = state
            .taffy_tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    flex_shrink: 0.0,
                    size: Size {
                        width: taffy::style::Dimension::length(gutter_width),
                        height: taffy::style::Dimension::auto(),
                    },
                    ..Default::default()
                },
                &[circle_node_id],
            )
            .unwrap_or_else(|e| {
                panic!("Expected to create lane gutter node for {step_id}. Error: {e}")
            });

        let taffy_text_node_id =
            Self::text_leaf_build(ctx, state, step_id, step_node_id, Style::default());

        let step_wrapper_node_id = state
            .taffy_tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    gap: Size::length(4.0f32),
                    ..Default::default()
                },
                &[lane_gutter_node_id, taffy_text_node_id],
            )
            .unwrap_or_else(|e| {
                panic!("Expected to create step wrapper node for {step_id}. Error: {e}")
            });

        state.node_id_to_taffy.insert(
            step_node_id.clone(),
            NodeToTaffyNodeIds::ProcessStepGraphLeaf {
                wrapper_node_id: step_wrapper_node_id,
                circle_node_id,
                text_node_id: taffy_text_node_id,
            },
        );
        state
            .taffy_id_to_node
            .insert(taffy_text_node_id, step_node_id.clone());

        step_wrapper_node_id
    }

    /// Creates the text leaf for a diagram node.
    ///
    /// Builds a markdown content sub-tree via `MdNodeBuilder` from the node's
    /// precomputed markdown text and wraps it in `wrapper_style` to preserve
    /// padding and margin. Records the `MdNodeTaffyIds` in the accumulator.
    ///
    /// The precomputed text already encodes the level of detail: at
    /// `DiagramLod::Simple` it is the node name only, and at
    /// `DiagramLod::Normal` the description is appended (see
    /// `TaffyBuildCtx::node_md_texts_compute`), so this builder is
    /// LOD-agnostic.
    fn text_leaf_build(
        ctx: TaffyBuildCtx<'_>,
        state: &mut TaffyBuildState<'_>,
        node_id: &Id<'static>,
        ir_node_id: &NodeId<'static>,
        wrapper_style: Style,
    ) -> taffy::NodeId {
        let markdown = ctx
            .node_md_text(node_id)
            .unwrap_or_else(|| node_id.as_str());
        let blocks = MdBlocksParser::parse(markdown);
        let md_ids = MdNodeBuilder::build(state.taffy_tree, &blocks, ctx.char_width);

        // Reapply the legacy half-line of breathing room below the text as
        // bottom padding on the wrapper, keeping node heights stable now that
        // all text is measured via the markdown content path.
        let wrapper_style = Style {
            padding: Rect {
                bottom: LengthPercentage::length(
                    wrapper_style.padding.bottom.into_raw().value() + NODE_TEXT_BREATHING_PX,
                ),
                ..wrapper_style.padding
            },
            ..wrapper_style
        };

        let text_node_id = state
            .taffy_tree
            .new_with_children(wrapper_style, &[md_ids.content_node_id])
            .expect("Expected to create markdown wrapper node");
        state.md_node_taffy_ids.insert(ir_node_id.clone(), md_ids);
        text_node_id
    }
}
