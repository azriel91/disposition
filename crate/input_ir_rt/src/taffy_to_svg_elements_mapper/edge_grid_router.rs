use disposition_ir_model::{edge::EdgeId, node::NodeFace};
use disposition_model_common::{Map, RankDir};
use disposition_taffy_model::{taffy::TaffyTree, EdgeGridRouterTaffyNode, TaffyNodeCtx};

use crate::{
    taffy_to_svg_elements_mapper::edge_path_builder_pass_1::SpacerCoordinates, AbsoluteCoordinates,
    TaffyNodeAbsoluteCoordinatesCalculator,
};

pub(super) use self::edge_grid_desc::EdgeGridDesc;

use self::{
    edge_grid_columns::{EdgeGridColumns, EdgeGridLeg},
    edge_grid_desc_box::EdgeGridDescBox,
    edge_grid_desc_placer::EdgeGridDescPlacer,
    edge_grid_row_order::{EdgeGridRowOrder, EdgeGridRowSpan},
    edge_grid_row_placed::EdgeGridRowPlaced,
};

mod edge_grid_axis_range;
mod edge_grid_columns;
mod edge_grid_desc;
mod edge_grid_desc_box;
mod edge_grid_desc_placer;
mod edge_grid_detour;
mod edge_grid_detour_request;
mod edge_grid_node_area;
mod edge_grid_row_order;
mod edge_grid_row_placed;

/// Differences in coordinates smaller than this are treated as equal.
const COORDINATE_EPSILON: f32 = 0.5;

/// Routes orthogonal edges along the rows and columns of the edge grids between
/// node ranks.
///
/// Positions are calculated on two axes:
///
/// * The rank axis, along which ranks are stacked, e.g. `y` for
///   `RankDir::TopToBottom`.
/// * The cross axis, perpendicular to the rank axis, e.g. `x` for
///   `RankDir::TopToBottom`.
///
/// Each edge travels along columns (a cross axis coordinate), and changes
/// column on a row (a rank axis coordinate) of an `EdgeGridRouter`.
pub(super) struct EdgeGridRouter;

/// An edge to route through the edge grids.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridEdge<'id> {
    /// ID of the edge, e.g. `"edge_dep_a__b__0"`.
    pub(super) edge_id: EdgeId<'id>,
    /// Node face that the edge leaves, e.g. `NodeFace::Bottom`.
    pub(super) from_face: NodeFace,
    /// Node face that the edge enters, e.g. `NodeFace::Top`.
    pub(super) to_face: NodeFace,
    /// `(x, y)` where the edge leaves the `from` node.
    pub(super) start: (f32, f32),
    /// `(x, y)` where the edge enters the `to` node.
    pub(super) end: (f32, f32),
    /// Spacers that the edge passes through.
    pub(super) spacers: Vec<SpacerCoordinates>,
    /// Range of cross axis coordinates that the `from` contact may move within
    /// to draw a straight line, when the edge is the only contact on the face.
    pub(super) from_straighten_range: Option<(f32, f32)>,
    /// Range of cross axis coordinates that the `to` contact may move within
    /// to draw a straight line, when the edge is the only contact on the face.
    pub(super) to_straighten_range: Option<(f32, f32)>,
}

/// Routes of the edges, and positions of the U shaped edges' descriptions.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridRouting<'id> {
    /// Route of each edge, parallel to the edges that were routed.
    ///
    /// An edge is `None` when it does not pass through an edge grid, or when
    /// its contacts and spacers do not advance along the rank axis.
    pub(super) routes: Vec<Option<EdgeGridRoute>>,
    /// Top left `(x, y)` of each description box.
    pub(super) desc_positions: Map<EdgeId<'id>, AbsoluteCoordinates>,
}

/// The orthogonal route of one edge.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EdgeGridRoute {
    /// Corner points of the path from the `from` node to the `to` node,
    /// including both contact points.
    pub(super) points: Vec<(f32, f32)>,
    /// Pixels between the `from` contact and the first row the edge turns on.
    ///
    /// `0.0` for a straight edge.
    pub(super) from_protrusion: f32,
    /// Pixels between the last row the edge turns on and the `to` contact.
    ///
    /// `0.0` for a straight edge.
    pub(super) to_protrusion: f32,
    /// Rows that the edge turns on.
    pub(super) rows: Vec<EdgeGridRouteRow>,
}

