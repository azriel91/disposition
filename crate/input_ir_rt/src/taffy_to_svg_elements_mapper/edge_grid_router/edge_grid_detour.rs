use super::{
    edge_grid_axis_range::EdgeGridAxisRange, edge_grid_detour_request::EdgeGridDetourRequest,
    COORDINATE_EPSILON,
};

/// Finds the columns that edges take past the description boxes of a rank gap.
#[derive(Clone, Debug)]
pub(super) struct EdgeGridDetour {
    /// Cross axis stretches that a column may not be within, one for each
    /// description box, including the clearance on either side.
    blocked: Vec<EdgeGridAxisRange>,
    /// Columns already used in the gap.
    columns_taken: Vec<f32>,
    /// Minimum pixels between columns, e.g. `5.0`.
    edge_grid_size: f32,
}

impl EdgeGridDetour {
    /// Returns a finder for a gap with boxes across `box_crosses`.
    pub(super) fn new(
        edge_grid_size: f32,
        box_crosses: impl Iterator<Item = EdgeGridAxisRange>,
        columns_taken: Vec<f32>,
    ) -> Self {
        let blocked = box_crosses
            .map(|cross| {
                let start = cross.start - edge_grid_size;
                let end = cross.end + edge_grid_size;
                EdgeGridAxisRange { start, end }
            })
            .collect();

        Self {
            blocked,
            columns_taken,
            edge_grid_size,
        }
    }

    /// Returns whether a column can pass the boxes.
    pub(super) fn is_clear(&self, column: f32) -> bool {
        self.blocked.iter().all(|blocked| {
            column <= blocked.start + COORDINATE_EPSILON
                || column >= blocked.end - COORDINATE_EPSILON
        })
    }

    /// Returns the column past the boxes for each request, parallel to
    /// `requests`.
    ///
    /// Each column adds the least length to its edge, and is `None` when there
    /// is not a clear column within the diagram. Edges that go around the same
    /// side keep their order, so that they nest without crossing.
    pub(super) fn columns_take(&mut self, requests: &[EdgeGridDetourRequest]) -> Vec<Option<f32>> {
        let mut columns = requests
            .iter()
            .map(|request| self.column_take(request))
            .collect::<Vec<_>>();

        [true, false].into_iter().for_each(|is_side_low| {
            let mut request_indices = (0..requests.len())
                .filter(|&index| {
                    columns[index].is_some_and(|column| {
                        (column < requests[index].column_middle()) == is_side_low
                    })
                })
                .collect::<Vec<_>>();
            request_indices.sort_by(|&a, &b| {
                requests[a]
                    .column_middle()
                    .total_cmp(&requests[b].column_middle())
            });
            let mut columns_side = request_indices
                .iter()
                .filter_map(|&index| columns[index])
                .collect::<Vec<_>>();
            columns_side.sort_by(f32::total_cmp);
            request_indices
                .into_iter()
                .zip(columns_side)
                .for_each(|(index, column)| columns[index] = Some(column));
        });

        columns
    }

    /// Returns the column past the boxes that adds the least length to one
    /// edge, and marks the column as used.
    fn column_take(&mut self, request: &EdgeGridDetourRequest) -> Option<f32> {
        let edge_grid_size = self.edge_grid_size;
        let step_count = self.columns_taken.len() + 1;
        let distance_min = edge_grid_size - COORDINATE_EPSILON;
        let length = |column: f32| {
            (column - request.column_low).abs() + (column - request.column_high).abs()
        };

        let column = self
            .blocked
            .iter()
            .flat_map(|blocked| {
                (0..step_count).flat_map(move |step| {
                    let offset = step as f32 * edge_grid_size;
                    [blocked.start - offset, blocked.end + offset]
                })
            })
            // A column at the very edge of the diagram would be clipped.
            .filter(|&column| column >= edge_grid_size && self.is_clear(column))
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
