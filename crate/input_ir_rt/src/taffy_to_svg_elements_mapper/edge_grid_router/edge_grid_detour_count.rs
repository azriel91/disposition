/// Number of rows that go around one zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EdgeGridDetourCount {
    /// Rows before the zone.
    pub(super) before: usize,
    /// Rows after the zone.
    pub(super) after: usize,
}
