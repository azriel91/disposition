use disposition_model_common::RankDir;
use disposition_svg_model::SvgNodeInfo;
use disposition_taffy_model::TEXT_LINE_HEIGHT;
use kurbo::{BezPath, Point};

use disposition_ir_model::node::NodeFace;

use crate::EdgeFaceAssigner;

use super::edge_model::EdgeType;

/// Per-endpoint face offset in pixels, applied perpendicular to the
/// face normal (i.e. along the face).
///
/// Positive values shift right / down; negative values shift left / up.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct EdgeFaceOffset {
    /// Pixel offset applied to the "from" node's contact point.
    ///
    /// # Example values
    ///
    /// `0.0` -- edge at the face midpoint.
    /// `-10.0` -- edge shifted 10 px left/up from the face midpoint.
    pub(super) from_offset: f32,
    /// Pixel offset applied to the "to" node's contact point.
    ///
    /// # Example values
    ///
    /// `0.0` -- edge at the face midpoint.
    /// `10.0` -- edge shifted 10 px right/down from the face midpoint.
    pub(super) to_offset: f32,
}

/// Absolute coordinates of a spacer node's entry and exit edges,
/// slicing the spacer in half so that the edge path is perfectly
/// horizontal or vertical while passing through.
///
/// Coordinates are ordered from the from-node towards the to-node:
/// the path enters at `(entry_x, entry_y)` and exits at
/// `(exit_x, exit_y)`.
///
/// # Example values
///
/// Vertical passthrough (ranks stacked top-to-bottom):
///
/// ```text
/// SpacerCoordinates { entry_x: 150.0, entry_y: 200.0,
///                     exit_x:  150.0, exit_y:  205.0 }
/// ```
///
/// Horizontal passthrough (ranks stacked left-to-right):
///
/// ```text
/// SpacerCoordinates { entry_x: 200.0, entry_y: 150.0,
///                     exit_x:  205.0, exit_y:  150.0 }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpacerCoordinates {
    /// X coordinate where the path enters the spacer.
    pub(crate) entry_x: f32,
    /// Y coordinate where the path enters the spacer.
    pub(crate) entry_y: f32,
    /// X coordinate where the path exits the spacer.
    pub(crate) exit_x: f32,
    /// Y coordinate where the path exits the spacer.
    pub(crate) exit_y: f32,
}

/// Represents the connection geometry for an edge endpoint on a node.
/// Either the standard rectangular face, or a circle perimeter point.
#[derive(Clone, Copy, Debug)]
pub(super) enum NodeEdgeGeometry {
    /// Standard rectangular face connection.
    Rect,
    /// Circle connection: the edge should connect to the perimeter of the
    /// circle at the point closest to the other endpoint.
    Circle {
        /// Absolute x of the circle center.
        cx: f32,
        /// Absolute y of the circle center.
        cy: f32,
        /// Radius of the circle.
        radius: f32,
    },
}

// === Constants for edge layout === //

/// Percentage of the node's width to offset the edge's x coordinate
/// from the midpoint of the node.
pub(super) const SELF_LOOP_X_OFFSET_RATIO: f32 = 0.2;
/// Percentage of the node's height to extend the edge vertically.
pub(super) const SELF_LOOP_Y_EXTENSION_RATIO: f32 = 0.2;
/// Percentage of the node's width to curve the edge horizontally
/// outward.
pub(super) const SELF_LOOP_X_EXTENSION_RATIO: f32 = 0.2;
/// Percentage of the node's width/height to curve the edge outward.
pub(super) const CURVE_CONTROL_RATIO: f32 = 0.3;
/// Margin (px) kept between a clamped contact point and the node's own face
/// corner, so the line doesn't touch the exact corner pixel. Matches the
/// existing margin used by `contact_offset_cleared_from_transits` in
/// `svg_edge_infos_builder.rs`.
pub(super) const FACE_CONTACT_MARGIN_PX: f32 = 4.0;

/// Builds SVG bezier curve paths for pass-1 edge layout (zero-offset
/// paths for metadata collection).
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgePathBuilderPass1;

impl EdgePathBuilderPass1 {
    /// Builds the SVG path `d` attribute for an edge between two nodes.
    ///
    /// The path is a curved bezier curve that connects the appropriate faces
    /// of the source and target nodes based on their relative positions.
    ///
    /// This is a convenience wrapper around `build_with_offsets` with zero
    /// offsets.
    pub(super) fn build(
        rank_dir: RankDir,
        from_info: &SvgNodeInfo,
        to_info: &SvgNodeInfo,
        edge_type: EdgeType,
    ) -> BezPath {
        Self::build_with_offsets(
            rank_dir,
            from_info,
            to_info,
            edge_type,
            EdgeFaceOffset::default(),
        )
    }

