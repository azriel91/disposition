use std::cmp::Reverse;

use disposition_model_common::{Map, RankDir};
use disposition_taffy_model::{taffy::TaffyTree, EdgeGridRouterTaffyNode, TaffyNodeCtx};

use crate::AbsoluteCoordinates;

use super::{
    edge_grid_axis_range::EdgeGridAxisRange, edge_grid_columns::EdgeGridColumns,
    edge_grid_desc_box::EdgeGridDescBox, edge_grid_node_area::EdgeGridNodeArea,
    edge_grid_row_order::EdgeGridRowSpan, edge_grid_row_side::EdgeGridRowSide, EdgeGridDesc,
    EdgeGridRoute, EdgeGridRouter, RouterArea, COORDINATE_EPSILON,
};

/// A stretch of a route that runs along the rank axis.
#[derive(Clone, Copy, Debug)]
struct RouteColumn {
    /// Cross axis coordinate of the stretch, e.g. `143.0`.
    cross: f32,
    /// Stretch along the rank axis.
    rank: EdgeGridAxisRange,
}

/// Positions the description boxes of U shaped edges beside their turns.
///
/// In a rank gap with descriptions, the rows and descriptions are stacked along
/// the rank axis so that no U shaped edge's leg reaches a description:
///
/// 1. Rows of U shaped edges from the rank before the gap.
/// 2. Rows of edges between ranks, or description boxes.
/// 3. Rows of U shaped edges from the rank after the gap.
pub(super) struct EdgeGridDescPlacer;

