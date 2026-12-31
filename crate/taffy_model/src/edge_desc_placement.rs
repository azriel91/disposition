/// Where an edge's description box is, relative to the edge's nodes.
///
/// # Example values
///
/// * `BetweenRanks`: an edge from a node in rank `0` to a node in rank `1`.
/// * `BetweenSiblings`: an edge between two adjacent nodes in the same rank.
/// * `BesideUTurn`: an orthogonal edge that leaves and enters the `Top` faces
///   of two nodes in the same rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeDescPlacement {
    /// Between the ranks of the two nodes, and the edge path passes through the
    /// box.
    BetweenRanks,
    /// Between two nodes within their shared rank, and the edge path passes
    /// through the box.
    BetweenSiblings,
    /// In the gap beside the shared rank where a U shaped edge turns, and the
    /// edge path runs alongside the box.
    BesideUTurn,
}