    /// Builds the SVG path with per-face contact point offsets.
    ///
    /// `face_offset.from_offset` shifts the "from" contact point along
    /// the face (perpendicular to its outward normal). Likewise for
    /// `face_offset.to_offset`.
    fn build_with_offsets(
        rank_dir: RankDir,
        from_info: &SvgNodeInfo,
        to_info: &SvgNodeInfo,
        edge_type: EdgeType,
        face_offset: EdgeFaceOffset,
    ) -> BezPath {
        // Handle self-loop case
        if from_info.node_id == to_info.node_id {
            let face = Self::self_loop_face(rank_dir);
            let default_offset = Self::self_loop_default_offset(from_info, face);
            return Self::self_loop_path_build(
                from_info,
                face,
                edge_type,
                default_offset,
                -default_offset,
            );
        }

        // Determine circle geometry for from/to nodes
        let from_geom = Self::node_edge_geometry(from_info);
        let to_geom = Self::node_edge_geometry(to_info);

        // Determine which faces to use based on relative positions
        let (from_face, to_face) = Self::select_edge_faces(rank_dir, from_info, to_info);

        // Check if from is contained inside to
        let from_contained_in_to = Self::is_node_contained_in(from_info, to_info);
        if from_contained_in_to {
            return Self::build_contained_edge_path(from_info, to_info, CURVE_CONTROL_RATIO);
        }

        // Get base connection points
        let (mut start_x, mut start_y) = Self::get_face_center(from_info, from_face);
        let (mut end_x, mut end_y) = Self::get_face_center(to_info, to_face);

        // Apply face contact offsets (spread edges along the face).
        Self::face_offset_apply(
            &mut start_x,
            &mut start_y,
            from_face,
            face_offset.from_offset,
        );
        Self::face_offset_apply(&mut end_x, &mut end_y, to_face, face_offset.to_offset);

        // If either node has a circle, snap the connection point to the circle
        // perimeter instead of the rectangular face center.
        if let NodeEdgeGeometry::Circle { cx, cy, radius } = from_geom {
            let (sx, sy) = Self::circle_perimeter_point(cx, cy, radius, end_x, end_y);
            start_x = sx;
            start_y = sy;
        }
        if let NodeEdgeGeometry::Circle { cx, cy, radius } = to_geom {
            let (ex, ey) = Self::circle_perimeter_point(cx, cy, radius, start_x, start_y);
            end_x = ex;
            end_y = ey;
        }

        // Build curved path
        Self::build_curved_edge_path(
            start_x,
            start_y,
            end_x,
            end_y,
            from_face,
            to_face,
            CURVE_CONTROL_RATIO,
        )
    }

    /// Returns the (from_face, to_face) that would be selected for an
    /// edge between two nodes, without building the full path.
    ///
    /// For self-loops both faces are the rank-direction face (see
    /// [`Self::self_loop_face`]).
    /// For contained edges both faces are `None` (no face-based offset
    /// applies).
    /// For cycle edges (`is_cycle_edge = true`), clockwise routing faces are
    /// chosen instead of the nearest-face heuristic.
    pub(super) fn faces_select(
        rank_dir: RankDir,
        from_info: &SvgNodeInfo,
        to_info: &SvgNodeInfo,
        is_cycle_edge: bool,
    ) -> Option<(NodeFace, NodeFace)> {
        if from_info.node_id == to_info.node_id {
            // Self-loop: both endpoints touch the same rank-direction face.
            let face = Self::self_loop_face(rank_dir);
            return Some((face, face));
        }
        if Self::is_node_contained_in(from_info, to_info) {
            // Contained edges bypass face-based contact points.
            return None;
        }
        if is_cycle_edge {
            // Cycle edges route clockwise around the outside of the nodes
            // rather than connecting their nearest faces.
            return Some(Self::cycle_edge_faces_select(from_info, to_info));
        }
        Some(Self::select_edge_faces(rank_dir, from_info, to_info))
    }

    /// Selects edge faces for same-rank (cycle) edges, routing clockwise.
    ///
    /// The clockwise routing rule is purely geometric -- it does not depend
    /// on `RankDir`:
    ///
    /// * `from` left of `to` (`dx > 0`): protrude from `from.Top`, turn right
    ///   (east), move, turn right (south) into `to.Top`.
    /// * `from` right of `to` (`dx < 0`): protrude from `from.Bottom`, turn
    ///   right (west), move, turn right (north) into `to.Bottom`.
    /// * `from` directly above `to` (`|dy| > |dx|`, `dy > 0`): protrude from
    ///   `from.Right`, route down the right side, enter `to.Right`.
    /// * `from` directly below `to` (`|dy| > |dx|`, `dy < 0`): protrude from
    ///   `from.Left`, route up the left side, enter `to.Left`.
    pub(super) fn cycle_edge_faces_select(
        from_info: &SvgNodeInfo,
        to_info: &SvgNodeInfo,
    ) -> (NodeFace, NodeFace) {
        let from_center_x = from_info.x + from_info.width / 2.0;
        let to_center_x = to_info.x + to_info.width / 2.0;
        let from_center_y = from_info.y + from_info.height_collapsed / 2.0;
        let to_center_y = to_info.y + to_info.height_collapsed / 2.0;

        let dx = to_center_x - from_center_x;
        let dy = to_center_y - from_center_y;

        if dx.abs() >= dy.abs() {
            // Primarily horizontal relationship.
            if dx > 0.0 {
                // `from` is to the left of `to`:
                // protrude from `from.Top`, arc right above both, enter
                // `to.Top`.
                (NodeFace::Top, NodeFace::Top)
            } else {
                // `from` is to the right of `to` (or same x, dx <= 0):
                // protrude from `from.Bottom`, arc left below both, enter
                // `to.Bottom`.
                (NodeFace::Bottom, NodeFace::Bottom)
            }
        } else {
            // Primarily vertical relationship (same column).
            if dy > 0.0 {
                // `from` is above `to` (smaller y = higher on screen):
                // protrude from `from.Right`, route right side going down,
                // enter `to.Right`.
                (NodeFace::Right, NodeFace::Right)
            } else {
                // `from` is below `to`:
                // protrude from `from.Left`, route left side going up, enter
                // `to.Left`.
                (NodeFace::Left, NodeFace::Left)
            }
        }
    }

