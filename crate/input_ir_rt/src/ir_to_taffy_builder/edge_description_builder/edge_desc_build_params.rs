use disposition_ir_model::{
    edge::{Edge, EdgeId},
    entity::EntityType,
    node::{NodeId, NodeRank},
};
use disposition_model_common::edge::EdgeGroupId;

/// Parameters of `EdgeDescriptionBuilder::edge_desc_build` that specify the
/// edge whose description is built, and the level that the description is built
/// at.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeDescBuildParams<'params> {
    /// ID of the edge group that the edge is in, e.g. `edge_dep__t_a__t_b`.
    pub(super) edge_group_id: &'params EdgeGroupId<'static>,
    /// ID of the edge, e.g. `edge_dep__t_a__t_b__0`.
    pub(super) edge_id: &'params EdgeId<'static>,
    /// Nodes that the edge connects.
    pub(super) edge: &'params Edge<'static>,
    /// Entity type that both of the edge's divergent ancestors have, e.g.
    /// `EntityType::ThingDefault`.
    pub(super) target_entity_type: &'params EntityType,
    /// Container that is the lowest common ancestor of the edge's nodes, or
    /// `None` for the top level of the diagram.
    pub(super) lca_node_id: Option<&'params NodeId<'static>>,
    /// Ranks of the nodes at this level, in ascending order.
    pub(super) ranks: &'params [NodeRank],
}
