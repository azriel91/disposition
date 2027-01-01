use disposition_svg_model::{SvgEdgeDescriptionInfo, SvgEdgeInfo, SvgEdgeLabelInfo};
use kurbo::{BezPath, Rect, Shape};

/// Calculates the area that the SVG content is drawn in.
#[derive(Clone, Copy, Debug)]
pub(super) struct SvgContentBoundsCalculator;

impl SvgContentBoundsCalculator {
    /// Returns the smallest rectangle that contains the laid out area, the
    /// edges, and the edge labels and descriptions.
    ///
    /// Edges are routed after layout, so their coordinates may be negative or
    /// exceed the laid out area's size.
    ///
    /// # Parameters
    ///
    /// * `layout_area`: area of the root `taffy` node, e.g. `Rect::new(0.0,
    ///   0.0, 469.0, 138.0)`.
    /// * `svg_edge_infos`: edges, whose focus outlines and halo rails are
    ///   measured.
    /// * `edge_label_infos`: labels at the ends of edges.
    /// * `edge_description_infos`: descriptions beside edges.
    pub(super) fn calculate(
        layout_area: Rect,
        svg_edge_infos: &[SvgEdgeInfo<'_>],
        edge_label_infos: &[SvgEdgeLabelInfo<'_>],
        edge_description_infos: &[SvgEdgeDescriptionInfo<'_>],
    ) -> Rect {
        let edge_rects = svg_edge_infos
            .iter()
            .flat_map(|svg_edge_info| {
                // The focus outline surrounds the edge body and arrow head, and
                // the halo rails may be wider than the outline.
                [
                    &svg_edge_info.locus_path_d,
                    &svg_edge_info.halo_outline_rail_a_path_d,
                    &svg_edge_info.halo_outline_rail_b_path_d,
                ]
            })
            .filter_map(|path_d| Self::path_rect(path_d));

        let edge_label_rects = edge_label_infos
            .iter()
            .flat_map(|edge_label_info| {
                edge_label_info
                    .from_label
                    .iter()
                    .chain(edge_label_info.to_label.iter())
            })
            .filter(|endpoint_info| {
                !endpoint_info.text_spans.is_empty() || !endpoint_info.image_spans.is_empty()
            })
            .map(|endpoint_info| {
                Self::box_rect(
                    endpoint_info.x,
                    endpoint_info.y,
                    endpoint_info.width,
                    endpoint_info.height,
                )
            });

        let edge_description_rects = edge_description_infos
            .iter()
            .filter(|description_info| {
                !description_info.text_spans.is_empty() || !description_info.image_spans.is_empty()
            })
            .map(|description_info| {
                Self::box_rect(
                    description_info.x,
                    description_info.y,
                    description_info.width,
                    description_info.height,
                )
            });

        edge_rects
            .chain(edge_label_rects)
            .chain(edge_description_rects)
            .fold(layout_area, |content_bounds, rect| {
                // Whole pixels keep the content's lines sharp when translated.
                let rect_expanded = rect.expand();
                content_bounds.union(rect_expanded)
            })
    }

    /// Returns the bounding box of an SVG path, if the path draws anything.
    fn path_rect(path_d: &str) -> Option<Rect> {
        let bez_path = BezPath::from_svg(path_d).ok()?;
        if bez_path.elements().is_empty() {
            return None;
        }
        let rect = bez_path.bounding_box();
        Some(rect)
    }

    /// Returns the rectangle of a box from its top left corner and size.
    fn box_rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
        let x0 = f64::from(x);
        let y0 = f64::from(y);
        let x1 = x0 + f64::from(width);
        let y1 = y0 + f64::from(height);
        Rect::new(x0, y0, x1, y1)
    }
}