    /// Applies a pixel offset along a face.
    ///
    /// For `Left` / `Right` faces the offset shifts vertically.
    /// For `Top` / `Bottom` faces the offset shifts horizontally.
    pub(super) fn face_offset_apply(x: &mut f32, y: &mut f32, face: NodeFace, offset: f32) {
        match face {
            NodeFace::Left | NodeFace::Right => *y += offset,
            NodeFace::Top | NodeFace::Bottom => *x += offset,
        }
    }

    /// Clamps a contact point to stay within the node's own face span,
    /// leaving `FACE_CONTACT_MARGIN_PX` on each side.
    ///
    /// Defends against any offset source (label-based offset, bidirectional
    /// pair offset, collision separation, ...) placing the contact point
    /// outside the node's own rectangle.
    ///
    /// For `Top`/`Bottom` faces this clamps `x` using `node_info.width`; for
    /// `Left`/`Right` faces it clamps `y` using `node_info.height_collapsed`.
    pub(super) fn face_contact_clamp(
        x: &mut f32,
        y: &mut f32,
        face: NodeFace,
        node_info: &SvgNodeInfo,
    ) {
        match face {
            NodeFace::Top | NodeFace::Bottom => {
                let half = (node_info.width / 2.0 - FACE_CONTACT_MARGIN_PX).max(0.0);
                let mid = node_info.x + node_info.width / 2.0;
                *x = x.clamp(mid - half, mid + half);
            }
            NodeFace::Left | NodeFace::Right => {
                let half = (node_info.height_collapsed / 2.0 - FACE_CONTACT_MARGIN_PX).max(0.0);
                let mid = node_info.y + node_info.height_collapsed / 2.0;
                *y = y.clamp(mid - half, mid + half);
            }
        }
    }

    /// Returns the edge connection geometry for a node.
    ///
    /// If the node has a circle, returns `NodeEdgeGeometry::Circle` with
    /// the circle's absolute center and radius. Otherwise returns
    /// `NodeEdgeGeometry::Rect`.
    pub(super) fn node_edge_geometry(node_info: &SvgNodeInfo) -> NodeEdgeGeometry {
        if let Some(ref circle) = node_info.circle {
            NodeEdgeGeometry::Circle {
                cx: node_info.x + circle.cx,
                cy: node_info.y + circle.cy,
                radius: circle.radius,
            }
        } else {
            NodeEdgeGeometry::Rect
        }
    }

    /// Returns the point on a circle's perimeter closest to a target point.
    ///
    /// Given a circle at `(cx, cy)` with `radius`, computes the point on
    /// its perimeter that lies on the line from the center to
    /// `(target_x, target_y)`.
    pub(super) fn circle_perimeter_point(
        cx: f32,
        cy: f32,
        radius: f32,
        target_x: f32,
        target_y: f32,
    ) -> (f32, f32) {
        let dx = target_x - cx;
        let dy = target_y - cy;
        let dist = (dx * dx + dy * dy).sqrt();

        if dist < f32::EPSILON {
            // Target is at the center; default to rightward
            (cx + radius, cy)
        } else {
            let ratio = radius / dist;
            (cx + dx * ratio, cy + dy * ratio)
        }
    }

    /// Returns the face a self-loop edge exits and re-enters for the given
    /// rank direction.
    ///
    /// Matches the `from_face` of `EdgeFaceAssigner::forward_faces`:
    ///
    /// | `RankDir`     | face     |
    /// |---------------|----------|
    /// | `TopToBottom` | `Bottom` |
    /// | `BottomToTop` | `Top`    |
    /// | `LeftToRight` | `Right`  |
    /// | `RightToLeft` | `Left`   |
    pub(super) fn self_loop_face(rank_dir: RankDir) -> NodeFace {
        EdgeFaceAssigner::forward_faces(rank_dir).0
    }

    /// Returns the default contact offset (along the face, from the face
    /// midpoint) for a self-loop on the given face.
    ///
    /// Used for the pass-1 zero-offset path; pass 2 substitutes the computed
    /// face contact offsets.
    pub(super) fn self_loop_default_offset(node_info: &SvgNodeInfo, face: NodeFace) -> f32 {
        let along_dim = match face {
            NodeFace::Top | NodeFace::Bottom => node_info.width,
            NodeFace::Left | NodeFace::Right => node_info.height_collapsed,
        };
        along_dim * SELF_LOOP_X_OFFSET_RATIO
    }

