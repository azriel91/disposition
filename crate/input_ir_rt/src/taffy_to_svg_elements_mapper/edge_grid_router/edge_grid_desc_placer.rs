use std::cmp::Reverse;

use disposition_ir_model::edge::EdgeId;
use disposition_model_common::{Map, RankDir};
use disposition_taffy_model::{taffy::TaffyTree, EdgeGridRouterTaffyNode, TaffyNodeCtx};

use crate::AbsoluteCoordinates;

use super::{
    edge_grid_axis_range::EdgeGridAxisRange,
    edge_grid_columns::{EdgeGridColumns, EdgeGridLeg},
    edge_grid_desc_box::EdgeGridDescBox,
    edge_grid_detour::EdgeGridDetour,
    edge_grid_detour_request::EdgeGridDetourRequest,
    edge_grid_node_area::EdgeGridNodeArea,
    edge_grid_row_order::{EdgeGridRowOrder, EdgeGridRowSpan},
    edge_grid_row_placed::EdgeGridRowPlaced,
    EdgeGridDesc, EdgeGridRouter, RouterArea,
};

/// Positions the description boxes of U shaped edges beside their turns.
///
/// In a rank gap with descriptions, the description boxes are stacked between
/// two groups of rows along the rank axis:
///
/// 1. Rows before the boxes, including those of U shaped edges from the rank
///    before the gap.
/// 2. Description boxes.
/// 3. Rows after the boxes, including those of U shaped edges from the rank
///    after the gap.
///
/// Edges that would pass through a box are routed around the box.
pub(super) struct EdgeGridDescPlacer;

