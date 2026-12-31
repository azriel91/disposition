use super::{EdgeGridEdge, COORDINATE_EPSILON};

/// Maximum number of passes made to move overlapping columns apart.
const SEPARATE_PASSES_MAX: usize = 16;

/// Columns that one edge travels along.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridColumns {
    /// ID of the edge, e.g. `"edge_dep_a__b__0"`.
    pub(super) edge_id: String,
    /// Cross axis coordinate of the `from` contact, each spacer, and the `to`
    /// contact.
    pub(super) columns: Vec<f32>,
    /// Stretches between consecutive columns, so there is one fewer leg than
    /// columns.
    pub(super) legs: Vec<EdgeGridLeg>,
    /// Routers that the edge passes without turning, as `(router_index,
    /// column_index)`.
    pub(super) router_indices_through: Vec<(usize, usize)>,
    /// Rank axis coordinate of the `from` contact.
    pub(super) rank_start: f32,
    /// Rank axis coordinate of the `to` contact.
    pub(super) rank_end: f32,
}

/// A stretch of an edge where it may change column.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeGridLeg {
    /// Rank axis coordinate where the leg starts.
    pub(super) rank_from: f32,
    /// Rank axis coordinate where the leg ends.
    pub(super) rank_to: f32,
    /// Router that the edge changes column in.
    pub(super) router_index: Option<usize>,
    /// Rank axis coordinate where the leg changes column when it does not have
    /// a router, e.g. `200.0`.
    pub(super) rank_turn: f32,
    /// Whether the edge turns back the way it came, as in a self loop.
    pub(super) is_u_turn: bool,
}

/// Side of a router that a column enters it from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColumnSide {
    /// The column reaches the row from smaller rank axis coordinates.
    Low,
    /// The column reaches the row from larger rank axis coordinates.
    High,
    /// The column passes straight through the router.
    Through,
}

/// A column within one router.
#[derive(Clone, Copy, Debug)]
struct RouterColumn {
    edge_index: usize,
    column_index: usize,
    router_index: usize,
    side: ColumnSide,
}

impl EdgeGridColumns {
    /// Returns whether the edge changes column, or turns back, on the leg.
    pub(super) fn leg_turns(&self, leg_index: usize) -> bool {
        self.legs[leg_index].is_u_turn
            || (self.columns[leg_index] - self.columns[leg_index + 1]).abs() > COORDINATE_EPSILON
    }

