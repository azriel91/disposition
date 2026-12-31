use super::{edge_grid_columns::EdgeGridLeg, COORDINATE_EPSILON};

/// Cost of two segments drawn over each other, relative to one crossing.
const OVERLAP_COST: u32 = 100;

/// Maximum number of passes made to improve the row order.
const IMPROVE_PASSES_MAX: usize = 8;

/// The horizontal stretch an edge draws on a row, and the columns joined to it.
///
/// "Horizontal" describes `RankDir::TopToBottom`, where rows are horizontal and
/// columns are vertical.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridRowSpan {
    /// Index of the edge being routed.
    pub(super) edge_index: usize,
    /// Index of the leg of the edge that turns on the row.
    pub(super) leg_index: usize,
    /// Column the edge arrives at the row on.
    pub(super) column_from: f32,
    /// Column the edge leaves the row on.
    pub(super) column_to: f32,
    /// Columns that reach the row from smaller rank axis coordinates.
    columns_low: Vec<f32>,
    /// Columns that reach the row from larger rank axis coordinates.
    columns_high: Vec<f32>,
}

impl EdgeGridRowSpan {
    /// Returns the span of a leg that turns in a router centred on
    /// `router_rank_center`.
    pub(super) fn new(
        edge_index: usize,
        leg_index: usize,
        leg: &EdgeGridLeg,
        column_from: f32,
        column_to: f32,
        router_rank_center: f32,
    ) -> Self {
        let mut columns_low = Vec::new();
        let mut columns_high = Vec::new();
        [(leg.rank_from, column_from), (leg.rank_to, column_to)]
            .into_iter()
            .for_each(|(rank, column)| {
                if rank < router_rank_center {
                    columns_low.push(column);
                } else {
                    columns_high.push(column);
                }
            });

        Self {
            edge_index,
            leg_index,
            column_from,
            column_to,
            columns_low,
            columns_high,
        }
    }

    /// Returns whether a column crosses the span.
    fn spans(&self, column: f32) -> bool {
        let start = self.column_from.min(self.column_to);
        let end = self.column_from.max(self.column_to);
        column > start + COORDINATE_EPSILON && column < end - COORDINATE_EPSILON
    }
}

/// Orders the rows of a router so that edges cross as little as possible.
pub(super) struct EdgeGridRowOrder;

impl EdgeGridRowOrder {
    /// Returns the spans ordered from the smallest to the largest rank axis
    /// coordinate.
    ///
    /// The order is found by repeatedly moving each span to the position with
    /// the lowest cost.
    pub(super) fn order(edge_grid_size: f32, spans: Vec<EdgeGridRowSpan>) -> Vec<EdgeGridRowSpan> {
        let costs = spans
            .iter()
            .map(|span_first| {
                spans
                    .iter()
                    .map(|span_second| Self::cost(edge_grid_size, span_first, span_second))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();

        let mut order = (0..spans.len()).collect::<Vec<_>>();
        for _pass in 0..IMPROVE_PASSES_MAX {
            let mut improved = false;
            for span_index in 0..spans.len() {
                let position_current = order
                    .iter()
                    .position(|&index| index == span_index)
                    .unwrap_or_default();
                order.remove(position_current);

                // Cost of the pairs formed by inserting at each position.
                let cost_at = |position: usize| {
                    let (before, after) = order.split_at(position);
                    let cost_before: u32 =
                        before.iter().map(|&other| costs[other][span_index]).sum();
                    let cost_after: u32 = after.iter().map(|&other| costs[span_index][other]).sum();
                    cost_before + cost_after
                };
                let cost_current = cost_at(position_current);
                let position_best = (0..=order.len())
                    .map(|position| (position, cost_at(position)))
                    .filter(|&(_, cost)| cost < cost_current)
                    .min_by_key(|&(_, cost)| cost)
                    .map(|(position, _)| position);

                improved |= position_best.is_some();
                order.insert(position_best.unwrap_or(position_current), span_index);
            }

            if !improved {
                break;
            }
        }

        let mut spans = spans.into_iter().map(Some).collect::<Vec<_>>();
        order
            .into_iter()
            .filter_map(|index| spans[index].take())
            .collect()
    }

    /// Returns the cost of placing `span_first` on a row at a smaller rank axis
    /// coordinate than `span_second`.
    fn cost(
        edge_grid_size: f32,
        span_first: &EdgeGridRowSpan,
        span_second: &EdgeGridRowSpan,
    ) -> u32 {
        // Columns of `span_second` from the low side pass the first row, and
        // columns of `span_first` from the high side pass the second row.
        let crossings_low = span_second
            .columns_low
            .iter()
            .filter(|&&column| span_first.spans(column))
            .count();
        let crossings_high = span_first
            .columns_high
            .iter()
            .filter(|&&column| span_second.spans(column))
            .count();

        let distance_min = edge_grid_size - COORDINATE_EPSILON;
        let overlaps = span_first
            .columns_high
            .iter()
            .flat_map(|column_first| {
                span_second.columns_low.iter().filter(move |column_second| {
                    (column_first - **column_second).abs() < distance_min
                })
            })
            .count();

        (crossings_low + crossings_high) as u32 + overlaps as u32 * OVERLAP_COST
    }
}
