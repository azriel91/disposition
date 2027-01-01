use serde::{Deserialize, Serialize};

/// Translation and scale applied to all SVG content, so that content drawn
/// outside the laid out area is visible.
///
/// A point `(x, y)` in the coordinates of the other `SvgElements` fields is
/// drawn at `(x * scale + translate_x, y * scale + translate_y)` on the SVG
/// canvas.
///
/// # Example values
///
/// ```rust,ignore
/// SvgContentTransform { translate_x: 0.0, translate_y: 62.0, scale: 1.0 }
/// ```
#[cfg_attr(
    all(feature = "schemars", not(feature = "test")),
    derive(schemars::JsonSchema)
)]
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct SvgContentTransform {
    /// Number of pixels the content is moved rightwards, e.g. `43.0`.
    pub translate_x: f32,
    /// Number of pixels the content is moved downwards, e.g. `62.0`.
    pub translate_y: f32,
    /// Factor the content is resized by before it is moved, e.g. `0.66`.
    pub scale: f32,
}

impl SvgContentTransform {
    /// Transform that draws content at its laid out coordinates.
    pub const IDENTITY: Self = Self {
        translate_x: 0.0,
        translate_y: 0.0,
        scale: 1.0,
    };

    /// Returns whether content is drawn at its laid out coordinates.
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }
}

impl Default for SvgContentTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}