    /// Builds a curved self-loop path on the given node face.
    ///
    /// The loop exits the face at `from_offset` (along the face, relative to
    /// the face midpoint), extends outward along the face's outward normal,
    /// curves across, and re-enters the face at `to_offset`.
    ///
    /// # Parameters
    ///
    /// * `face`: face the loop exits and re-enters, e.g. `NodeFace::Bottom` for
    ///   `RankDir::TopToBottom`.
    /// * `from_offset` / `to_offset`: signed pixel offsets along the face from
    ///   the face midpoint, e.g. `12.0` / `-12.0`.
    pub(super) fn self_loop_path_build(
        node_info: &SvgNodeInfo,
        face: NodeFace,
        edge_type: EdgeType,
        from_offset: f32,
        to_offset: f32,
    ) -> BezPath {
        let (face_center_x, face_center_y) = Self::get_face_center(node_info, face);
        // Unit outward normal of the face.
        let (outward_dx, outward_dy) = Self::get_control_point_offset(face, 1.0);

        // Dimension along the face (loop spread) and perpendicular to it
        // (loop depth).
        let (along_dim, perp_dim) = match face {
            NodeFace::Top | NodeFace::Bottom => (node_info.width, node_info.height_collapsed),
            NodeFace::Left | NodeFace::Right => (node_info.height_collapsed, node_info.width),
        };
        let extension_perp = TEXT_LINE_HEIGHT.max(perp_dim * SELF_LOOP_Y_EXTENSION_RATIO);
        let extension_along = along_dim * SELF_LOOP_X_EXTENSION_RATIO;

        // Composes a point at `along_offset` along the face (relative to the
        // face midpoint) and `perp_offset` outward from the face.
        let point_at = |along_offset: f32, perp_offset: f32| -> Point {
            let mut x = face_center_x;
            let mut y = face_center_y;
            Self::face_offset_apply(&mut x, &mut y, face, along_offset);
            Point::new(
                (x + outward_dx * perp_offset) as f64,
                (y + outward_dy * perp_offset) as f64,
            )
        };

        // Bow the control points outward past the contact offsets, on the
        // side each contact sits on.
        let along_sign = if from_offset >= to_offset { 1.0 } else { -1.0 };

        let start = point_at(from_offset, 0.0);
        let ctrl1 = point_at(
            from_offset + extension_along * 0.5 * along_sign,
            extension_perp,
        );
        let mid = point_at((from_offset + to_offset) * 0.5, extension_perp);
        let ctrl3 = point_at(
            to_offset - extension_along * 0.5 * along_sign,
            extension_perp,
        );
        let end = point_at(to_offset, 0.0);

        // The path runs from the `from` contact to the `to` contact, so the
        // arrow head (placed at the path's final point) sits at the contact
        // appropriate for the edge type:
        //
        // * `Unpaired` / `PairRequest`: arrow at the `to` contact (`end`), so
        //   the path is built `start -> end`.
        // * `PairResponse`: arrow at the `from` contact (`start`), so the path
        //   is built `end -> start`.
        let mut path = BezPath::new();
        match edge_type {
            EdgeType::Unpaired | EdgeType::PairRequest => {
                path.move_to(start);
                path.curve_to(start, ctrl1, mid);
                path.curve_to(mid, ctrl3, end);
            }
            EdgeType::PairResponse => {
                path.move_to(end);
                path.curve_to(end, ctrl3, mid);
                path.curve_to(mid, ctrl1, start);
            }
        }

        path
    }

    /// Builds a path for an edge where the source node is contained inside the
    /// target node.
    pub(super) fn build_contained_edge_path(
        from_info: &SvgNodeInfo,
        to_info: &SvgNodeInfo,
        curve_ratio: f32,
    ) -> BezPath {
        // Start from bottom of from node
        let start_x = from_info.x + from_info.width * 0.5;
        let start_y = from_info.y + from_info.height_collapsed;

        // End at left face of to node
        let end_x = to_info.x;
        let end_y = to_info.y + to_info.height_collapsed * 0.5;

        // Control points: go down, then left, then up
        let ctrl_distance = (start_y - end_y).abs().max(from_info.width) * curve_ratio;

        let ctrl1 = Point::new(start_x as f64, (start_y + ctrl_distance) as f64);
        let ctrl2 = Point::new((end_x - ctrl_distance) as f64, end_y as f64);
        let end = Point::new(end_x as f64, end_y as f64);

        // The path runs from the `from` node to the `to` node.
        let mut path = BezPath::new();
        let start = Point::new(start_x as f64, start_y as f64);
        path.move_to(start);
        path.curve_to(ctrl1, ctrl2, end);

        path
    }