    /// Moves lone contacts onto the neighbouring column, so the edge is drawn
    /// straight.
    pub(super) fn straighten(
        edges: &[EdgeGridEdge<'_>],
        edge_grid_columns: &mut [Option<EdgeGridColumns>],
    ) {
        edges
            .iter()
            .zip(edge_grid_columns)
            .filter_map(|(edge, columns)| columns.as_mut().map(|columns| (edge, columns)))
            .filter(|(edge, _)| edge.from_face != edge.to_face)
            .for_each(|(edge, edge_grid_columns)| {
                let columns = &mut edge_grid_columns.columns;
                let last = columns.len() - 1;
                let within = |range: Option<(f32, f32)>, column: f32| {
                    range.is_some_and(|(start, end)| column >= start && column <= end)
                };

                // With no spacers, one contact moving straightens the edge.
                if within(edge.to_straighten_range, columns[last - 1]) {
                    columns[last] = columns[last - 1];
                }
                if within(edge.from_straighten_range, columns[1]) {
                    columns[0] = columns[1];
                }
            });
    }

    /// Moves apart columns of different edges that would be drawn over each
    /// other.
    ///
    /// Two columns in a router overlap when they are closer than
    /// `edge_grid_size` and:
    ///
    /// * they enter the router from the same side,
    /// * either of them passes straight through, or
    /// * the two edges swap columns, so no row order keeps both pairs apart.
    pub(super) fn separate(edge_grid_size: f32, edge_grid_columns: &mut [Option<EdgeGridColumns>]) {
        let router_columns = Self::router_columns(edge_grid_columns);
        let distance_min = edge_grid_size - COORDINATE_EPSILON;

        for _pass in 0..SEPARATE_PASSES_MAX {
            let mut moved = false;
            for index_b in 0..router_columns.len() {
                let router_column_b = router_columns[index_b];
                for router_column_a in router_columns[..index_b].iter().copied() {
                    if router_column_a.router_index != router_column_b.router_index
                        || router_column_a.edge_index == router_column_b.edge_index
                    {
                        continue;
                    }
                    let column_a = Self::column_get(edge_grid_columns, router_column_a);
                    let column_b = Self::column_get(edge_grid_columns, router_column_b);
                    if (column_a - column_b).abs() >= distance_min {
                        continue;
                    }
                    let overlaps = router_column_a.side == router_column_b.side
                        || router_column_a.side == ColumnSide::Through
                        || router_column_b.side == ColumnSide::Through
                        || Self::columns_swap(
                            edge_grid_columns,
                            &router_columns,
                            router_column_a,
                            router_column_b,
                            distance_min,
                        );
                    if !overlaps {
                        continue;
                    }

                    let direction = if column_b < column_a { -1.0 } else { 1.0 };
                    let column_new = column_a + direction * edge_grid_size;
                    if let Some(columns) = edge_grid_columns[router_column_b.edge_index].as_mut() {
                        columns.columns[router_column_b.column_index] = column_new;
                        moved = true;
                    }
                }
            }

            if !moved {
                break;
            }
        }
    }

    /// Returns every column of every edge within each router.
    fn router_columns(edge_grid_columns: &[Option<EdgeGridColumns>]) -> Vec<RouterColumn> {
        edge_grid_columns
            .iter()
            .enumerate()
            .filter_map(|(edge_index, columns)| {
                columns.as_ref().map(|columns| (edge_index, columns))
            })
            .flat_map(|(edge_index, edge_grid_columns)| {
                let turns = edge_grid_columns
                    .legs
                    .iter()
                    .enumerate()
                    .filter_map(|(leg_index, leg)| {
                        leg.router_index
                            .map(|router_index| (leg_index, leg, router_index))
                    })
                    .flat_map(move |(leg_index, leg, router_index)| {
                        let (side_from, side_to) = if !edge_grid_columns.leg_turns(leg_index) {
                            (ColumnSide::Through, ColumnSide::Through)
                        } else if leg.is_u_turn {
                            // Both columns reach a U turn from the node side.
                            let rank_middle = (leg.rank_from + leg.rank_to) / 2.0;
                            let side = if leg.rank_from <= rank_middle {
                                ColumnSide::Low
                            } else {
                                ColumnSide::High
                            };
                            (side, side)
                        } else if leg.rank_from < leg.rank_to {
                            (ColumnSide::Low, ColumnSide::High)
                        } else {
                            (ColumnSide::High, ColumnSide::Low)
                        };
                        [(leg_index, side_from), (leg_index + 1, side_to)].map(
                            |(column_index, side)| RouterColumn {
                                edge_index,
                                column_index,
                                router_index,
                                side,
                            },
                        )
                    });
                let throughs = edge_grid_columns.router_indices_through.iter().map(
                    move |&(router_index, column_index)| RouterColumn {
                        edge_index,
                        column_index,
                        router_index,
                        side: ColumnSide::Through,
                    },
                );
                turns.chain(throughs)
            })
            .collect()
    }

    /// Returns whether the two edges also share a column on the sides opposite
    /// to the given columns.
    fn columns_swap(
        edge_grid_columns: &[Option<EdgeGridColumns>],
        router_columns: &[RouterColumn],
        router_column_a: RouterColumn,
        router_column_b: RouterColumn,
        distance_min: f32,
    ) -> bool {
        let others = |router_column: RouterColumn| {
            router_columns.iter().copied().filter(move |other| {
                other.router_index == router_column.router_index
                    && other.edge_index == router_column.edge_index
                    && other.side != router_column.side
            })
        };
        others(router_column_a).any(|other_a| {
            others(router_column_b).any(|other_b| {
                let column_a = Self::column_get(edge_grid_columns, other_a);
                let column_b = Self::column_get(edge_grid_columns, other_b);
                (column_a - column_b).abs() < distance_min
            })
        })
    }

    /// Returns the current coordinate of a router column.
    fn column_get(
        edge_grid_columns: &[Option<EdgeGridColumns>],
        router_column: RouterColumn,
    ) -> f32 {
        edge_grid_columns[router_column.edge_index]
            .as_ref()
            .map_or(0.0, |columns| columns.columns[router_column.column_index])
    }
}
