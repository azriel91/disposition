/// Which rows of a rank gap an edge turns on, in the order the groups are laid
/// out from one rank to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EdgeGridRowGroup {
    /// U shaped edges of the rank before the gap.
    UTurnAfterRank,
    /// Edges between ranks.
    Crossing,
    /// U shaped edges of the rank after the gap.
    UTurnBeforeRank,
}