    /// Selects the appropriate faces for connecting two nodes based on their
    /// relative positions, choosing the faces that produce the shortest path.
    pub(super) fn select_edge_faces(
        rank_dir: RankDir,
        from_info: &SvgNodeInfo,
        to_info: &SvgNodeInfo,
    ) -> (NodeFace, NodeFace) {
        let from_center_x = from_info.x + from_info.width / 2.0;
        let from_center_y = from_info.y + from_info.height_collapsed / 2.0;
        let to_center_x = to_info.x + to_info.width / 2.0;
        let to_center_y = to_info.y + to_info.height_collapsed / 2.0;

        let dx = to_center_x - from_center_x;
        let dy = to_center_y - from_center_y;

        // Check for clear horizontal or vertical alignment
        let from_right = from_info.x + from_info.width;
        let to_right = to_info.x + to_info.width;
        let from_bottom = from_info.y + from_info.height_collapsed;
        let to_bottom = to_info.y + to_info.height_collapsed;

        // Node is clearly to the right (no horizontal overlap)
        if from_right < to_info.x {
            if from_bottom < to_info.y {
                // Diagonal: from is above-left of to
                return Self::select_diagonal_faces(
                    rank_dir,
                    NodeFace::Right,
                    NodeFace::Bottom,
                    NodeFace::Left,
                    NodeFace::Top,
                );
            } else if from_info.y > to_bottom {
                // Diagonal: from is below-left of to
                return Self::select_diagonal_faces(
                    rank_dir,
                    NodeFace::Right,
                    NodeFace::Top,
                    NodeFace::Left,
                    NodeFace::Bottom,
                );
            }
            return (NodeFace::Right, NodeFace::Left);
        }

        // Node is clearly to the left (no horizontal overlap)
        if to_right < from_info.x {
            if from_bottom < to_info.y {
                // Diagonal: from is above-right of to
                return Self::select_diagonal_faces(
                    rank_dir,
                    NodeFace::Left,
                    NodeFace::Bottom,
                    NodeFace::Right,
                    NodeFace::Top,
                );
            } else if from_info.y > to_bottom {
                // Diagonal: from is below-right of to
                return Self::select_diagonal_faces(
                    rank_dir,
                    NodeFace::Left,
                    NodeFace::Top,
                    NodeFace::Right,
                    NodeFace::Bottom,
                );
            }
            return (NodeFace::Left, NodeFace::Right);
        }

        // Node is clearly below (no vertical overlap but horizontal overlap)
        if from_bottom < to_info.y {
            return (NodeFace::Bottom, NodeFace::Top);
        }

        // Node is clearly above (no vertical overlap but horizontal overlap)
        if to_bottom < from_info.y {
            return (NodeFace::Top, NodeFace::Bottom);
        }

        // Overlapping nodes -- use primary direction
        if dx.abs() > dy.abs() {
            if dx > 0.0 {
                (NodeFace::Right, NodeFace::Left)
            } else {
                (NodeFace::Left, NodeFace::Right)
            }
        } else if dy > 0.0 {
            (NodeFace::Bottom, NodeFace::Top)
        } else {
            (NodeFace::Top, NodeFace::Bottom)
        }
    }

    /// Selects the best faces for diagonal connections based on the rank
    /// direction.
    fn select_diagonal_faces(
        rank_dir: RankDir,
        from_horiz: NodeFace,
        from_vert: NodeFace,
        to_horiz: NodeFace,
        to_vert: NodeFace,
    ) -> (NodeFace, NodeFace) {
        match rank_dir {
            RankDir::LeftToRight | RankDir::RightToLeft => (from_horiz, to_horiz),
            RankDir::TopToBottom | RankDir::BottomToTop => (from_vert, to_vert),
        }
    }

    /// Gets the center point of a node's face.
    pub(super) fn get_face_center(node_info: &SvgNodeInfo, face: NodeFace) -> (f32, f32) {
        match face {
            NodeFace::Top => (node_info.x + node_info.width / 2.0, node_info.y),
            NodeFace::Bottom => (
                node_info.x + node_info.width / 2.0,
                node_info.y + node_info.height_collapsed,
            ),
            NodeFace::Left => (node_info.x, node_info.y + node_info.height_collapsed / 2.0),
            NodeFace::Right => (
                node_info.x + node_info.width,
                node_info.y + node_info.height_collapsed / 2.0,
            ),
        }
    }

