use disposition_ir_model::edge::EdgeId;
use disposition_taffy_model::MdNodeTaffyIds;
use taffy::NodeId;

/// The description box of an edge that is drawn along another edge's path.
///
/// The box is stacked in the same position as the other edge's box.
pub struct FollowerDescriptionNode {
    /// ID of the follower edge, e.g. `edge_ix__t_a__t_b__1`.
    pub edge_id: EdgeId<'static>,

    /// The taffy leaf node (simple path) or `md_content_node` container
    /// (markdown path) for this edge.
    pub description_taffy_node_id: NodeId,

    /// Populated at `DiagramLod::Normal` with the markdown sub-tree IDs.
    pub md_node_taffy_ids: Option<MdNodeTaffyIds>,
}
