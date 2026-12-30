use std::cmp::Reverse;

use disposition_ir_model::edge::EdgeId;
use disposition_model_common::{
    edge::{ARC_RADIUS, TO_PROTRUSION_MIN_PX},
    Map, RankDir,
};
use disposition_taffy_model::{taffy::TaffyTree, TaffyNodeCtx};

use crate::AbsoluteCoordinates;

use super::{
    edge_grid_axis_range::EdgeGridAxisRange,
    edge_grid_columns::EdgeGridColumns,
    edge_grid_desc_box::EdgeGridDescBox,
    edge_grid_desc_zone::EdgeGridDescZone,
    edge_grid_detour::EdgeGridDetour,
    edge_grid_detour_count::EdgeGridDetourCount,
    edge_grid_detour_plan::EdgeGridDetourPlan,
    edge_grid_detour_request::EdgeGridDetourRequest,
    edge_grid_node_area::EdgeGridNodeArea,
    edge_grid_row_order::{EdgeGridRowOrder, EdgeGridRowSpan},
    EdgeGridDesc, EdgeGridRouteRow, EdgeGridRouter, COORDINATE_EPSILON,
};

/// Rows of each leg of each edge, indexed by edge, then by leg.
type EdgeGridLegRows = [Vec<Vec<EdgeGridRouteRow>>];

/// Pixels between a node's face and the first row, so that a path enters an
/// arrow head from the base after turning with a rounded corner.
const ROW_NODE_DISTANCE_MIN: f32 = TO_PROTRUSION_MIN_PX + ARC_RADIUS;

/// Maximum number of times the zones are moved to suit the rows that go around
/// the zones.
const PLAN_PASSES_MAX: usize = 3;

/// Positions the description boxes of U shaped edges beside their turns.
///
/// `taffy` reserves the space for the boxes beside the rank, between the router
/// of the U shaped edges and the rest of the rank gap. After layout:
///
/// 1. Each box is centred on its edge's turn along the cross axis.
/// 2. Each box and its edge's row are moved as near to the node as there is
///    room for.
/// 3. Edges between ranks that would pass through a box are routed around it.
pub(super) struct EdgeGridDescPlacer;

impl EdgeGridDescPlacer {
    /// Returns each description box centred on its edge's turn.
    pub(super) fn boxes<'id>(
        rank_dir: RankDir,
        descs: &[EdgeGridDesc<'id>],
        edge_grid_columns: &[Option<EdgeGridColumns>],
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> Vec<EdgeGridDescBox<'id>> {
        descs
            .iter()
            .filter_map(|desc| {
                let container_id = taffy_tree.parent(desc.taffy_node_id)?;
                let area = EdgeGridNodeArea::new(rank_dir, desc.taffy_node_id, taffy_tree)?;
                let container_area = EdgeGridNodeArea::new(rank_dir, container_id, taffy_tree)?;

                // A U shaped edge's turn may have moved apart from another
                // edge's, so its columns take precedence over its contacts.
                let (cross_from, _) = EdgeGridRouter::point_to_axes(rank_dir, desc.start);
                let (cross_to, _) = EdgeGridRouter::point_to_axes(rank_dir, desc.end);
                let columns = edge_grid_columns
                    .iter()
                    .flatten()
                    .find(|columns| columns.edge_id == desc.edge_id.as_str());
                let (cross_from, cross_to) = match columns.map(|columns| &columns.columns[..]) {
                    Some([first, .., last]) => (*first, *last),
                    _ => (cross_from, cross_to),
                };
                let router_index = columns.and_then(|columns| columns.legs[0].router_index);

                let length = area.cross.length();
                let start_min = container_area.cross.start;
                let start_max = (container_area.cross.end - length).max(start_min);
                let turn_middle = (cross_from + cross_to) / 2.0;
                let start = (turn_middle - length / 2.0).clamp(start_min, start_max);
                let end = start + length;
                let cross = EdgeGridAxisRange { start, end };

                Some(EdgeGridDescBox {
                    edge_id: desc.edge_id.clone(),
                    container_id,
                    router_index,
                    cross,
                    rank: area.rank,
                    rank_face: desc.rank_face,
                })
            })
            .collect()
    }