/// A row that an edge turns on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EdgeGridRouteRow {
    /// Index of the router in `edge_grid_router_taffy_nodes`, e.g. `0`.
    pub(super) router_index: usize,
    /// Index of the row in the router, counted from the row with the smallest
    /// rank axis coordinate, e.g. `0`.
    pub(super) row_index: usize,
    /// Rank axis coordinate of the row, e.g. `120.0`.
    pub(super) row_coordinate: f32,
    /// Cross axis coordinate the edge arrives at the row on, e.g. `54.0`.
    pub(super) column_from: f32,
    /// Cross axis coordinate the edge leaves the row on, e.g. `139.0`.
    pub(super) column_to: f32,
}

/// Position of an `EdgeGridRouter` after layout.
#[derive(Clone, Copy, Debug)]
struct RouterArea {
    /// Middle of the router along the rank axis.
    rank_center: f32,
    /// Start of the router along the cross axis.
    cross_start: f32,
    /// End of the router along the cross axis.
    cross_end: f32,
}

impl EdgeGridRouter {
    /// Returns the route of each edge, and the position of each description.
    ///
    /// See [`EdgeGridDescPlacer`] for how rows and descriptions are stacked.
    ///
    /// # Parameters
    ///
    /// * `edge_grid_size`: minimum pixels between rows, and between columns,
    ///   e.g. `5.0`.
    pub(super) fn route<'id>(
        rank_dir: RankDir,
        edge_grid_size: f32,
        edges: &[EdgeGridEdge<'id>],
        edge_grid_router_taffy_nodes: &[EdgeGridRouterTaffyNode<'id>],
        descs: &[EdgeGridDesc<'id>],
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> EdgeGridRouting<'id> {
        let router_areas = Self::router_areas(rank_dir, edge_grid_router_taffy_nodes, taffy_tree);

        let mut edge_grid_columns = edges
            .iter()
            .map(|edge| {
                let router_indices = edge_grid_router_taffy_nodes
                    .iter()
                    .enumerate()
                    .filter(|(router_index, router)| {
                        router_areas[*router_index].is_some()
                            && router.edge_ids.contains(&edge.edge_id)
                    })
                    .map(|(router_index, _router)| router_index)
                    .collect::<Vec<_>>();
                Self::edge_grid_columns(rank_dir, edge, &router_indices, &router_areas)
            })
            .collect::<Vec<Option<EdgeGridColumns>>>();

        EdgeGridColumns::straighten(edges, &mut edge_grid_columns);
        EdgeGridColumns::separate(edge_grid_size, &mut edge_grid_columns);

        let mut desc_boxes = EdgeGridDescPlacer::boxes(
            rank_dir,
            descs,
            &edge_grid_columns,
            edge_grid_router_taffy_nodes,
            taffy_tree,
        );
        let rows = Self::rows_assign(
            edge_grid_size,
            router_areas.as_slice(),
            &edge_grid_columns,
            &mut desc_boxes,
        );

        let routes = edge_grid_columns
            .into_iter()
            .zip(rows)
            .map(|(columns, rows)| {
                let columns = columns?;
                let route = Self::route_build(rank_dir, &columns, rows);
                Some(route)
            })
            .collect::<Vec<_>>();
        let desc_positions = EdgeGridDescPlacer::positions(rank_dir, desc_boxes);

        EdgeGridRouting {
            routes,
            desc_positions,
        }
    }

    /// Returns the area of each router, or `None` when its layout cannot be
    /// read.
    fn router_areas(
        rank_dir: RankDir,
        edge_grid_router_taffy_nodes: &[EdgeGridRouterTaffyNode<'_>],
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
    ) -> Vec<Option<RouterArea>> {
        edge_grid_router_taffy_nodes
            .iter()
            .map(|router| {
                let layout = taffy_tree.layout(router.taffy_node_id).ok()?;
                let coordinates = TaffyNodeAbsoluteCoordinatesCalculator::calculate(
                    taffy_tree,
                    router.taffy_node_id,
                    layout,
                );
                let start = (coordinates.x, coordinates.y);
                let end = (
                    coordinates.x + layout.size.width,
                    coordinates.y + layout.size.height,
                );
                let (cross_start, rank_start) = Self::point_to_axes(rank_dir, start);
                let (cross_end, rank_end) = Self::point_to_axes(rank_dir, end);
                let rank_center = (rank_start + rank_end) / 2.0 + router.center_offset;
                let router_area = RouterArea {
                    rank_center,
                    cross_start,
                    cross_end,
                };
                Some(router_area)
            })
            .collect()
    }

    /// Returns the columns an edge travels along, and the router it changes
    /// column in between each pair of columns.
    fn edge_grid_columns(
        rank_dir: RankDir,
        edge: &EdgeGridEdge<'_>,
        router_indices: &[usize],
        router_areas: &[Option<RouterArea>],
    ) -> Option<EdgeGridColumns> {
        if router_indices.is_empty() {
            return None;
        }
        let (cross_start, rank_start) = Self::point_to_axes(rank_dir, edge.start);
        let (cross_end, rank_end) = Self::point_to_axes(rank_dir, edge.end);

        // A U shaped edge leaves and enters faces that point the same way.
        if edge.from_face == edge.to_face {
            if !edge.spacers.is_empty() {
                return None;
            }
            let outward = Self::face_outward_sign(edge.from_face);
            let rank_extreme = if outward > 0.0 {
                rank_start.max(rank_end)
            } else {
                rank_start.min(rank_end)
            };
            let router_index = router_indices
                .iter()
                .filter_map(|&router_index| {
                    let area = router_areas[router_index]?;
                    let distance = (area.rank_center - rank_extreme) * outward;
                    (distance > 0.0).then_some((router_index, distance))
                })
                .min_by(|(_, distance_a), (_, distance_b)| distance_a.total_cmp(distance_b))
                .map(|(router_index, _)| router_index)?;
            let leg = EdgeGridLeg {
                rank_from: rank_start,
                rank_to: rank_end,
                router_index: Some(router_index),
                is_u_turn: true,
            };
            let columns = vec![cross_start, cross_end];
            let edge_grid_columns = EdgeGridColumns {
                edge_id: edge.edge_id.to_string(),
                columns,
                legs: vec![leg],
                router_indices_through: Vec::new(),
                rank_start,
                rank_end,
            };
            return Some(edge_grid_columns);
        }

        let direction = Self::face_outward_sign(edge.from_face);
        if (rank_end - rank_start) * direction <= 0.0 {
            return None;
        }

        // Spacers as `(column, rank near the from node, rank near the to
        // node)`, in the order the edge visits them.
        let mut spacers = edge
            .spacers
            .iter()
            .map(|spacer| {
                let (cross_entry, rank_entry) =
                    Self::point_to_axes(rank_dir, (spacer.entry_x, spacer.entry_y));
                let (cross_exit, rank_exit) =
                    Self::point_to_axes(rank_dir, (spacer.exit_x, spacer.exit_y));
                let rank_low = rank_entry.min(rank_exit);
                let rank_high = rank_entry.max(rank_exit);
                let (rank_near, rank_far) = if direction > 0.0 {
                    (rank_low, rank_high)
                } else {
                    (rank_high, rank_low)
                };
                let is_straight = (cross_entry - cross_exit).abs() <= COORDINATE_EPSILON;
                is_straight.then_some((cross_entry, rank_near, rank_far))
            })
            .collect::<Option<Vec<_>>>()?;
        spacers.sort_by(|(_, rank_a, _), (_, rank_b, _)| {
            (rank_a * direction).total_cmp(&(rank_b * direction))
        });

        let mut columns = vec![cross_start];
        columns.extend(spacers.iter().map(|(column, _, _)| *column));
        columns.push(cross_end);

        let leg_starts = std::iter::once(rank_start).chain(spacers.iter().map(|spacer| spacer.2));
        let leg_ends = spacers
            .iter()
            .map(|spacer| spacer.1)
            .chain(std::iter::once(rank_end));
        let mut router_indices_used = Vec::new();
        let legs = leg_starts
            .zip(leg_ends)
            .map(|(rank_from, rank_to)| {
                // The widest router is the one at the level the two columns
                // share. Ties go to the router nearest the destination.
                let router_index = router_indices
                    .iter()
                    .filter_map(|&router_index| {
                        let area = router_areas[router_index]?;
                        let is_between = (area.rank_center - rank_from) * direction > 0.0
                            && (rank_to - area.rank_center) * direction > 0.0;
                        is_between.then_some((router_index, area))
                    })
                    .max_by(|(_, area_a), (_, area_b)| {
                        let width_a = area_a.cross_end - area_a.cross_start;
                        let width_b = area_b.cross_end - area_b.cross_start;
                        width_a.total_cmp(&width_b).then_with(|| {
                            (area_a.rank_center * direction)
                                .total_cmp(&(area_b.rank_center * direction))
                        })
                    })
                    .map(|(router_index, _)| router_index);
                router_indices_used.extend(router_index);
                EdgeGridLeg {
                    rank_from,
                    rank_to,
                    router_index,
                    is_u_turn: false,
                }
            })
            .collect::<Vec<_>>();

        // Routers the edge passes without turning, keyed by the column it
        // passes them on.
        let router_indices_through = router_indices
            .iter()
            .filter(|router_index| !router_indices_used.contains(*router_index))
            .filter_map(|&router_index| {
                let area = router_areas[router_index]?;
                let leg_index = legs.iter().position(|leg| {
                    (area.rank_center - leg.rank_from) * direction > 0.0
                        && (leg.rank_to - area.rank_center) * direction > 0.0
                })?;
                Some((router_index, leg_index))
            })
            .collect();

        let edge_grid_columns = EdgeGridColumns {
            edge_id: edge.edge_id.to_string(),
            columns,
            legs,
            router_indices_through,
            rank_start,
            rank_end,
        };
        Some(edge_grid_columns)
    }

    /// Returns the rows that each leg of each edge turns on, parallel to
    /// `edge_grid_columns`, and moves `desc_boxes` between the rows.
    ///
    /// A leg that goes around description boxes turns on more than one row.
    fn rows_assign(
        edge_grid_size: f32,
        router_areas: &[Option<RouterArea>],
        edge_grid_columns: &[Option<EdgeGridColumns>],
        desc_boxes: &mut [EdgeGridDescBox<'_>],
    ) -> Vec<Vec<Vec<EdgeGridRouteRow>>> {
        let mut rows = edge_grid_columns
            .iter()
            .map(|columns| {
                let leg_count = columns.as_ref().map_or(0, |columns| columns.legs.len());
                vec![Vec::new(); leg_count]
            })
            .collect::<Vec<Vec<Vec<EdgeGridRouteRow>>>>();

        router_areas
            .iter()
            .enumerate()
            .filter_map(|(router_index, area)| area.map(|area| (router_index, area)))
            .for_each(|(router_index, area)| {
                let spans = edge_grid_columns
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
                            .filter(move |(leg_index, leg)| {
                                leg.router_index == Some(router_index)
                                    && columns.leg_turns(*leg_index)
                            })
                            .map(move |(leg_index, leg)| {
                                EdgeGridRowSpan::new(
                                    edge_index,
                                    leg_index,
                                    leg,
                                    columns.columns[leg_index],
                                    columns.columns[leg_index + 1],
                                    area.rank_center,
                                )
                            })
                    })
                    .collect::<Vec<_>>();

                let spans_ordered = EdgeGridRowOrder::order(edge_grid_size, spans);
                let rows_placed = EdgeGridDescPlacer::rows_stack(
                    edge_grid_size,
                    router_index,
                    router_areas,
                    edge_grid_columns,
                    &spans_ordered,
                    desc_boxes,
                )
                .unwrap_or_else(|| Self::rows_centre(edge_grid_size, area, spans_ordered));
                rows_placed
                    .into_iter()
                    .enumerate()
                    .for_each(|(row_index, row_placed)| {
                        let EdgeGridRowPlaced {
                            span,
                            row_coordinate,
                        } = row_placed;
                        let route_row = EdgeGridRouteRow {
                            router_index,
                            row_index,
                            row_coordinate,
                            column_from: span.column_from,
                            column_to: span.column_to,
                        };
                        rows[span.edge_index][span.leg_index].push(route_row);
                    });
            });

        rows
    }

    /// Returns the rows of a router, centred in the router.
    fn rows_centre(
        edge_grid_size: f32,
        area: RouterArea,
        spans: Vec<EdgeGridRowSpan>,
    ) -> Vec<EdgeGridRowPlaced> {
        let row_count = spans.len();
        spans
            .into_iter()
            .enumerate()
            .map(|(row_index, span)| {
                let row_offset = row_index as f32 - (row_count - 1) as f32 / 2.0;
                let row_coordinate = area.rank_center + row_offset * edge_grid_size;
                EdgeGridRowPlaced {
                    span,
                    row_coordinate,
                }
            })
            .collect()
    }

    /// Returns the corner points of an edge from its columns and rows.
    fn route_build(
        rank_dir: RankDir,
        edge_grid_columns: &EdgeGridColumns,
        mut rows: Vec<Vec<EdgeGridRouteRow>>,
    ) -> EdgeGridRoute {
        let EdgeGridColumns {
            columns,
            legs,
            router_indices_through: _,
            edge_id: _,
            rank_start,
            rank_end,
        } = edge_grid_columns;

        let mut axes_points = vec![(columns[0], *rank_start)];
        legs.iter()
            .enumerate()
            .zip(&mut rows)
            .for_each(|((leg_index, leg), leg_rows)| {
                if leg_rows.is_empty() {
                    // A leg without a router turns half way along.
                    if edge_grid_columns.leg_turns(leg_index) {
                        let rank = (leg.rank_from + leg.rank_to) / 2.0;
                        axes_points.push((columns[leg_index], rank));
                        axes_points.push((columns[leg_index + 1], rank));
                    }
                    return;
                }
                // Rows in the order that the edge reaches them.
                let direction = if leg.rank_from <= leg.rank_to {
                    1.0
                } else {
                    -1.0
                };
                leg_rows.sort_by(|row_a, row_b| {
                    (row_a.row_coordinate * direction)
                        .total_cmp(&(row_b.row_coordinate * direction))
                });
                leg_rows.iter().for_each(|row| {
                    axes_points.push((row.column_from, row.row_coordinate));
                    axes_points.push((row.column_to, row.row_coordinate));
                });
            });
        let column_last = columns[columns.len() - 1];
        axes_points.push((column_last, *rank_end));

        let (from_protrusion, to_protrusion) = if axes_points.len() > 2 {
            let rank_first_turn = axes_points[1].1;
            let rank_last_turn = axes_points[axes_points.len() - 2].1;
            (
                (rank_first_turn - rank_start).abs(),
                (rank_end - rank_last_turn).abs(),
            )
        } else {
            (0.0, 0.0)
        };

        let points = axes_points
            .into_iter()
            .map(|(cross, rank)| Self::axes_to_point(rank_dir, cross, rank))
            .collect();
        let rows = rows.into_iter().flatten().collect();

        EdgeGridRoute {
            points,
            from_protrusion,
            to_protrusion,
            rows,
        }
    }

    /// Returns `(cross, rank)` coordinates for an `(x, y)` point.
    pub(super) fn point_to_axes(rank_dir: RankDir, (x, y): (f32, f32)) -> (f32, f32) {
        match rank_dir {
            RankDir::TopToBottom | RankDir::BottomToTop => (x, y),
            RankDir::LeftToRight | RankDir::RightToLeft => (y, x),
        }
    }

    /// Returns the `(x, y)` point for `(cross, rank)` coordinates.
    fn axes_to_point(rank_dir: RankDir, cross: f32, rank: f32) -> (f32, f32) {
        match rank_dir {
            RankDir::TopToBottom | RankDir::BottomToTop => (cross, rank),
            RankDir::LeftToRight | RankDir::RightToLeft => (rank, cross),
        }
    }

    /// Returns the direction that a face points along its axis.
    fn face_outward_sign(face: NodeFace) -> f32 {
        match face {
            NodeFace::Top | NodeFace::Left => -1.0,
            NodeFace::Bottom | NodeFace::Right => 1.0,
        }
    }
}
