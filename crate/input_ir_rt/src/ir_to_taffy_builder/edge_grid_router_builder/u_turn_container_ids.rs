/// The description containers of U shaped edges at one level.
#[derive(Clone, Debug, Default)]
pub(crate) struct UTurnContainerIds {
    /// Containers beside edges that turn before their rank, e.g. above the rank
    /// for `RankDir::TopToBottom`.
    pub(crate) before_rank: Vec<taffy::NodeId>,
    /// Containers beside edges that turn after their rank, e.g. below the rank
    /// for `RankDir::TopToBottom`.
    pub(crate) after_rank: Vec<taffy::NodeId>,
}
