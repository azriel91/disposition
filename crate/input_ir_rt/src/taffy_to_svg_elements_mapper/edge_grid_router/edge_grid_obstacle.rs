/// A node or description that description boxes are not moved over.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct EdgeGridObstacle {
    /// Left of the obstacle, e.g. `26.0`.
    pub(in super::super) x: f32,
    /// Top of the obstacle, e.g. `26.0`.
    pub(in super::super) y: f32,
    /// Width of the obstacle, e.g. `40.0`.
    pub(in super::super) width: f32,
    /// Height of the obstacle, e.g. `40.0`.
    pub(in super::super) height: f32,
}
