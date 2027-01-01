use disposition_svg_model::SvgContentTransform;
use disposition_taffy_model::Dimension;
use kurbo::Rect;

/// Size of the SVG canvas, and where the content is placed on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SvgCanvas {
    /// Width of the SVG canvas, e.g. `469.0`.
    pub(super) width: f32,
    /// Height of the SVG canvas, e.g. `210.0`.
    pub(super) height: f32,
    /// Translation and scale that place the content on the canvas.
    pub(super) content_transform: SvgContentTransform,
}

impl SvgCanvas {
    /// Returns a canvas that shows all of the content, within the diagram's
    /// dimension.
    ///
    /// The canvas is the size of the content. When the content is larger than
    /// the dimension, the content and canvas are scaled down by the same factor
    /// to fit.
    ///
    /// # Parameters
    ///
    /// * `content_bounds`: area that the content is drawn in, e.g.
    ///   `Rect::new(0.0, -62.0, 469.0, 147.0)`.
    /// * `dimension`: maximum size of the diagram, e.g. `Dimension::NoLimit`.
    pub(super) fn fit(content_bounds: Rect, dimension: Dimension) -> Self {
        let content_width = content_bounds.width() as f32;
        let content_height = content_bounds.height() as f32;
        // `Dimension::NoLimit` has an infinite width and height.
        let scale_width = dimension.width() / content_width;
        let scale_height = dimension.height() / content_height;
        let scale = scale_width.min(scale_height).min(1.0);

        // `0.0 -` instead of negation, so that `-0.0` is not written to the
        // SVG.
        let translate_x = (0.0 - content_bounds.x0 as f32) * scale;
        let translate_y = (0.0 - content_bounds.y0 as f32) * scale;
        let content_transform = SvgContentTransform {
            translate_x,
            translate_y,
            scale,
        };

        let width = content_width * scale;
        let height = content_height * scale;

        Self {
            width,
            height,
            content_transform,
        }
    }
}