    /// Checks if a node is geometrically contained within another node.
    pub(super) fn is_node_contained_in(inner: &SvgNodeInfo, outer: &SvgNodeInfo) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.width <= outer.x + outer.width
            && inner.y + inner.height_collapsed <= outer.y + outer.height_collapsed
    }

    /// Builds a curved bezier path between two points with control points
    /// based on the faces being connected.
    pub(super) fn build_curved_edge_path(
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        from_face: NodeFace,
        to_face: NodeFace,
        curve_ratio: f32,
    ) -> BezPath {
        Self::build_curved_edge_path_with_stubs(
            start_x,
            start_y,
            end_x,
            end_y,
            from_face,
            to_face,
            curve_ratio,
            0.0,
            0.0,
        )
    }

    /// Builds a curved bezier path between two points with control points
    /// based on the faces being connected, with an optional straight stub
    /// leg at each endpoint before the curve begins.
    ///
    /// `from_stub_len`/`to_stub_len` extend a straight segment outward from
    /// `(start_x, start_y)`/`(end_x, end_y)` along the face's outward normal
    /// before the curved segment, so the path travels through a node's
    /// envelope (e.g. past its edge-label region) rather than curving away
    /// immediately. `0.0` reproduces [`Self::build_curved_edge_path`]'s
    /// output exactly -- used by direct-curvature edges (see
    /// `EdgePathBuilderPass2::build`'s `DirectCurved` branch), every other
    /// call site passes `0.0` for both.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_curved_edge_path_with_stubs(
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        from_face: NodeFace,
        to_face: NodeFace,
        curve_ratio: f32,
        from_stub_len: f32,
        to_stub_len: f32,
    ) -> BezPath {
        let (from_stub_dx, from_stub_dy) = Self::get_control_point_offset(from_face, from_stub_len);
        let (to_stub_dx, to_stub_dy) = Self::get_control_point_offset(to_face, to_stub_len);
        let stub_start_x = start_x + from_stub_dx;
        let stub_start_y = start_y + from_stub_dy;
        let stub_end_x = end_x + to_stub_dx;
        let stub_end_y = end_y + to_stub_dy;

        let dx = stub_end_x - stub_start_x;
        let dy = stub_end_y - stub_start_y;
        let distance = (dx * dx + dy * dy).sqrt();
        let ctrl_distance = distance * curve_ratio;

        // Calculate control points based on face directions
        let start = Point::new(start_x as f64, start_y as f64);
        let stub_start = Point::new(stub_start_x as f64, stub_start_y as f64);
        let (ctrl1_x, ctrl1_y) = Self::get_control_point_offset(from_face, ctrl_distance);
        let (ctrl2_x, ctrl2_y) = Self::get_control_point_offset(to_face, ctrl_distance);
        let ctrl1 = Point::new(
            (stub_start_x + ctrl1_x) as f64,
            (stub_start_y + ctrl1_y) as f64,
        );
        let ctrl2 = Point::new((stub_end_x + ctrl2_x) as f64, (stub_end_y + ctrl2_y) as f64);
        let stub_end = Point::new(stub_end_x as f64, stub_end_y as f64);
        let end = Point::new(end_x as f64, end_y as f64);

        // The path runs from the `from` node to the `to` node.
        let mut path = BezPath::new();
        path.move_to(start);
        if from_stub_len != 0.0 {
            path.line_to(stub_start);
        }
        path.curve_to(ctrl1, ctrl2, stub_end);
        if to_stub_len != 0.0 {
            path.line_to(end);
        }

        path
    }

    /// Builds a straight-line edge path directly from the `from` node to the
    /// `to` node, with an optional straight stub leg at each endpoint
    /// extended outward along the face's outward normal before the direct
    /// segment.
    ///
    /// Used by [`EdgeCurvature::DirectStraight`], which bypasses edge spacers
    /// entirely. `from_stub_len`/`to_stub_len` of `0.0` draws the segment
    /// directly between `(start_x, start_y)` and `(end_x, end_y)` with no
    /// stub -- see [`Self::build_curved_edge_path_with_stubs`] for why this
    /// exists.
    ///
    /// [`EdgeCurvature::DirectStraight`]:
    /// disposition_model_common::edge::EdgeCurvature::DirectStraight
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_straight_edge_path_with_stubs(
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        from_face: NodeFace,
        to_face: NodeFace,
        from_stub_len: f32,
        to_stub_len: f32,
    ) -> BezPath {
        let (from_stub_dx, from_stub_dy) = Self::get_control_point_offset(from_face, from_stub_len);
        let (to_stub_dx, to_stub_dy) = Self::get_control_point_offset(to_face, to_stub_len);
        let stub_start = Point::new(
            (start_x + from_stub_dx) as f64,
            (start_y + from_stub_dy) as f64,
        );
        let stub_end = Point::new((end_x + to_stub_dx) as f64, (end_y + to_stub_dy) as f64);
        let start = Point::new(start_x as f64, start_y as f64);
        let end = Point::new(end_x as f64, end_y as f64);

        let mut path = BezPath::new();
        path.move_to(start);
        if from_stub_len != 0.0 {
            path.line_to(stub_start);
        }
        path.line_to(stub_end);
        if to_stub_len != 0.0 {
            path.line_to(end);
        }

        path
    }

    /// Builds a straight-line edge path that bends through a single
    /// intermediate waypoint -- the owning edge's own description box
    /// contact.
    ///
    /// Used by [`EdgeCurvature::DirectStraight`] when the edge owns an
    /// `edge_description_container` leaf: unlike
    /// [`Self::build_straight_edge_path_with_stubs`], which draws directly
    /// between the two node faces, this path also visits the waypoint's entry
    /// and exit points in between, so it visibly passes through/beside the
    /// description box. Mirrors how [`EdgeCurvature::DirectCurved`] reuses
    /// `EdgePathBuilderPass2Curve::build_spacer_edge_path` for the same
    /// purpose.
    ///
    /// # Example values
    ///
    /// `start = (100.0, 50.0)`, `waypoint = SpacerCoordinates { entry_x:
    /// 150.0, entry_y: 120.0, exit_x: 150.0, exit_y: 140.0 }`, `end = (100.0,
    /// 300.0)` produces a 4-point polyline `(100,50) -> (150,120) ->
    /// (150,140) -> (100,300)`.
    ///
    /// [`EdgeCurvature::DirectStraight`]:
    /// disposition_model_common::edge::EdgeCurvature::DirectStraight
    /// [`EdgeCurvature::DirectCurved`]:
    /// disposition_model_common::edge::EdgeCurvature::DirectCurved
    pub(super) fn build_straight_edge_path_via_waypoint(
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        waypoint: SpacerCoordinates,
    ) -> BezPath {
        let mut path = BezPath::new();
        path.move_to(Point::new(start_x as f64, start_y as f64));
        path.line_to(Point::new(waypoint.entry_x as f64, waypoint.entry_y as f64));
        path.line_to(Point::new(waypoint.exit_x as f64, waypoint.exit_y as f64));
        path.line_to(Point::new(end_x as f64, end_y as f64));
        path
    }

    /// Gets the control point offset direction based on the face.
    pub(super) fn get_control_point_offset(face: NodeFace, distance: f32) -> (f32, f32) {
        match face {
            NodeFace::Top => (0.0, -distance),
            NodeFace::Bottom => (0.0, distance),
            NodeFace::Left => (-distance, 0.0),
            NodeFace::Right => (distance, 0.0),
        }
    }

    /// Reduces the number of turns in a multi-spacer path by snapping
    /// "notch" spacers onto a neighbouring turn's cross-axis coordinate, so
    /// their routing legs merge instead of forcing an extra in-then-out jog.
    ///
    /// Used by both `EdgeCurvature::Orthogonal`
    /// (`EdgePathBuilderPass2Ortho::build_spacer_edge_path`) and
    /// `EdgeCurvature::Curved`
    /// (`EdgePathBuilderPass2Curve::build_spacer_edge_path`), so a notch is
    /// removed the same way regardless of which curvature draws the segments
    /// between the (now-collinear) spacers.
    ///
    /// # The optimisation
    ///
    /// An edge that threads through spacers at several ranks draws a staircase:
    /// it turns at each spacer's cross-axis coordinate (x for `Top`/`Bottom`
    /// flow, y for `Left`/`Right`). When the spacer coordinates are not
    /// monotonic, this produces unnecessary back-and-forth. If a spacer is at
    /// or inside **both** its neighbours along the bulge direction (a notch
    /// toward the chord), the edge can pass that spacer's rank at the
    /// neighbouring turn's coordinate -- overshooting the notch outward,
    /// which stays clear of the nodes the spacer routes around -- removing
    /// two turns.
    ///
    /// For example, with cross coordinates `[x0, x1, x2, x3]` where
    /// `x0 < x2 < x3 < x1`, the path turns only at `x1` and `x3`: it descends
    /// through ranks 0-1 at `x1` and ranks 2-3 at `x3`, instead of jogging to
    /// every coordinate.
    ///
    /// Clean monotonic staircases are left unchanged: no spacer there is inside
    /// both neighbours, so nothing is snapped and the path is byte-for-byte
    /// identical.
    ///
    /// "Out" -- the clear side an edge may overshoot toward -- is the
    /// **greater** cross-axis coordinate (greater x for `Top`/`Bottom`
    /// flow, greater y for `Left`/`Right` flow). A spacer that is at or
    /// inside **both** its kept neighbours (a notch dipping toward the
    /// smaller-coordinate side) is dropped and passed at the neighbouring
    /// turn's coordinate. The edge's from/to contacts bound the ends. Clean
    /// monotonic staircases (no spacer inside both neighbours) are left
    /// untouched.
    pub(super) fn spacers_turn_minimize(
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        from_face: NodeFace,
        to_face: NodeFace,
        spacers: &[SpacerCoordinates],
    ) -> Vec<SpacerCoordinates> {
        let from_is_vertical = matches!(from_face, NodeFace::Top | NodeFace::Bottom);
        let to_is_vertical = matches!(to_face, NodeFace::Top | NodeFace::Bottom);

        // Only straight rank-aligned flows (both faces on the same axis) form
        // the spacer staircase this optimises. L-shaped / cycle pairs are left
        // untouched.
        if spacers.len() < 2 || from_is_vertical != to_is_vertical {
            return spacers.to_vec();
        }
        let is_vertical = from_is_vertical;
        let n = spacers.len();

        // Cross-axis coordinate (the one that turns) of a spacer and the
        // bounding contacts.
        let cross_of = |spacer: &SpacerCoordinates| -> f32 {
            if is_vertical {
                spacer.entry_x
            } else {
                spacer.entry_y
            }
        };
        let (start_cross, end_cross) = if is_vertical {
            (start_x, end_x)
        } else {
            (start_y, end_y)
        };

        let cross: Vec<f32> = spacers.iter().map(cross_of).collect();

        // Iteratively drop notch spacers: a spacer at or inside both kept
        // neighbours (toward the smaller-coordinate side), and strictly inside
        // at least one, can be passed at the neighbouring turn coordinate.
        let mut kept = vec![true; n];
        loop {
            let mut removed_any = false;
            for r in 0..n {
                if !kept[r] {
                    continue;
                }
                let prev_cross = (0..r)
                    .rev()
                    .find(|&i| kept[i])
                    .map_or(start_cross, |i| cross[i]);
                let next_cross = ((r + 1)..n)
                    .find(|&i| kept[i])
                    .map_or(end_cross, |i| cross[i]);

                let inside_prev = cross[r] <= prev_cross + 1e-3;
                let inside_next = cross[r] <= next_cross + 1e-3;
                let strictly_inside = cross[r] < prev_cross - 1e-3 || cross[r] < next_cross - 1e-3;
                if inside_prev && inside_next && strictly_inside {
                    kept[r] = false;
                    removed_any = true;
                }
            }
            if !removed_any {
                break;
            }
        }

        // Snap each dropped spacer's cross-axis coordinate to the next kept
        // turn (or the to-node contact), so its leg merges with that
        // turn's leg.
        let mut result = spacers.to_vec();
        for r in 0..n {
            if kept[r] {
                continue;
            }
            let snap_cross = ((r + 1)..n)
                .find(|&i| kept[i])
                .map_or(end_cross, |i| cross[i]);
            if is_vertical {
                result[r].entry_x = snap_cross;
                result[r].exit_x = snap_cross;
            } else {
                result[r].entry_y = snap_cross;
                result[r].exit_y = snap_cross;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use disposition_ir_model::node::NodeFace;

    use super::{EdgePathBuilderPass1, SpacerCoordinates};

    /// A vertical-passthrough spacer at cross coordinate `cross_x` and main
    /// (rank-flow) coordinate `main_y`, as inserted for `TopToBottom` flow.
    fn vertical_spacer(cross_x: f32, main_y: f32) -> SpacerCoordinates {
        SpacerCoordinates {
            entry_x: cross_x,
            entry_y: main_y,
            exit_x: cross_x,
            exit_y: main_y + 5.0,
        }
    }

    #[test]
    fn turn_minimize_skips_interior_notch_spacers() {
        // Cross x-order rank0 < rank2 < rank3 < rank1 (10 < 40 < 70 < 100).
        // The from-node is at x=80 and the to-node at x=50, so dipping left to
        // rank0 (x=10) and rank2 (x=40) is wasteful: pass them at the next kept
        // turn instead. Expect turns only at rank1 (100) and rank3 (70).
        let spacers = vec![
            vertical_spacer(10.0, 100.0),
            vertical_spacer(100.0, 200.0),
            vertical_spacer(40.0, 300.0),
            vertical_spacer(70.0, 400.0),
        ];
        let result = EdgePathBuilderPass1::spacers_turn_minimize(
            80.0,
            0.0,
            50.0,
            500.0,
            NodeFace::Bottom,
            NodeFace::Top,
            &spacers,
        );
        let cross: Vec<f32> = result.iter().map(|spacer| spacer.entry_x).collect();
        assert_eq!(cross, vec![100.0, 100.0, 70.0, 70.0]);
        // Both spacer boundaries are snapped so the pass-through stays
        // straight.
        let exit: Vec<f32> = result.iter().map(|spacer| spacer.exit_x).collect();
        assert_eq!(exit, vec![100.0, 100.0, 70.0, 70.0]);
    }

    #[test]
    fn turn_minimize_leaves_monotonic_staircase_unchanged() {
        // A clean increasing staircase has no spacer inside both neighbours, so
        // nothing is snapped -- the path is unchanged (no overshoot).
        let spacers = vec![
            vertical_spacer(10.0, 100.0),
            vertical_spacer(20.0, 200.0),
            vertical_spacer(30.0, 300.0),
            vertical_spacer(40.0, 400.0),
        ];
        let result = EdgePathBuilderPass1::spacers_turn_minimize(
            5.0,
            0.0,
            45.0,
            500.0,
            NodeFace::Bottom,
            NodeFace::Top,
            &spacers,
        );
        let cross: Vec<f32> = result.iter().map(|spacer| spacer.entry_x).collect();
        assert_eq!(cross, vec![10.0, 20.0, 30.0, 40.0]);
    }

    #[test]
    fn turn_minimize_horizontal_flow_uses_y_axis() {
        // Left/Right flow turns on the y axis. Same notch pattern on y.
        let spacers = vec![
            SpacerCoordinates {
                entry_x: 100.0,
                entry_y: 10.0,
                exit_x: 105.0,
                exit_y: 10.0,
            },
            SpacerCoordinates {
                entry_x: 200.0,
                entry_y: 100.0,
                exit_x: 205.0,
                exit_y: 100.0,
            },
            SpacerCoordinates {
                entry_x: 300.0,
                entry_y: 40.0,
                exit_x: 305.0,
                exit_y: 40.0,
            },
            SpacerCoordinates {
                entry_x: 400.0,
                entry_y: 70.0,
                exit_x: 405.0,
                exit_y: 70.0,
            },
        ];
        let result = EdgePathBuilderPass1::spacers_turn_minimize(
            0.0,
            80.0,
            500.0,
            50.0,
            NodeFace::Right,
            NodeFace::Left,
            &spacers,
        );
        let cross: Vec<f32> = result.iter().map(|spacer| spacer.entry_y).collect();
        assert_eq!(cross, vec![100.0, 100.0, 70.0, 70.0]);
    }
}
