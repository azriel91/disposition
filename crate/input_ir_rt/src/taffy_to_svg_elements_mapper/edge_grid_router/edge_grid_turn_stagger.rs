use disposition_model_common::edge::ARC_RADIUS;

use super::{
    edge_grid_axis_range::EdgeGridAxisRange,
    edge_grid_columns::EdgeGridColumns,
    edge_grid_desc_placer::ROW_NODE_DISTANCE_MIN,
    edge_grid_row_order::{EdgeGridRowOrder, EdgeGridRowSpan},
    COORDINATE_EPSILON,
};

/// A leg that changes column without a router.
#[derive(Clone, Copy, Debug)]
struct RouterlessTurn {
    edge_index: usize,
    leg_index: usize,
    /// Rank axis coordinate of the turn, e.g. `200.0`.
    rank_turn: f32,
    /// Stretch of the cross axis that the turn covers.
    cross: EdgeGridAxisRange,
    /// Stretch of the rank axis that the turn can be moved within.
    rank_allowed: EdgeGridAxisRange,
}

/// Moves apart the turns of edges that don't turn on a router's rows.
///
/// A leg without a router turns half way along, so legs that leave the same
/// nodes for the same spacers turn at the same depth, and are drawn over each
/// other.
pub(super) struct EdgeGridTurnStagger;

impl EdgeGridTurnStagger {
    /// Sets the depth of each turn that would be drawn over another turn.
    ///
    /// The turns are spaced a grid size apart around their half way points, or
    /// closer when the legs are too short, and ordered to cross as little as
    /// possible.
    pub(super) fn turns_stagger(
        edge_grid_size: f32,
        edge_grid_columns: &mut [Option<EdgeGridColumns>],
    ) {
        let turns = Self::turns(edge_grid_columns);

        Self::turns_grouped(edge_grid_size, turns)
            .into_iter()
            .filter(|group| group.len() > 1)
            .for_each(|group| Self::group_spread(edge_grid_size, &group, edge_grid_columns));
    }

    /// Returns every turn that is not made on a router's rows.
    fn turns(edge_grid_columns: &[Option<EdgeGridColumns>]) -> Vec<RouterlessTurn> {
        edge_grid_columns
            .iter()
            .enumerate()
            .filter_map(|(edge_index, columns)| {
                columns.as_ref().map(|columns| (edge_index, columns))
            })
            .flat_map(|(edge_index, columns)| {
                let leg_last = columns.legs.len().saturating_sub(1);
                columns
                    .legs
                    .iter()
                    .enumerate()
                    .filter(|&(leg_index, leg)| {
                        leg.router_index.is_none() && !leg.is_u_turn && columns.leg_turns(leg_index)
                    })
                    .map(move |(leg_index, leg)| {
                        // A contact with a node needs room for an arrow head,
                        // and a spacer needs room for a rounded corner.
                        let margin_from = if leg_index == 0 {
                            ROW_NODE_DISTANCE_MIN
                        } else {
                            ARC_RADIUS
                        };
                        let margin_to = if leg_index == leg_last {
                            ROW_NODE_DISTANCE_MIN
                        } else {
                            ARC_RADIUS
                        };
                        let (start, end) = if leg.rank_from <= leg.rank_to {
                            (leg.rank_from + margin_from, leg.rank_to - margin_to)
                        } else {
                            (leg.rank_to + margin_to, leg.rank_from - margin_from)
                        };
                        let column_from = columns.columns[leg_index];
                        let column_to = columns.columns[leg_index + 1];
                        let cross = EdgeGridAxisRange {
                            start: column_from.min(column_to),
                            end: column_from.max(column_to),
                        };

                        RouterlessTurn {
                            edge_index,
                            leg_index,
                            rank_turn: leg.rank_turn,
                            cross,
                            rank_allowed: EdgeGridAxisRange { start, end },
                        }
                    })
            })
            .collect()
    }

    /// Returns the turns grouped with the turns that they would be drawn over,
    /// or next to.
    fn turns_grouped(edge_grid_size: f32, turns: Vec<RouterlessTurn>) -> Vec<Vec<RouterlessTurn>> {
        let distance_min = edge_grid_size - COORDINATE_EPSILON;
        let is_near = |turn_a: &RouterlessTurn, turn_b: &RouterlessTurn| {
            (turn_a.rank_turn - turn_b.rank_turn).abs() < distance_min
                && turn_a.cross.start < turn_b.cross.end + distance_min
                && turn_b.cross.start < turn_a.cross.end + distance_min
        };

        turns.into_iter().fold(Vec::new(), |groups, turn| {
            let (groups_near, mut groups_apart): (Vec<_>, Vec<_>) = groups
                .into_iter()
                .partition(|group| group.iter().any(|other| is_near(other, &turn)));
            let mut group = groups_near.into_iter().flatten().collect::<Vec<_>>();
            group.push(turn);
            groups_apart.push(group);
            groups_apart
        })
    }

    /// Spaces the turns of one group apart.
    fn group_spread(
        edge_grid_size: f32,
        group: &[RouterlessTurn],
        edge_grid_columns: &mut [Option<EdgeGridColumns>],
    ) {
        let rank_low = group
            .iter()
            .map(|turn| turn.rank_allowed.start)
            .fold(f32::MIN, f32::max);
        let rank_high = group
            .iter()
            .map(|turn| turn.rank_allowed.end)
            .fold(f32::MAX, f32::min);
        if rank_high <= rank_low {
            return;
        }
        let gap_count = group.len().saturating_sub(1) as f32;
        let spacing = edge_grid_size.min((rank_high - rank_low) / gap_count);
        let rank_total: f32 = group.iter().map(|turn| turn.rank_turn).sum();
        let rank_middle = rank_total / group.len() as f32;
        let rank_first = (rank_middle - gap_count * spacing / 2.0)
            .min(rank_high - gap_count * spacing)
            .max(rank_low);

        let spans = group
            .iter()
            .filter_map(|turn| {
                let columns = edge_grid_columns[turn.edge_index].as_ref()?;
                let leg = columns.legs.get(turn.leg_index)?;
                let column_from = columns.columns[turn.leg_index];
                let column_to = columns.columns[turn.leg_index + 1];
                let span = EdgeGridRowSpan::new(
                    turn.edge_index,
                    turn.leg_index,
                    leg,
                    column_from,
                    column_to,
                    rank_middle,
                );
                Some(span)
            })
            .collect::<Vec<_>>();

        EdgeGridRowOrder::order(edge_grid_size, spans)
            .into_iter()
            .enumerate()
            .for_each(|(position, span)| {
                if let Some(columns) = edge_grid_columns[span.edge_index].as_mut() {
                    columns.legs[span.leg_index].rank_turn = rank_first + position as f32 * spacing;
                }
            });
    }
}