impl EdgeGridDescPlacer {
    /// Returns each description box centred on its edge's turn, and the router
    /// in the box's rank gap.
    pub(super) fn boxes<'id>(
        rank_dir: RankDir,
        descs: &[EdgeGridDesc<'id>],
        edge_grid_columns: &[Option<EdgeGridColumns>],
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

                // A U shaped edge's turn may have moved apart from another
                // edge's, so its columns take precedence over its contacts.
                let (cross_from, rank_contact) =
                    EdgeGridRouter::point_to_axes(rank_dir, desc.start);
                let (cross_to, _) = EdgeGridRouter::point_to_axes(rank_dir, desc.end);
                let columns = edge_grid_columns
                    .iter()
                    .flatten()
                    .find(|columns| columns.edge_id == desc.edge_id.as_str());
                let (cross_from, cross_to) = match columns.map(|columns| &columns.columns[..]) {
                    Some([first, .., last]) => (*first, *last),
                    _ => (cross_from, cross_to),
                };

                let length = area.cross.length();
                let start_min = container_area.cross.start;
                let start_max = (container_area.cross.end - length).max(start_min);
                let turn_middle = (cross_from + cross_to) / 2.0;
                let start = (turn_middle - length / 2.0).clamp(start_min, start_max);
                let end = start + length;
                let cross = EdgeGridAxisRange { start, end };

                Some(EdgeGridDescBox {
                    edge_id: desc.edge_id.clone(),
                    router_index,
                    rank_contact,
                    cross,
                    rank: area.rank,
                    band,
                })
            })
            .collect()
    }

    /// Returns the rows of a router with descriptions, and moves the router's
    /// `desc_boxes` between the rows.
    ///
    /// Returns `None` for a router without descriptions.
    ///
    /// # Parameters
    ///
    /// * `spans`: rows of the edges that turn in the router, in the order that
    ///   crosses the fewest edges.
    pub(super) fn rows_stack(
        edge_grid_size: f32,
        router_index: usize,
        router_areas: &[Option<RouterArea>],
        edge_grid_columns: &[Option<EdgeGridColumns>],
        spans: &[EdgeGridRowSpan],
        desc_boxes: &mut [EdgeGridDescBox<'_>],
    ) -> Option<Vec<EdgeGridRowPlaced>> {
        let area = router_areas[router_index]?;
        let mut box_indices = (0..desc_boxes.len())
            .filter(|&index| desc_boxes[index].router_index == Some(router_index))
            .collect::<Vec<_>>();
        let band = desc_boxes.get(*box_indices.first()?)?.band;

        let columns_taken = edge_grid_columns
            .iter()
            .flatten()
            .flat_map(|columns| columns.columns.iter().copied())
            .collect();
        let box_crosses = box_indices.iter().map(|&index| desc_boxes[index].cross);
        let detour = EdgeGridDetour::new(edge_grid_size, box_crosses, columns_taken);
        let (spans_before, spans_after) = Self::rows_stack_sides(
            edge_grid_size,
            router_index,
            router_areas,
            edge_grid_columns,
            spans,
            detour,
        );
        let split = spans_before.len();
        let spans = spans_before
            .into_iter()
            .chain(spans_after)
            .collect::<Vec<_>>();
        let row_count = spans.len();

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
        let rows_placed = spans
            .into_iter()
            .zip(row_offsets)
            .map(|(span, row_offset)| EdgeGridRowPlaced {
                span,
                row_coordinate: stack_start + row_offset,
            })
            .collect();

        Some(rows_placed)
    }

    /// Returns the `(x, y)` of each box.
    pub(super) fn positions<'id>(
        rank_dir: RankDir,
        desc_boxes: Vec<EdgeGridDescBox<'id>>,
    ) -> Map<EdgeId<'id>, AbsoluteCoordinates> {
        desc_boxes
            .into_iter()
            .map(|desc_box| {
                let (x, y) = EdgeGridRouter::axes_to_point(
                    rank_dir,
                    desc_box.cross.start,
                    desc_box.rank.start,
                );
                let coordinates = AbsoluteCoordinates { x, y };
                (desc_box.edge_id, coordinates)
            })
            .collect()
    }

    /// Returns the rows stacked before the descriptions, and the rows stacked
    /// after them.
    ///
    /// A U shaped edge turns on the side that the edge comes from. An edge
    /// between ranks turns on the side where the column passing the boxes is
    /// clear of the boxes, and when neither column is clear, or the edge does
    /// not turn in the gap, the edge gets a row on each side to go around them.
    fn rows_stack_sides(
        edge_grid_size: f32,
        router_index: usize,
        router_areas: &[Option<RouterArea>],
        edge_grid_columns: &[Option<EdgeGridColumns>],
        spans: &[EdgeGridRowSpan],
        mut detour: EdgeGridDetour,
    ) -> (Vec<EdgeGridRowSpan>, Vec<EdgeGridRowSpan>) {
        let Some(area) = router_areas[router_index] else {
            return (spans.to_vec(), Vec::new());
        };
        let split = Self::rows_stack_split(area, edge_grid_columns, spans);
        let mut spans_before = Vec::new();
        let mut spans_after = Vec::new();
        let mut is_changed = false;
        let mut requests = Vec::new();
        // Legs that turn in the router.
        let mut legs_turning = Vec::new();

        // Edges that turn in the router keep their order where possible.
        spans.iter().enumerate().for_each(|(span_index, span)| {
            let leg = Self::leg(edge_grid_columns, span.edge_index, span.leg_index);
            let is_before_default = span_index < split;
            let is_before = match leg {
                Some(leg) if leg.is_u_turn => leg.rank_from < area.rank_center,
                Some(leg) => {
                    legs_turning.push((span.edge_index, span.leg_index));
                    let (column_low, column_high) = if leg.rank_from < leg.rank_to {
                        (span.column_from, span.column_to)
                    } else {
                        (span.column_to, span.column_from)
                    };
                    // A row before the boxes leaves the high column passing
                    // them, and a row after the boxes leaves the low column.
                    let is_clear_before = detour.is_clear(column_high);
                    let is_clear_after = detour.is_clear(column_low);
                    if !is_clear_before && !is_clear_after {
                        let request = EdgeGridDetourRequest {
                            edge_index: span.edge_index,
                            leg_index: span.leg_index,
                            leg,
                            column_low,
                            column_high,
                        };
                        requests.push(request);
                        return;
                    }
                    let is_before = if is_before_default {
                        is_clear_before
                    } else {
                        !is_clear_after
                    };
                    is_changed |= is_before != is_before_default;
                    is_before
                }
                None => is_before_default,
            };
            if is_before {
                spans_before.push(span.clone());
            } else {
                spans_after.push(span.clone());
            }
        });

        let requests_passing = Self::rows_stack_sides_passing(
            area,
            router_areas,
            edge_grid_columns,
            &legs_turning,
            &detour,
        );
        requests.extend(requests_passing);

        let columns_around = detour.columns_take(&requests);
        requests
            .into_iter()
            .zip(columns_around)
            .for_each(|(request, column_around)| {
                // Without a clear column, a turning edge keeps its row.
                let Some(column_around) = column_around else {
                    let span_turning = spans.iter().find(|span| {
                        span.edge_index == request.edge_index && span.leg_index == request.leg_index
                    });
                    spans_before.extend(span_turning.cloned());
                    return;
                };
                is_changed = true;
                let [span_before, span_after] =
                    Self::detour_spans(request, column_around, area.rank_center);
                spans_before.push(span_before);
                spans_after.push(span_after);
            });

        if is_changed {
            spans_before = EdgeGridRowOrder::order(edge_grid_size, spans_before);
            spans_after = EdgeGridRowOrder::order(edge_grid_size, spans_after);
        }

        (spans_before, spans_after)
    }

    /// Returns a detour for each edge that passes through a box without turning
    /// in the router.
    fn rows_stack_sides_passing(
        area: RouterArea,
        router_areas: &[Option<RouterArea>],
        edge_grid_columns: &[Option<EdgeGridColumns>],
        legs_turning: &[(usize, usize)],
        detour: &EdgeGridDetour,
    ) -> Vec<EdgeGridDetourRequest> {
        edge_grid_columns
            .iter()
            .enumerate()
            .filter_map(|(edge_index, columns)| {
                columns.as_ref().map(|columns| (edge_index, columns))
            })
            .flat_map(|(edge_index, columns)| {
                columns
                    .legs
                    .iter()
                    .enumerate()
                    .filter_map(move |(leg_index, leg)| {
                        let rank_low = leg.rank_from.min(leg.rank_to);
                        let rank_high = leg.rank_from.max(leg.rank_to);
                        let is_passing = !leg.is_u_turn
                            && rank_low < area.rank_center
                            && rank_high > area.rank_center
                            && !legs_turning.contains(&(edge_index, leg_index));
                        if !is_passing {
                            return None;
                        }

                        // The column that the leg is on within this gap.
                        let column = if columns.leg_turns(leg_index) {
                            let turn_area =
                                leg.router_index.and_then(|index| router_areas[index])?;
                            let turns_after_gap = turn_area.rank_center > area.rank_center;
                            let ascending = leg.rank_from < leg.rank_to;
                            if turns_after_gap == ascending {
                                columns.columns[leg_index]
                            } else {
                                columns.columns[leg_index + 1]
                            }
                        } else {
                            columns.columns[leg_index]
                        };
                        let request = EdgeGridDetourRequest {
                            edge_index,
                            leg_index,
                            leg: *leg,
                            column_low: column,
                            column_high: column,
                        };
                        (!detour.is_clear(column)).then_some(request)
                    })
            })
            .collect()
    }

    /// Returns the rows before and after the boxes for an edge that goes around
    /// them on `column_around`.
    fn detour_spans(
        request: EdgeGridDetourRequest,
        column_around: f32,
        rank_center: f32,
    ) -> [EdgeGridRowSpan; 2] {
        let EdgeGridDetourRequest {
            edge_index,
            leg_index,
            leg,
            column_low,
            column_high,
        } = request;
        let ascending = leg.rank_from < leg.rank_to;

        [(column_low, column_around), (column_around, column_high)].map(|(low, high)| {
            let (column_from, column_to) = if ascending { (low, high) } else { (high, low) };
            EdgeGridRowSpan::new(
                edge_index,
                leg_index,
                &leg,
                column_from,
                column_to,
                rank_center,
            )
        })
    }

    /// Returns a leg of an edge.
    fn leg(
        edge_grid_columns: &[Option<EdgeGridColumns>],
        edge_index: usize,
        leg_index: usize,
    ) -> Option<EdgeGridLeg> {
        edge_grid_columns[edge_index]
            .as_ref()
            .map(|columns| columns.legs[leg_index])
    }

    /// Returns the number of rows in `spans` that are stacked before the
    /// descriptions, when every column is clear of them.
    fn rows_stack_split(
        area: RouterArea,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        spans: &[EdgeGridRowSpan],
    ) -> usize {
        let u_turn_is_before = |span: &EdgeGridRowSpan| {
            Self::leg(edge_grid_columns, span.edge_index, span.leg_index)
                .filter(|leg| leg.is_u_turn)
                .map(|leg| leg.rank_from < area.rank_center)
        };
        let rows_before_end = spans
            .iter()
            .rposition(|span| u_turn_is_before(span) == Some(true))
            .map(|index| index + 1);

        rows_before_end.unwrap_or_else(|| {
            spans
                .iter()
                .position(|span| u_turn_is_before(span) == Some(false))
                .unwrap_or(spans.len())
        })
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
