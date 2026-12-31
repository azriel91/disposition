use disposition_input_ir_model::EdgeAnimationActive;
use disposition_ir_model::{edge::EdgePathShares, entity::EntityTailwindClasses, node::NodeId};
use disposition_model_common::theme::Css;

use crate::{
    input_to_ir_diagram_mapper::tailwind_focus_mode::TailwindFocusMode,
    taffy_to_svg_elements_mapper::edge_model::{EdgeHaloWindow, EdgePathInfo},
};

/// Parameters to show one edge at a time, for the edges of one edge group that
/// share a path.
pub(in super::super) struct EdgeVisibilityAnimationParams<'f, 'id> {
    /// Tailwind classes that the visibility classes are appended to.
    pub(in super::super) tailwind_classes: &'f mut EntityTailwindClasses<'id>,
    /// CSS that the `@keyframes` rules are appended to.
    pub(in super::super) css: &'f mut Css,
    /// Edges that are drawn along the path of another edge.
    pub(in super::super) edge_path_shares: &'f EdgePathShares<'id>,
    /// Path information of every edge in the edge group.
    pub(in super::super) edge_path_infos: &'f [EdgePathInfo<'f, 'id>],
    /// Animation window of every edge, in the same order as
    /// `edge_path_infos`.
    pub(in super::super) edge_halo_windows: &'f [EdgeHaloWindow],
    /// Duration of the edge group's animation cycle in seconds, e.g. `4.5`.
    pub(in super::super) animation_duration_s: f64,
    /// Whether animations always run, or only when a process step is focused.
    pub(in super::super) edge_animation_active: EdgeAnimationActive,
    /// Whether focus state is selected by CSS or baked into the diagram.
    pub(in super::super) focus_mode: TailwindFocusMode<'f, 'id>,
    /// Process steps that interact over the edge group.
    pub(in super::super) associated_process_steps: &'f [&'f NodeId<'id>],
}
