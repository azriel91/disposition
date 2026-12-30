/// A stretch along the cross axis or the rank axis.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeGridAxisRange {
    /// Smallest coordinate of the stretch, e.g. `26.0`.
    pub(super) start: f32,
    /// Largest coordinate of the stretch, e.g. `66.0`.
    pub(super) end: f32,
}

impl EdgeGridAxisRange {
    /// Returns the pixels between the start and the end.
    pub(super) fn length(self) -> f32 {
        self.end - self.start
    }

    /// Returns the smallest stretch that covers both stretches.
    pub(super) fn union(self, other: Self) -> Self {
        let start = self.start.min(other.start);
        let end = self.end.max(other.end);
        Self { start, end }
    }

    /// Returns whether the two stretches share more than an end point.
    pub(super) fn overlaps(self, other: Self) -> bool {
        self.start < other.end && self.end > other.start
    }
}
