use super::{
    edge_grid_axis_range::EdgeGridAxisRange, edge_grid_columns::EdgeGridColumns,
    edge_grid_desc_box::EdgeGridDescBox, edge_grid_desc_placer::EdgeGridDescPlacer,
    edge_grid_desc_zone::EdgeGridDescZone, edge_grid_detour::EdgeGridDetour,
    edge_grid_node_area::EdgeGridNodeArea, COORDINATE_EPSILON,
};

/// Moves apart columns that run side by side because an edge turns early to get
/// past a description box.
///
/// An edge whose column is under a U shaped edge's box turns before reaching
/// the box, so the edge travels along its next column past routers where
/// [`EdgeGridColumns::separate`] expected a turn.
pub(super) struct EdgeGridColumnClearance;

impl EdgeGridColumnClearance {
    /// Moves each such column at least two grid sizes away from the columns of
    /// other edges, and from the nodes and descriptions that it passes.
    ///
    /// Only columns between an edge's two contacts are moved.
    pub(super) fn columns_move(
        edge_grid_size: f32,
        desc_boxes: &[EdgeGridDescBox<'_>],
        obstacles: &[EdgeGridNodeArea],
        edge_grid_columns: &mut [Option<EdgeGridColumns>],
    ) {
        let zones = EdgeGridDescPlacer::zones(desc_boxes);
        let detour = EdgeGridDetour::new(edge_grid_size, Vec::new());
        let clearance = 2.0 * edge_grid_size;

        for edge_index in 0..edge_grid_columns.len() {
            let column_count = edge_grid_columns[edge_index]
                .as_ref()
                .map_or(0, |columns| columns.columns.len());
            for column_index in 1..column_count.saturating_sub(1) {
                let column_new = Self::column_find(
                    clearance,
                    &detour,
                    &zones,
                    desc_boxes,
                    obstacles,
                    edge_grid_columns,
                    edge_index,
                    column_index,
                );
                if let (Some(column_new), Some(columns)) =
                    (column_new, edge_grid_columns[edge_index].as_mut())
                {
                    columns.columns[column_index] = column_new;
                }
            }
        }
    }

    /// Returns where to move a column to, or `None` when the column stays.
    #[allow(clippy::too_many_arguments)]
    fn column_find(
        clearance: f32,
        detour: &EdgeGridDetour,
        zones: &[EdgeGridDescZone],
        desc_boxes: &[EdgeGridDescBox<'_>],
        obstacles: &[EdgeGridNodeArea],
        edge_grid_columns: &[Option<EdgeGridColumns>],
        edge_index: usize,
        column_index: usize,
    ) -> Option<f32> {
        let columns = edge_grid_columns[edge_index].as_ref()?;
        let column = columns.columns[column_index];
        let crosses_of = |zone: &EdgeGridDescZone| {
            zone.box_indices
                .iter()
                .map(|&box_index| desc_boxes[box_index].cross)
                .collect::<Vec<_>>()
        };
        // The zone that makes the edge turn early onto this column.
        let zone = [column_index.checked_sub(1), Some(column_index)]
            .into_iter()
            .flatten()
            .filter_map(|leg_index| {
                let leg = columns.legs.get(leg_index)?;
                // The column at the other end of the leg.
                let column_other_index = if leg_index == column_index {
                    column_index + 1
                } else {
                    leg_index
                };
                let column_other = columns.columns[column_other_index];
                let rank_low = leg.rank_from.min(leg.rank_to);
                let rank_high = leg.rank_from.max(leg.rank_to);
                zones.iter().find(|zone| {
                    let rank_middle = zone.rank_middle();
                    let crosses = crosses_of(zone);
                    rank_middle > rank_low
                        && rank_middle < rank_high
                        && !detour.is_clear(column_other, &crosses)
                        && detour.is_clear(column, &crosses)
                })
            })
            .next()?;

        let stretch = Self::column_stretch(columns, column_index);
        let columns_beside = edge_grid_columns
            .iter()
            .enumerate()
            .filter(|&(other_index, _)| other_index != edge_index)
            .filter_map(|(_, other)| other.as_ref())
            .flat_map(|other| {
                (0..other.columns.len())
                    .filter(|&other_column_index| {
                        let other_stretch = Self::column_stretch(other, other_column_index);
                        Self::is_overlapping(stretch, other_stretch)
                    })
                    .map(|other_column_index| other.columns[other_column_index])
            })
            .collect::<Vec<_>>();
        let is_apart = |candidate: f32| {
            columns_beside
                .iter()
                .all(|other| (candidate - other).abs() >= clearance - COORDINATE_EPSILON)
        };
        if is_apart(column) {
            return None;
        }

        // Nodes and descriptions that the column passes beyond the zone.
        let rank_node_side = columns.rank_start.min(columns.rank_end);
        let stretch_beyond = if rank_node_side < zone.rank_middle() {
            EdgeGridAxisRange {
                start: zone.rank.start,
                end: stretch.end,
            }
        } else {
            EdgeGridAxisRange {
                start: stretch.start,
                end: zone.rank.end,
            }
        };
        let crosses_passed = obstacles
            .iter()
            .filter(|obstacle| Self::is_overlapping(stretch_beyond, obstacle.rank))
            .map(|obstacle| obstacle.cross)
            .chain(crosses_of(zone))
            .collect::<Vec<_>>();
        let is_past_obstacles = |candidate: f32| {
            crosses_passed.iter().all(|cross| {
                candidate <= cross.start - clearance + COORDINATE_EPSILON
                    || candidate >= cross.end + clearance - COORDINATE_EPSILON
            })
        };

        columns_beside
            .iter()
            .flat_map(|other| [other - clearance, other + clearance])
            .filter(|&candidate| {
                candidate >= clearance && is_apart(candidate) && is_past_obstacles(candidate)
            })
            .min_by(|a, b| (a - column).abs().total_cmp(&(b - column).abs()))
    }

    /// Returns the stretch of the rank axis that a column is on.
    fn column_stretch(columns: &EdgeGridColumns, column_index: usize) -> EdgeGridAxisRange {
        [column_index.checked_sub(1), Some(column_index)]
            .into_iter()
            .flatten()
            .filter_map(|leg_index| columns.legs.get(leg_index))
            .map(|leg| {
                let start = leg.rank_from.min(leg.rank_to);
                let end = leg.rank_from.max(leg.rank_to);
                EdgeGridAxisRange { start, end }
            })
            .reduce(EdgeGridAxisRange::union)
            .unwrap_or(EdgeGridAxisRange {
                start: columns.rank_start,
                end: columns.rank_start,
            })
    }

    /// Returns whether two stretches share more than a point.
    fn is_overlapping(range_a: EdgeGridAxisRange, range_b: EdgeGridAxisRange) -> bool {
        range_a.start < range_b.end - COORDINATE_EPSILON
            && range_b.start < range_a.end - COORDINATE_EPSILON
    }
}
