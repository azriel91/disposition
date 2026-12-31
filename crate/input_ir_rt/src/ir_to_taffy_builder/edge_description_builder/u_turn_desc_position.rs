use disposition_ir_model::node::NodeRank;

/// Gap where the description containers of U shaped edges are inserted.
///
/// # Example values
///
/// Edges that turn above the first rank have `rank_below: None` and
/// `is_after_rank: false`. Edges that turn below that rank have
/// `rank_below: Some(NodeRank::new(0))` and `is_after_rank: true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UTurnDescPosition {
    /// Rank that the container is interleaved after, or `None` for before all
    /// ranks.
    pub rank_below: Option<NodeRank>,
    /// Whether the edges turn after their nodes' rank, so that the container
    /// goes after the gap's `EdgeGridRouter`, away from the nodes.
    pub is_after_rank: bool,
}