impl EdgeGridDescPlacer {
    /// Returns each description box with its size, and the router in its rank
    /// gap.
    pub(super) fn boxes<'id>(
        rank_dir: RankDir,
        descs: &[EdgeGridDesc<'id>],
        edge_grid_router_taffy_nodes: &[EdgeGridRouterTaffyNode<'id>],
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> Vec<EdgeGridDescBox<'id>> {
        let container_ids = descs
            .iter()
            .filter_map(|desc| taffy_tree.parent(desc.taffy_node_id))
            .collect::<Vec<_>>();

        descs
            .iter()
            .filter_map(|desc| {
                let container_id = taffy_tree.parent(desc.taffy_node_id)?;
                let router_index = Self::boxes_router_index(
                    container_id,
                    edge_grid_router_taffy_nodes,
                    taffy_tree,
                );
                let area = EdgeGridNodeArea::new(rank_dir, desc.taffy_node_id, taffy_tree)?;
                let container_area = EdgeGridNodeArea::new(rank_dir, container_id, taffy_tree)?;
                let band = match router_index {
                    Some(router_index) => {
                        let router_id = edge_grid_router_taffy_nodes[router_index].taffy_node_id;
                        Self::boxes_band(rank_dir, router_id, &container_ids, taffy_tree)?
                    }
                    None => container_area.rank,
                };
                let (cross_from, rank_contact) =
                    EdgeGridRouter::point_to_axes(rank_dir, desc.start);
                let (cross_to, _) = EdgeGridRouter::point_to_axes(rank_dir, desc.end);

                Some(EdgeGridDescBox {
                    edge_id: desc.edge_id.clone(),
                    router_index,
                    turn_middle: (cross_from + cross_to) / 2.0,
                    rank_contact,
                    cross_bounds: container_area.cross,
                    cross_length: area.cross.length(),
                    rank: area.rank,
                    band,
                })
            })
            .collect()
    }

    /// Returns the rank axis coordinate of each row in a router with
    /// descriptions, parallel to `spans`, and moves the router's `desc_boxes`
    /// between the rows.
    ///
    /// Returns `None` for a router without descriptions. `spans` is reordered
    /// if needed to keep the U shaped edges' rows on their sides.
    pub(super) fn row_coordinates(
        edge_grid_size: f32,
        router_index: usize,
        area: RouterArea,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        spans: &mut [EdgeGridRowSpan],
        desc_boxes: &mut [EdgeGridDescBox<'_>],
    ) -> Option<Vec<f32>> {
        let mut box_indices = (0..desc_boxes.len())
            .filter(|&index| desc_boxes[index].router_index == Some(router_index))
            .collect::<Vec<_>>();
        let band = desc_boxes.get(*box_indices.first()?)?.band;
        let row_count = spans.len();
        let split = Self::row_coordinates_split(area, edge_grid_columns, spans);

        // Descriptions of edges from before the gap come first, and on each
        // side, the description of the edge with the later row comes first.
        box_indices.sort_by_key(|&index| {
            let desc_box = &desc_boxes[index];
            let row_index = spans.iter().position(|span| {
                edge_grid_columns[span.edge_index]
                    .as_ref()
                    .is_some_and(|columns| columns.edge_id == desc_box.edge_id.as_str())
            });
            let is_after_gap = desc_box.rank_contact > area.rank_center;
            (is_after_gap, Reverse(row_index))
        });

        // Offsets from the start of the stack.
        let mut offset = 0.0;
        let mut offset_next = |length: f32| {
            let start = offset;
            offset += length + edge_grid_size;
            start
        };
        let mut row_offsets = (0..split).map(|_| offset_next(0.0)).collect::<Vec<_>>();
        let box_offsets = box_indices
            .iter()
            .map(|&index| offset_next(desc_boxes[index].rank.length()))
            .collect::<Vec<_>>();
        row_offsets.extend((split..row_count).map(|_| offset_next(0.0)));
        let stack_length = offset - edge_grid_size;

        // Rows on one side of the descriptions stay where they are centred in
        // the router, so that the edges don't become longer.
        let is_one_side = row_count > 0 && (split == 0 || split == row_count);
        let stack_start = if is_one_side {
            let row_first = area.rank_center - (row_count - 1) as f32 / 2.0 * edge_grid_size;
            row_first - row_offsets[0]
        } else {
            (band.start + band.end - stack_length) / 2.0
        };

        box_indices
            .into_iter()
            .zip(box_offsets)
            .for_each(|(index, box_offset)| {
                let length = desc_boxes[index].rank.length();
                let start = stack_start + box_offset;
                let end = start + length;
                desc_boxes[index].rank = EdgeGridAxisRange { start, end };
            });
        let row_coordinates = row_offsets
            .into_iter()
            .map(|row_offset| stack_start + row_offset)
            .collect();

        Some(row_coordinates)
    }

    /// Returns the `(x, y)` of each box, centred on its edge's turn, and moved
    /// along the cross axis clear of the edges that pass the box.
    ///
    /// # Parameters
    ///
    /// * `clearance`: minimum pixels between a box and an edge, e.g. `5.0`.
    pub(super) fn positions<'id>(
        rank_dir: RankDir,
        clearance: f32,
        desc_boxes: Vec<EdgeGridDescBox<'id>>,
        routes: &[Option<EdgeGridRoute>],
    ) -> Map<disposition_ir_model::edge::EdgeId<'id>, AbsoluteCoordinates> {
        let route_columns = routes
            .iter()
            .flatten()
            .flat_map(|route| route.points.windows(2))
            .filter_map(|segment| {
                let (cross_from, rank_from) = EdgeGridRouter::point_to_axes(rank_dir, segment[0]);
                let (cross_to, rank_to) = EdgeGridRouter::point_to_axes(rank_dir, segment[1]);
                let is_column = (cross_from - cross_to).abs() <= COORDINATE_EPSILON;
                let start = rank_from.min(rank_to);
                let end = rank_from.max(rank_to);
                let rank = EdgeGridAxisRange { start, end };
                let route_column = RouteColumn {
                    cross: cross_from,
                    rank,
                };
                is_column.then_some(route_column)
            })
            .collect::<Vec<_>>();

        desc_boxes
            .into_iter()
            .map(|desc_box| {
                let columns_passing = route_columns
                    .iter()
                    .filter(|route_column| route_column.rank.overlaps(desc_box.rank))
                    .map(|route_column| route_column.cross)
                    .collect::<Vec<_>>();
                let cross = Self::positions_cross_start(clearance, &desc_box, &columns_passing);
                let (x, y) = EdgeGridRouter::axes_to_point(rank_dir, cross, desc_box.rank.start);
                let coordinates = AbsoluteCoordinates { x, y };
                (desc_box.edge_id, coordinates)
            })
            .collect()
    }