    /// Moves each zone and its U shaped edges' rows next to the edges' nodes,
    /// and adds rows to edges between ranks that would pass through a box.
    pub(super) fn rows_place(
        edge_grid_size: f32,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        obstacles: &[EdgeGridNodeArea],
        rows: &mut EdgeGridLegRows,
        desc_boxes: &mut [EdgeGridDescBox<'_>],
    ) {
        let zones = Self::zones(desc_boxes);
        if zones.is_empty() {
            return;
        }
        let zone_crosses = zones
            .iter()
            .map(|zone| {
                zone.box_indices
                    .iter()
                    .map(|&box_index| desc_boxes[box_index].cross)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let columns_taken = edge_grid_columns
            .iter()
            .flatten()
            .flat_map(|columns| columns.columns.iter().copied())
            .collect();
        let detour = EdgeGridDetour::new(edge_grid_size, columns_taken);

        // The number of rows that go around a zone limits how near the zone can
        // be to the nodes, and moving a zone may change that number. The zones
        // are moved again until the numbers of rows stop changing.
        let mut zones_moved = zones.clone();
        let mut plan = Self::detour_plan(
            edge_grid_columns,
            rows.to_vec(),
            &zones_moved,
            &zone_crosses,
            detour.clone(),
        );
        for _ in 0..PLAN_PASSES_MAX {
            let detour_counts = plan.detour_counts();
            zones_moved = zones
                .iter()
                .zip(&detour_counts)
                .map(|(zone, &detour_count)| {
                    Self::zone_near_node(
                        edge_grid_size,
                        zone.clone(),
                        detour_count,
                        edge_grid_columns,
                        obstacles,
                        rows,
                        desc_boxes,
                    )
                })
                .collect();
            plan = Self::detour_plan(
                edge_grid_columns,
                rows.to_vec(),
                &zones_moved,
                &zone_crosses,
                detour.clone(),
            );
            if plan.detour_counts() == detour_counts {
                break;
            }
        }
        let zones = zones_moved;
        let EdgeGridDetourPlan {
            rows: rows_planned,
            spans_before,
            spans_after,
        } = plan;
        rows.clone_from_slice(&rows_planned);
        zones
            .iter()
            .zip(spans_before.into_iter().zip(spans_after))
            .for_each(|(zone, (before, after))| {
                let detour_count = EdgeGridDetourCount {
                    before: before.len(),
                    after: after.len(),
                };
                Self::detour_rows_push(
                    edge_grid_size,
                    zone,
                    before,
                    after,
                    edge_grid_columns,
                    rows,
                );
                Self::zone_place(
                    edge_grid_size,
                    zone,
                    detour_count,
                    edge_grid_columns,
                    rows,
                    desc_boxes,
                );
            });
    }

    /// Returns the changes that route edges between ranks around the zones.
    fn detour_plan(
        edge_grid_columns: &[Option<EdgeGridColumns>],
        mut rows: Vec<Vec<Vec<EdgeGridRouteRow>>>,
        zones: &[EdgeGridDescZone],
        zone_crosses: &[Vec<EdgeGridAxisRange>],
        mut detour: EdgeGridDetour,
    ) -> EdgeGridDetourPlan {
        let mut spans_before = vec![Vec::new(); zones.len()];
        let mut spans_after = vec![Vec::new(); zones.len()];
        let requests = Self::detour_requests(
            edge_grid_columns,
            &mut rows,
            zones,
            zone_crosses,
            &detour,
            &mut spans_before,
            &mut spans_after,
        );
        let columns_around = detour.columns_take(&requests, zone_crosses);
        requests
            .into_iter()
            .zip(columns_around)
            .filter_map(|(request, column_around)| Some((request, column_around?)))
            .for_each(|(request, column_around)| {
                Self::detour_apply(
                    &request,
                    column_around,
                    zones,
                    &mut rows,
                    &mut spans_before,
                    &mut spans_after,
                );
            });

        EdgeGridDetourPlan {
            rows,
            spans_before,
            spans_after,
        }
    }

    /// Returns the zone moved as near to its U shaped edges' nodes as there is
    /// room for.
    ///
    /// There is room up to the first node or description that the zone or its
    /// rows would be drawn over. The first row also stays beyond every node in
    /// the rank of the described edges, by enough for an arrow head, so that
    /// other edges can turn past those nodes. Curved edges are obstacles, so a
    /// zone stays beyond the curves between it and the nodes.
    ///
    /// # Parameters
    ///
    /// * `detour_count`: number of rows between the zone and the U shaped
    ///   edges' rows.
    fn zone_near_node(
        edge_grid_size: f32,
        mut zone: EdgeGridDescZone,
        detour_count: EdgeGridDetourCount,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        obstacles: &[EdgeGridNodeArea],
        rows: &EdgeGridLegRows,
        desc_boxes: &[EdgeGridDescBox<'_>],
    ) -> EdgeGridDescZone {
        let u_turns = Self::zone_u_turns(&zone, edge_grid_columns, rows, desc_boxes);
        let columns = u_turns
            .iter()
            .filter_map(|&edge_index| edge_grid_columns[edge_index].as_ref())
            .collect::<Vec<_>>();
        // Coordinates that the first row has to be beyond.
        let rank_faces = zone
            .box_indices
            .iter()
            .map(|&box_index| desc_boxes[box_index].rank_face)
            .chain(
                columns
                    .iter()
                    .flat_map(|columns| [columns.rank_start, columns.rank_end]),
            )
            .collect::<Vec<_>>();
        let is_node_low = rank_faces
            .iter()
            .any(|&rank_face| rank_face < zone.rank_middle());

        // Stretch of the zone and its rows along the cross axis.
        let cross = columns
            .iter()
            .flat_map(|columns| columns.columns.iter())
            .map(|&column| {
                let (start, end) = (column, column);
                EdgeGridAxisRange { start, end }
            })
            .chain(
                zone.box_indices
                    .iter()
                    .map(|&box_index| desc_boxes[box_index].cross),
            )
            .reduce(EdgeGridAxisRange::union)
            .unwrap_or(desc_boxes[zone.box_indices[0]].cross);
        // `1.0` when the nodes are at smaller rank axis coordinates.
        let direction = if is_node_low { 1.0 } else { -1.0 };
        let zone_near_side = if is_node_low {
            zone.rank.start
        } else {
            zone.rank.end
        };

        // Position of the first row when it is as near to the nodes as there is
        // room for.
        let limit_nodes = rank_faces
            .iter()
            .map(|&rank_face| rank_face * direction + ROW_NODE_DISTANCE_MIN);
        let limit_obstacles = obstacles
            .iter()
            .filter(|obstacle| obstacle.cross.start < cross.end && obstacle.cross.end > cross.start)
            .map(|obstacle| {
                if is_node_low {
                    obstacle.rank.end
                } else {
                    -obstacle.rank.start
                }
            })
            .filter(|&far_side| far_side <= zone_near_side * direction)
            .map(|far_side| far_side + edge_grid_size);
        let Some(row_first_min) = limit_nodes.chain(limit_obstacles).reduce(f32::max) else {
            return zone;
        };

        let count_detour = if is_node_low {
            detour_count.before
        } else {
            detour_count.after
        };
        let rows_length = (count_detour + columns.len()) as f32 * edge_grid_size;
        let shift = zone_near_side * direction - (row_first_min + rows_length);
        if shift > 0.0 {
            zone.rank.start -= shift * direction;
            zone.rank.end -= shift * direction;
        }

        zone
    }

    /// Returns the edges with a U turn in the zone's routers, ordered by the
    /// rank axis coordinate of their rows.
    fn zone_u_turns(
        zone: &EdgeGridDescZone,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        rows: &EdgeGridLegRows,
        desc_boxes: &[EdgeGridDescBox<'_>],
    ) -> Vec<usize> {
        let router_indices = zone
            .box_indices
            .iter()
            .filter_map(|&box_index| desc_boxes[box_index].router_index)
            .collect::<Vec<_>>();
        let mut u_turns = edge_grid_columns
            .iter()
            .enumerate()
            .filter_map(|(edge_index, columns)| {
                let columns = columns.as_ref()?;
                let leg = columns.legs.first().filter(|leg| leg.is_u_turn)?;
                let router_index = leg.router_index?;
                let row = rows[edge_index][0].first()?;
                router_indices
                    .contains(&router_index)
                    .then_some((edge_index, row.row_coordinate))
            })
            .collect::<Vec<_>>();
        u_turns.sort_by(|(_, a), (_, b)| a.total_cmp(b));

        u_turns
            .into_iter()
            .map(|(edge_index, _)| edge_index)
            .collect()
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

    /// Returns the boxes grouped by the container they are stacked in.
    pub(super) fn zones(desc_boxes: &[EdgeGridDescBox<'_>]) -> Vec<EdgeGridDescZone> {
        let mut container_id_to_zone = Map::<taffy::NodeId, EdgeGridDescZone>::new();
        desc_boxes
            .iter()
            .enumerate()
            .for_each(|(box_index, desc_box)| {
                let zone = container_id_to_zone
                    .entry(desc_box.container_id)
                    .or_insert_with(|| EdgeGridDescZone {
                        box_indices: Vec::new(),
                        rank: desc_box.rank,
                    });
                zone.box_indices.push(box_index);
                zone.rank = zone.rank.union(desc_box.rank);
            });

        let mut zones = container_id_to_zone.into_values().collect::<Vec<_>>();
        zones.sort_by(|a, b| a.rank.start.total_cmp(&b.rank.start));
        zones
    }

    /// Returns a request for each leg between ranks that needs a column past
    /// the boxes.
    ///
    /// A leg that is clear after moving its turn before or after the boxes has
    /// its turn moved, instead of a request.
    #[allow(clippy::too_many_arguments)]
    fn detour_requests(
        edge_grid_columns: &[Option<EdgeGridColumns>],
        rows: &mut EdgeGridLegRows,
        zones: &[EdgeGridDescZone],
        zone_crosses: &[Vec<EdgeGridAxisRange>],
        detour: &EdgeGridDetour,
        spans_before: &mut [Vec<EdgeGridRowSpan>],
        spans_after: &mut [Vec<EdgeGridRowSpan>],
    ) -> Vec<EdgeGridDetourRequest> {
        let mut requests = Vec::new();
        edge_grid_columns
            .iter()
            .enumerate()
            .filter_map(|(edge_index, columns)| {
                columns.as_ref().map(|columns| (edge_index, columns))
            })
            .for_each(|(edge_index, columns)| {
                columns
                    .legs
                    .iter()
                    .enumerate()
                    .filter(|(_, leg)| !leg.is_u_turn)
                    .for_each(|(leg_index, leg)| {
                        let rank_low = leg.rank_from.min(leg.rank_to);
                        let rank_high = leg.rank_from.max(leg.rank_to);
                        let zone_indices = (0..zones.len())
                            .filter(|&index| {
                                let rank_middle = zones[index].rank_middle();
                                rank_middle > rank_low && rank_middle < rank_high
                            })
                            .collect::<Vec<_>>();
                        if zone_indices.is_empty() {
                            return;
                        }
                        let (column_low, column_high) = if leg.rank_from < leg.rank_to {
                            (columns.columns[leg_index], columns.columns[leg_index + 1])
                        } else {
                            (columns.columns[leg_index + 1], columns.columns[leg_index])
                        };
                        let is_blocked = |index: usize, column: f32| {
                            !detour.is_clear(column, &zone_crosses[index])
                        };
                        let request = |zone_index_before, zone_index_after| EdgeGridDetourRequest {
                            edge_index,
                            leg_index,
                            leg: *leg,
                            column_low,
                            column_high,
                            zone_indices: zone_indices.clone(),
                            zone_index_before,
                            zone_index_after,
                        };

                        if !columns.leg_turns(leg_index) {
                            let mut zones_blocked = zone_indices
                                .iter()
                                .copied()
                                .filter(|&index| is_blocked(index, column_low));
                            if let Some(zone_first) = zones_blocked.next() {
                                let zone_last = zones_blocked.next_back().unwrap_or(zone_first);
                                requests.push(request(Some(zone_first), Some(zone_last)));
                            }
                            return;
                        }

                        Self::detour_requests_turn_row(
                            columns,
                            leg_index,
                            &mut rows[edge_index][leg_index],
                        );
                        let rank_turn = rows[edge_index][leg_index][0].row_coordinate;
                        let (zones_low, zones_high): (Vec<usize>, Vec<usize>) = zone_indices
                            .iter()
                            .partition(|&&index| zones[index].rank_middle() < rank_turn);
                        let zone_low = zones_low
                            .iter()
                            .copied()
                            .find(|&index| is_blocked(index, column_low));
                        let zone_high = zones_high
                            .iter()
                            .copied()
                            .rfind(|&index| is_blocked(index, column_high));
                        let turn_span = |rank_center: f32| {
                            let (column_from, column_to) =
                                (columns.columns[leg_index], columns.columns[leg_index + 1]);
                            EdgeGridRowSpan::new(
                                edge_index,
                                leg_index,
                                leg,
                                column_from,
                                column_to,
                                rank_center,
                            )
                        };

                        // A turn within a zone's stretch of the rank axis may
                        // run through a box, so it is moved before or after the
                        // zone.
                        let zone_turned_in = zone_indices.iter().copied().find(|&index| {
                            Self::is_turn_in_zone(
                                &zones[index],
                                &zone_crosses[index],
                                rank_turn,
                                (column_low, column_high),
                            )
                        });
                        if let Some(zone_index) = zone_turned_in {
                            rows[edge_index][leg_index].clear();
                            let span = turn_span(zones[zone_index].rank_middle());
                            if !is_blocked(zone_index, column_high) {
                                spans_before[zone_index].push(span);
                            } else if !is_blocked(zone_index, column_low) {
                                spans_after[zone_index].push(span);
                            } else {
                                requests.push(request(Some(zone_index), Some(zone_index)));
                            }
                            return;
                        }

                        match (zone_low, zone_high) {
                            (None, None) => {}
                            (Some(zone_low), None)
                                if !zones_low
                                    .iter()
                                    .any(|&index| is_blocked(index, column_high)) =>
                            {
                                rows[edge_index][leg_index].clear();
                                let span = turn_span(zones[zone_low].rank_middle());
                                spans_before[zone_low].push(span);
                            }
                            (None, Some(zone_high))
                                if !zones_high
                                    .iter()
                                    .any(|&index| is_blocked(index, column_low)) =>
                            {
                                rows[edge_index][leg_index].clear();
                                let span = turn_span(zones[zone_high].rank_middle());
                                spans_after[zone_high].push(span);
                            }
                            (zone_low, zone_high) => requests.push(request(zone_low, zone_high)),
                        }
                    });
            });

        requests
    }

    /// Adds a row to a leg that turns without a router, so that the row can be
    /// moved.
    ///
    /// A leg without a router turns half way along.
    fn detour_requests_turn_row(
        columns: &EdgeGridColumns,
        leg_index: usize,
        leg_rows: &mut Vec<EdgeGridRouteRow>,
    ) {
        if !leg_rows.is_empty() {
            return;
        }
        let leg = columns.legs[leg_index];
        let route_row = EdgeGridRouteRow {
            router_index: 0,
            row_index: 0,
            row_coordinate: (leg.rank_from + leg.rank_to) / 2.0,
            column_from: columns.columns[leg_index],
            column_to: columns.columns[leg_index + 1],
        };
        leg_rows.push(route_row);
    }

    /// Returns whether a turn from one column to another at `rank_turn` runs
    /// through a zone's box.
    fn is_turn_in_zone(
        zone: &EdgeGridDescZone,
        crosses: &[EdgeGridAxisRange],
        rank_turn: f32,
        (column_low, column_high): (f32, f32),
    ) -> bool {
        let start = column_low.min(column_high);
        let end = column_low.max(column_high);

        rank_turn > zone.rank.start
            && rank_turn < zone.rank.end
            && crosses
                .iter()
                .any(|cross| start < cross.end && end > cross.start)
    }

    /// Moves a leg's turn onto the column past the boxes, and adds the rows
    /// that step onto and off that column.
    fn detour_apply(
        request: &EdgeGridDetourRequest,
        column_around: f32,
        zones: &[EdgeGridDescZone],
        rows: &mut EdgeGridLegRows,
        spans_before: &mut [Vec<EdgeGridRowSpan>],
        spans_after: &mut [Vec<EdgeGridRowSpan>],
    ) {
        let EdgeGridDetourRequest {
            edge_index,
            leg_index,
            leg,
            column_low,
            column_high,
            zone_indices: _,
            zone_index_before,
            zone_index_after,
        } = request;
        let ascending = leg.rank_from < leg.rank_to;
        let in_travel_order = |low: f32, high: f32| {
            if ascending {
                (low, high)
            } else {
                (high, low)
            }
        };
        let step_span = |low: f32, high: f32, zone: &EdgeGridDescZone| {
            let (column_from, column_to) = in_travel_order(low, high);
            EdgeGridRowSpan::new(
                *edge_index,
                *leg_index,
                leg,
                column_from,
                column_to,
                zone.rank_middle(),
            )
        };
        if let Some(zone_index) = *zone_index_before {
            let span = step_span(*column_low, column_around, &zones[zone_index]);
            spans_before[zone_index].push(span);
        }
        if let Some(zone_index) = *zone_index_after {
            let span = step_span(column_around, *column_high, &zones[zone_index]);
            spans_after[zone_index].push(span);
        }

        // The row that the leg already turns on starts or ends on the new
        // column.
        rows[*edge_index][*leg_index].iter_mut().for_each(|row| {
            let (mut low, mut high) = in_travel_order(row.column_from, row.column_to);
            if zone_index_before.is_some() {
                low = column_around;
            }
            if zone_index_after.is_some() {
                high = column_around;
            }
            (row.column_from, row.column_to) = in_travel_order(low, high);
        });
        rows[*edge_index][*leg_index]
            .retain(|row| (row.column_from - row.column_to).abs() > COORDINATE_EPSILON);
    }

    /// Adds the rows of the edges that go around one zone.
    fn detour_rows_push(
        edge_grid_size: f32,
        zone: &EdgeGridDescZone,
        spans_before: Vec<EdgeGridRowSpan>,
        spans_after: Vec<EdgeGridRowSpan>,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        rows: &mut EdgeGridLegRows,
    ) {
        let count_before = spans_before.len();
        let rows_before = EdgeGridRowOrder::order(edge_grid_size, spans_before)
            .into_iter()
            .enumerate()
            .map(|(index, span)| {
                let offset = (count_before - index) as f32 * edge_grid_size;
                (span, zone.rank.start - offset)
            });
        let rows_after = EdgeGridRowOrder::order(edge_grid_size, spans_after)
            .into_iter()
            .enumerate()
            .map(|(index, span)| {
                let offset = (index + 1) as f32 * edge_grid_size;
                (span, zone.rank.end + offset)
            });
        rows_before.chain(rows_after).enumerate().for_each(
            |(row_index, (span, row_coordinate))| {
                // Every leg that goes around boxes is in a router.
                let router_index = edge_grid_columns[span.edge_index]
                    .as_ref()
                    .and_then(|columns| columns.legs[span.leg_index].router_index)
                    .unwrap_or_default();
                let route_row = EdgeGridRouteRow {
                    router_index,
                    row_index,
                    row_coordinate,
                    column_from: span.column_from,
                    column_to: span.column_to,
                };
                rows[span.edge_index][span.leg_index].push(route_row);
            },
        );
    }

    /// Moves the rows of a zone's U shaped edges against the zone, and orders
    /// the zone's boxes so that each box is near its edge's row.
    ///
    /// # Parameters
    ///
    /// * `detour_count`: number of rows between the zone and the U shaped
    ///   edges' rows.
    fn zone_place(
        edge_grid_size: f32,
        zone: &EdgeGridDescZone,
        detour_count: EdgeGridDetourCount,
        edge_grid_columns: &[Option<EdgeGridColumns>],
        rows: &mut EdgeGridLegRows,
        desc_boxes: &mut [EdgeGridDescBox<'_>],
    ) {
        let u_turns = Self::zone_u_turns(zone, edge_grid_columns, rows, desc_boxes);

        let row_count = u_turns.len();
        u_turns
            .iter()
            .enumerate()
            .for_each(|(row_index, &edge_index)| {
                let is_node_low = edge_grid_columns[edge_index]
                    .as_ref()
                    .is_some_and(|columns| columns.rank_start < zone.rank_middle());
                let row_coordinate = if is_node_low {
                    let offset = detour_count.before + row_count - row_index;
                    zone.rank.start - offset as f32 * edge_grid_size
                } else {
                    let offset = detour_count.after + row_index + 1;
                    zone.rank.end + offset as f32 * edge_grid_size
                };
                rows[edge_index][0]
                    .iter_mut()
                    .for_each(|row| row.row_coordinate = row_coordinate);
            });

        // The box of the edge whose row is furthest from the node is nearest
        // that row.
        let row_index_of = |desc_box: &EdgeGridDescBox<'_>| {
            u_turns.iter().position(|&edge_index| {
                edge_grid_columns[edge_index]
                    .as_ref()
                    .is_some_and(|columns| columns.edge_id == desc_box.edge_id.as_str())
            })
        };
        let mut box_indices = zone.box_indices.clone();
        box_indices.sort_by_key(|&box_index| Reverse(row_index_of(&desc_boxes[box_index])));

        let length_boxes: f32 = box_indices
            .iter()
            .map(|&box_index| desc_boxes[box_index].rank.length())
            .sum();
        let spacing_count = box_indices.len().saturating_sub(1).max(1);
        let spacing = (zone.rank.length() - length_boxes) / spacing_count as f32;
        let mut start = zone.rank.start;
        box_indices.into_iter().for_each(|box_index| {
            let end = start + desc_boxes[box_index].rank.length();
            desc_boxes[box_index].rank = EdgeGridAxisRange { start, end };
            start = end + spacing;
        });
    }
}
