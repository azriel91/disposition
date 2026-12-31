use disposition_ir_model::node::{NodeHierarchy, NodeId};
use disposition_taffy_model::taffy::Style;

use crate::ir_to_taffy_builder::{
    edge_grid_router_builder::UTurnContainerIds, taffy_container_builder::NodeRankToTaffyNodeId,
};

use super::NestedEdgeTaffyNodes;

/// Parameters of
/// `TaffyDiagramNodeBuilder::child_edge_spacers_and_descriptions_build` that
/// specify one container, and the collections that the built nodes are added
/// to.
pub(super) struct ChildEdgeSpacersAndDescriptionsBuildParams<'params> {
    /// Child nodes of the container.
    pub(super) child_hierarchy: &'params NodeHierarchy<'static>,
    /// ID of the container, which is the lowest common ancestor of the edges,
    /// e.g. `t_aws`.
    pub(super) lca_node_id: &'params NodeId<'static>,
    /// Style of the container that holds the child nodes, which each edge
    /// description container's style is based on.
    pub(super) child_container_style: &'params Style,
    /// `taffy` nodes of each rank in the container, which spacers and
    /// descriptions between sibling nodes are inserted into.
    pub(super) rank_to_taffy_ids: &'params mut NodeRankToTaffyNodeId,
    /// Edge spacer and edge description `taffy` nodes, keyed by edge ID.
    pub(super) nested_edge_taffy_nodes: &'params mut NestedEdgeTaffyNodes,
    /// Containers of the descriptions of U shaped edges.
    pub(super) u_turn_container_ids: &'params mut UTurnContainerIds,
}