    /// Returns where a box starts along the cross axis.
    ///
    /// This is the position nearest the middle of the edge's turn that stays
    /// within the box's container and is clear of `columns`. The box stays on
    /// the middle of the turn when the container does not have a clear
    /// position.
    fn positions_cross_start(
        clearance: f32,
        desc_box: &EdgeGridDescBox<'_>,
        columns: &[f32],
    ) -> f32 {
        let length = desc_box.cross_length;
        let start_min = desc_box.cross_bounds.start;
        let start_max = (desc_box.cross_bounds.end - length).max(start_min);
        let ideal = (desc_box.turn_middle - length / 2.0).clamp(start_min, start_max);

        let is_clear = |start: f32| {
            columns.iter().all(|&column| {
                column <= start - clearance + COORDINATE_EPSILON
                    || column >= start + length + clearance - COORDINATE_EPSILON
            })
        };

        std::iter::once(ideal)
            .chain(columns.iter().flat_map(|&column| {
                [column - clearance - length, column + clearance]
                    .map(|start| start.clamp(start_min, start_max))
            }))
            .filter(|&start| is_clear(start))
            .min_by(|a, b| (a - ideal).abs().total_cmp(&(b - ideal).abs()))
            .unwrap_or(ideal)
    }

    /// Returns the number of rows stacked before the descriptions, reordering
    /// `spans` if a U shaped edge's row is on the wrong side of another's.
    fn row_coordinates_split(
        area: RouterArea,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        spans: &mut [EdgeGridRowSpan],
    ) -> usize {
        let side = |span: &EdgeGridRowSpan| {
            let leg = edge_grid_columns[span.edge_index]
                .as_ref()
                .map(|columns| columns.legs[span.leg_index]);
            match leg {
                Some(leg) if leg.is_u_turn && leg.rank_from < area.rank_center => {
                    EdgeGridRowSide::UTurnBeforeGap
                }
                Some(leg) if leg.is_u_turn => EdgeGridRowSide::UTurnAfterGap,
                _ => EdgeGridRowSide::Crossing,
            }
        };
        let rows_before_end = |spans: &[EdgeGridRowSpan]| {
            spans
                .iter()
                .rposition(|span| side(span) == EdgeGridRowSide::UTurnBeforeGap)
                .map_or(0, |index| index + 1)
        };
        let rows_after_start = |spans: &[EdgeGridRowSpan]| {
            spans
                .iter()
                .position(|span| side(span) == EdgeGridRowSide::UTurnAfterGap)
                .unwrap_or(spans.len())
        };

        if rows_before_end(spans) > rows_after_start(spans) {
            spans.sort_by_key(side);
        }
        match rows_before_end(spans) {
            0 => rows_after_start(spans),
            rows_before => rows_before,
        }
    }

    /// Returns the stretch along the rank axis that covers a router and the
    /// description containers on either side of the router.
    fn boxes_band(
        rank_dir: RankDir,
        router_id: taffy::NodeId,
        container_ids: &[taffy::NodeId],
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> Option<EdgeGridAxisRange> {
        let parent_id = taffy_tree.parent(router_id)?;
        let sibling_ids = taffy_tree.children(parent_id).ok()?;
        let router_position = sibling_ids.iter().position(|&id| id == router_id)?;
        let router_area = EdgeGridNodeArea::new(rank_dir, router_id, taffy_tree)?;

        let band = container_ids
            .iter()
            .filter(|container_id| {
                sibling_ids
                    .iter()
                    .position(|sibling_id| sibling_id == *container_id)
                    .is_some_and(|position| position.abs_diff(router_position) == 1)
            })
            .filter_map(|&container_id| EdgeGridNodeArea::new(rank_dir, container_id, taffy_tree))
            .fold(router_area.rank, |band, area| band.union(area.rank));

        Some(band)
    }

    /// Returns the index of the router next to a description container.
    fn boxes_router_index(
        container_id: taffy::NodeId,
        edge_grid_router_taffy_nodes: &[EdgeGridRouterTaffyNode<'_>],
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> Option<usize> {
        let parent_id = taffy_tree.parent(container_id)?;
        let sibling_ids = taffy_tree.children(parent_id).ok()?;
        let position = sibling_ids.iter().position(|&id| id == container_id)?;

        edge_grid_router_taffy_nodes.iter().position(|router| {
            sibling_ids
                .iter()
                .position(|&id| id == router.taffy_node_id)
                .is_some_and(|router_position| router_position.abs_diff(position) == 1)
        })
    }
}
