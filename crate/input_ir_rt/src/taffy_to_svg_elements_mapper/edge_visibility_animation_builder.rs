use std::fmt::Write;

use disposition_input_ir_model::EdgeAnimationActive;
use disposition_ir_model::{entity::EntityTailwindClasses, node::NodeId};
use disposition_model_common::{theme::Css, Id};

use crate::{
    input_to_ir_diagram_mapper::tailwind_focus_mode::TailwindFocusMode,
    taffy_to_svg_elements_mapper::{EdgeAnimationCalculator, SvgEdgeInfosBuilder},
};

use self::edge_visibility_animation_params::EdgeVisibilityAnimationParams;

pub(super) mod edge_visibility_animation_params;

/// Hides the elements of an edge group's interaction edges that share a path,
/// so that one edge is shown at a time.
///
/// The edge, its labels, and its description use the edge's tailwind classes,
/// so one class on the edge hides all of them.
///
/// `clip-path` is animated instead of `visibility`, because the theme hides
/// edges with the `invisible` class, and a `visibility` animation overrides the
/// class.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeVisibilityAnimationBuilder;

impl EdgeVisibilityAnimationBuilder {
    /// `clip-path` value that hides an element.
    const CLIP_PATH_HIDDEN: &'static str = "inset(100%)";

    /// Appends the visibility classes and `@keyframes` for the edges of an edge
    /// group that share a path.
    ///
    /// An edge is shown from the start of its animation window until the start
    /// of the window of the next edge that shares the path, wrapping around
    /// the end of the cycle.
    pub(super) fn build<'f, 'id>(params: EdgeVisibilityAnimationParams<'f, 'id>) {
        let EdgeVisibilityAnimationParams {
            tailwind_classes,
            css,
            edge_path_shares,
            edge_path_infos,
            edge_halo_windows,
            animation_duration_s,
            edge_animation_active,
            focus_mode,
            associated_process_steps,
        } = params;

        edge_path_infos.iter().for_each(|edge_path_info_leader| {
            let edge_id_leader = &edge_path_info_leader.edge_id;
            let edge_indices = edge_path_infos
                .iter()
                .enumerate()
                .filter(|(_, edge_path_info)| {
                    edge_path_info.edge_id == *edge_id_leader
                        || edge_path_shares.get(&edge_path_info.edge_id) == Some(edge_id_leader)
                })
                .map(|(edge_index, _)| edge_index)
                .collect::<Vec<usize>>();
            if edge_path_shares.is_follower(edge_id_leader) || edge_indices.len() < 2 {
                return;
            }

            edge_indices
                .iter()
                .enumerate()
                .for_each(|(member_index, &edge_index)| {
                    let edge_index_next = edge_indices[(member_index + 1) % edge_indices.len()];
                    let visible_from_pct = edge_halo_windows[edge_index].start_pct;
                    let visible_until_pct = edge_halo_windows[edge_index_next].start_pct;

                    let edge_id = &edge_path_infos[edge_index].edge_id;
                    let edge_id_with_hyphens = edge_id.as_str().replace('_', "-");
                    let animation_name = format!("{edge_id_with_hyphens}--visibility");

                    let is_follower = edge_path_shares.is_follower(edge_id);
                    let classes = Self::classes_build(
                        &animation_name,
                        animation_duration_s,
                        is_follower,
                        edge_animation_active,
                        focus_mode,
                        associated_process_steps,
                    );
                    Self::classes_append(tailwind_classes, edge_id.clone().into_inner(), classes);

                    let keyframe_css = Self::keyframe_css_build(
                        &animation_name,
                        visible_from_pct,
                        visible_until_pct,
                    );
                    Self::css_append(css, &keyframe_css);
                });
        });
    }

    /// Returns the tailwind classes that show and hide one edge.
    ///
    /// Followers are hidden while the animation isn't running, so that only
    /// the leader is shown.
    fn classes_build<'id>(
        animation_name: &str,
        animation_duration_s: f64,
        is_follower: bool,
        edge_animation_active: EdgeAnimationActive,
        focus_mode: TailwindFocusMode<'_, 'id>,
        associated_process_steps: &[&NodeId<'id>],
    ) -> String {
        let animation_duration = EdgeAnimationCalculator::format_duration(animation_duration_s);
        let animate_class =
            format!("animate-[{animation_name}_{animation_duration}s_step-end_infinite]");
        let hidden_class = is_follower.then(|| {
            let clip_path_hidden = Self::CLIP_PATH_HIDDEN;
            format!("[clip-path:{clip_path_hidden}]")
        });

        let animate_classes = match edge_animation_active {
            EdgeAnimationActive::Always => vec![animate_class],
            EdgeAnimationActive::OnProcessStepFocus => match focus_mode {
                TailwindFocusMode::Interactive => associated_process_steps
                    .iter()
                    .map(|process_step_id| {
                        format!("group-has-[#{process_step_id}:focus-within]:{animate_class}")
                    })
                    .collect(),
                TailwindFocusMode::Baked { .. } => {
                    let is_step_associated = SvgEdgeInfosBuilder::focus_baked_step_associated(
                        focus_mode,
                        associated_process_steps,
                    );
                    is_step_associated
                        .then_some(animate_class)
                        .into_iter()
                        .collect()
                }
            },
        };

        hidden_class
            .into_iter()
            .chain(animate_classes)
            .collect::<Vec<String>>()
            .join("\n")
    }

    /// Appends `classes` to the tailwind classes of an entity.
    fn classes_append<'id>(
        tailwind_classes: &mut EntityTailwindClasses<'id>,
        entity_id: Id<'id>,
        classes: String,
    ) {
        let existing = tailwind_classes
            .get(&entity_id)
            .cloned()
            .unwrap_or_default();
        let combined = if existing.is_empty() {
            classes
        } else {
            format!("{existing}\n{classes}")
        };
        tailwind_classes.insert(entity_id, combined);
    }

    /// Returns the `@keyframes` rule that shows an edge during
    /// `[visible_from_pct, visible_until_pct)` of the cycle.
    ///
    /// The interval wraps around the end of the cycle when `visible_from_pct`
    /// is greater than `visible_until_pct`. The animation uses a `step-end`
    /// timing function, so each keyframe's value holds until the next keyframe.
    fn keyframe_css_build(
        animation_name: &str,
        visible_from_pct: f64,
        visible_until_pct: f64,
    ) -> String {
        let is_visible_at_cycle_start = visible_from_pct <= 0.0
            || (visible_from_pct > visible_until_pct && visible_until_pct > 0.0);
        let mut stops = vec![(visible_from_pct, true), (visible_until_pct, false)];
        if visible_from_pct > 0.0 && visible_until_pct > 0.0 {
            stops.push((0.0, is_visible_at_cycle_start));
        }
        stops.sort_by(|(pct_a, _), (pct_b, _)| pct_a.total_cmp(pct_b));
        stops.push((100.0, is_visible_at_cycle_start));

        let mut keyframe_css = format!("@keyframes {animation_name} {{ ");
        stops.into_iter().for_each(|(pct, is_visible)| {
            let clip_path = if is_visible {
                "none"
            } else {
                Self::CLIP_PATH_HIDDEN
            };
            let _ = write!(keyframe_css, "{pct:.1}% {{ clip-path: {clip_path}; }} ");
        });
        keyframe_css.push_str("}\n");
        keyframe_css
    }

    /// Appends a `@keyframes` rule to the diagram's CSS.
    fn css_append(css: &mut Css, keyframe_css: &str) {
        if !css.is_empty() {
            css.push('\n');
        }
        css.push_str(keyframe_css);
    }
}
