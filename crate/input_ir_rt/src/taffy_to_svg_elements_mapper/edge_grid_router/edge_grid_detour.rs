use super::{
    edge_grid_axis_range::EdgeGridAxisRange, edge_grid_detour_request::EdgeGridDetourRequest,
    COORDINATE_EPSILON,
};

/// Finds the columns that edges take past description boxes.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDetour {
    /// Columns already used by edges.
    columns_taken: Vec<f32>,
    /// Minimum pixels between columns, and between a column and a box, e.g.
    /// `5.0`.
    edge_grid_size: f32,
}

impl EdgeGridDetour {
    /// Returns a finder that avoids `columns_taken`.
    pub(super) fn new(edge_grid_size: f32, columns_taken: Vec<f32>) -> Self {
        Self {
            columns_taken,
            edge_grid_size,
        }
    }

    /// Returns whether a column can pass boxes that stretch across `crosses`.
    pub(super) fn is_clear(&self, column: f32, crosses: &[EdgeGridAxisRange]) -> bool {
        let clearance = self.edge_grid_size - COORDINATE_EPSILON;
        crosses
            .iter()
            .all(|cross| column <= cross.start - clearance || column >= cross.end + clearance)
    }

    /// Returns the column past the boxes for each request, parallel to
    /// `requests`.
    ///
    /// Each column adds the least length to its edge, and is `None` when there
    /// is not a clear column within the diagram. Edges that go around the same
    /// boxes on the same side keep their order, so that they nest without
    /// crossing.
    ///
    /// # Parameters
    ///
    /// * `zone_crosses`: cross axis stretches of the boxes in each zone.
    pub(super) fn columns_take(
        &mut self,
        requests: &[EdgeGridDetourRequest],
        zone_crosses: &[Vec<EdgeGridAxisRange>],
    ) -> Vec<Option<f32>> {
        let mut columns = requests
            .iter()
            .map(|request| {
                let crosses = request
                    .zone_indices
                    .iter()
                    .flat_map(|&zone_index| zone_crosses[zone_index].iter().copied())
                    .collect::<Vec<_>>();
                self.column_take(request, &crosses)
            })
            .collect::<Vec<_>>();

        let is_side_low = |index: usize, columns: &[Option<f32>]| {
            columns[index].map(|column| column < requests[index].column_middle())
        };
        let mut indices_sorted = (0..requests.len()).collect::<Vec<_>>();
        indices_sorted.sort_by(|&a, &b| {
            requests[a]
                .column_middle()
                .total_cmp(&requests[b].column_middle())
        });
        let mut indices_done = Vec::new();
        indices_sorted.iter().for_each(|&index| {
            if indices_done.contains(&index) {
                return;
            }
            let side_low = is_side_low(index, &columns);
            let indices_group = indices_sorted
                .iter()
                .copied()
                .filter(|&other| {
                    requests[other].zone_indices == requests[index].zone_indices
                        && is_side_low(other, &columns) == side_low
                })
                .collect::<Vec<_>>();
            let mut columns_group = indices_group
                .iter()
                .filter_map(|&other| columns[other])
                .collect::<Vec<_>>();
            columns_group.sort_by(f32::total_cmp);
            indices_group
                .iter()
                .zip(columns_group)
                .for_each(|(&other, column)| columns[other] = Some(column));
            indices_done.extend(indices_group);
        });

        columns
    }

    /// Returns the column past the boxes that adds the least length to one
    /// edge, and marks the column as used.
    fn column_take(
        &mut self,
        request: &EdgeGridDetourRequest,
        crosses: &[EdgeGridAxisRange],
    ) -> Option<f32> {
        let edge_grid_size = self.edge_grid_size;
        let step_count = self.columns_taken.len() + 1;
        let distance_min = edge_grid_size - COORDINATE_EPSILON;
        let length = |column: f32| {
            (column - request.column_low).abs() + (column - request.column_high).abs()
        };

        let column = crosses
            .iter()
            .flat_map(|cross| {
                (1..=step_count).flat_map(move |step| {
                    let offset = step as f32 * edge_grid_size;
                    [cross.start - offset, cross.end + offset]
                })
            })
            // A column at the very edge of the diagram would be clipped.
            .filter(|&column| column >= edge_grid_size && self.is_clear(column, crosses))
            .filter(|&column| {
                self.columns_taken
                    .iter()
                    .all(|column_taken| (column - column_taken).abs() >= distance_min)
            })
            .min_by(|&a, &b| length(a).total_cmp(&length(b)))?;
        self.columns_taken.push(column);

        Some(column)
    }
}
