/// Where the edge that turns on a row comes from, in the order rows are
/// stacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum EdgeGridRowSide {
    /// A U shaped edge from the rank before the gap.
    UTurnBeforeGap,
    /// An edge between ranks.
    Crossing,
    /// A U shaped edge from the rank after the gap.
    UTurnAfterGap,
}
