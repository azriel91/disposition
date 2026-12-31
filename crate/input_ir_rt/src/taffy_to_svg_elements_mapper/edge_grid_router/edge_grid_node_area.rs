use disposition_model_common::RankDir;
use disposition_taffy_model::{taffy::TaffyTree, TaffyNodeCtx};

use crate::TaffyNodeAbsoluteCoordinatesCalculator;

use super::{
    edge_grid_axis_range::EdgeGridAxisRange, edge_grid_obstacle::EdgeGridObstacle, EdgeGridRouter,
};

/// Position of a `taffy` node after layout, in `(cross, rank)` coordinates.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeGridNodeArea {
    /// Stretch of the node along the cross axis.
    pub(super) cross: EdgeGridAxisRange,
    /// Stretch of the node along the rank axis.
    pub(super) rank: EdgeGridAxisRange,
}

impl EdgeGridNodeArea {
    /// Returns the area of a node, or `None` when its layout cannot be read.
    pub(super) fn new(
        rank_dir: RankDir,
        taffy_node_id: taffy::NodeId,
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> Option<Self> {
        let layout = taffy_tree.layout(taffy_node_id).ok()?;
        let coordinates =
            TaffyNodeAbsoluteCoordinatesCalculator::calculate(taffy_tree, taffy_node_id, layout);
        let obstacle = EdgeGridObstacle {
            x: coordinates.x,
            y: coordinates.y,
            width: layout.size.width,
            height: layout.size.height,
        };

        let node_area = Self::from_obstacle(rank_dir, &obstacle);

        Some(node_area)
    }

    /// Returns the area that an obstacle covers.
    pub(super) fn from_obstacle(rank_dir: RankDir, obstacle: &EdgeGridObstacle) -> Self {
        let start = (obstacle.x, obstacle.y);
        let end = (obstacle.x + obstacle.width, obstacle.y + obstacle.height);
        let (cross_start, rank_start) = EdgeGridRouter::point_to_axes(rank_dir, start);
        let (cross_end, rank_end) = EdgeGridRouter::point_to_axes(rank_dir, end);
        let cross = EdgeGridAxisRange {
            start: cross_start,
            end: cross_end,
        };
        let rank = EdgeGridAxisRange {
            start: rank_start,
            end: rank_end,
        };

        Self { cross, rank }
    }
}
