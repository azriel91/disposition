use disposition_input_ir_model::EdgeAnimationActive;
use disposition_ir_model::{
    entity::EntityType,
    node::{NodeInbuilt, NodeShape, NodeShapeRect},
    IrDiagram,
};
use disposition_svg_model::{EdgeRoutingDiagnostics, SvgElements};
use disposition_taffy_model::TaffyNodeMappings;
use kurbo::Rect;

use crate::input_to_ir_diagram_mapper::tailwind_focus_mode::TailwindFocusMode;

use self::svg_edge_infos_builder::SvgEdgeInfosBuilt;

/// Re-exported at `pub(crate)` (rather than only the private `use self::...`
/// below) so `ir_to_taffy_builder::edge_description_builder` -- a sibling
/// module, not a descendant of this one -- can reuse
/// `rank_dir_same_rank_rotate` to choose which side of an edge
/// description's halo-clearance margin to apply, keeping that mapping in
/// sync with this module's routing-pullback mapping.
pub(crate) use self::edge_spacer_coordinates_calculator::EdgeSpacerCoordinatesCalculator;

use self::{
    arrow_head_builder::ArrowHeadBuilder,
    edge_animation_calculator::EdgeAnimationCalculator,
    edge_path_builder_pass_1::EdgePathBuilderPass1,
    edge_path_builder_pass_2::{
        edge_path_builder_pass_2_ortho::EdgePathBuilderPass2Ortho, EdgePathBuilderPass2,
    },
    edge_path_locus_calculator::EdgePathLocusCalculator,
    edge_path_share_builder::EdgePathShareBuilder,
    node_id_to_svg_process_info::NodeIdToSvgProcessInfo,
    process_step_graph_edges_builder::ProcessStepGraphEdgesBuilder,
    process_step_heights::ProcessStepsHeight,
    process_step_heights_calculator::ProcessStepHeightsCalculator,
    spacer_coordinates_resolver::SpacerCoordinatesResolver,
    string_char_replacer::StringCharReplacer,
    svg_canvas::SvgCanvas,
    svg_connector_translate_classes_builder::SvgConnectorTranslateClassesBuilder,
    svg_content_bounds_calculator::SvgContentBoundsCalculator,
    svg_edge_descriptions_builder::SvgEdgeDescriptionsBuilder,
    svg_edge_infos_builder::SvgEdgeInfosBuilder,
    svg_edge_labels_builder::SvgEdgeLabelsBuilder,
    svg_node_build_context::{SvgNodeInfoBuildContext, SvgProcessInfoBuildContext},
    svg_node_info_builder::SvgNodeInfoBuilder,
    svg_node_info_by_node_id::SvgNodeInfoByNodeId,
    svg_node_rect_path_builder::SvgNodeRectPathBuilder,
    svg_node_translate_classes_builder::SvgNodeTranslateClassesBuilder,
    svg_process_info_builder::SvgProcessInfoBuilder,
};

mod arrow_head_builder;
mod edge_animation_calculator;
mod edge_face_contact_tracker;
mod edge_grid_router;
mod edge_halo_outline_calculator;
mod edge_model;
mod edge_path_builder_pass_1;
mod edge_path_builder_pass_2;
mod edge_path_locus_calculator;
mod edge_path_share_builder;
mod edge_spacer_coordinates_calculator;
mod edge_visibility_animation_builder;
mod node_id_to_svg_process_info;
mod ortho_protrusion_calculator;
mod process_step_graph_edges_builder;
mod process_step_heights;
mod process_step_heights_calculator;
mod spacer_coordinates_resolver;
mod string_char_replacer;
mod svg_canvas;
mod svg_connector_translate_classes_builder;
mod svg_content_bounds_calculator;
mod svg_edge_descriptions_builder;
mod svg_edge_infos_builder;
mod svg_edge_labels_builder;
mod svg_node_build_context;
mod svg_node_info_builder;
mod svg_node_info_by_node_id;
mod svg_node_rect_path_builder;
mod svg_node_translate_classes_builder;
mod svg_process_info_builder;

/// Maps the IR diagram and `TaffyNodeMappings` to SVG elements.
///
/// These include nodes with simple coordinates and edges.
#[derive(Clone, Copy, Debug)]
pub struct TaffyToSvgElementsMapper;

/// The SVG elements plus the edge-routing diagnostics produced alongside
/// them.
///
/// Both are produced during the same mapping pass, but kept as separate
/// values so the `SvgElements` output stays focused on render data and the
/// diagnostics can be surfaced independently.
#[derive(Clone, Debug, PartialEq)]
pub struct TaffyToSvgElementsOutcome<'id> {
    /// The SVG elements for rendering.
    pub svg_elements: SvgElements<'id>,
    /// Diagnostic snapshot of the edge-routing calculation.
    pub edge_routing_diagnostics: EdgeRoutingDiagnostics<'id>,
}

impl TaffyToSvgElementsMapper {
    /// Maps the IR diagram and `TaffyNodeMappings` to SVG elements.
    pub fn map<'id>(
        ir_diagram: &IrDiagram<'id>,
        taffy_node_mappings: &TaffyNodeMappings<'id>,
        edge_animation_active: EdgeAnimationActive,
    ) -> SvgElements<'id> {
        Self::map_with_focus(
            ir_diagram,
            taffy_node_mappings,
            edge_animation_active,
            TailwindFocusMode::Interactive,
        )
        .svg_elements
    }

    /// Maps the IR diagram and `TaffyNodeMappings` to SVG elements together
    /// with the edge-routing diagnostics produced alongside them.
    ///
    /// Like [`Self::map`] but also returns the
    /// [`EdgeRoutingDiagnostics`](disposition_svg_model::EdgeRoutingDiagnostics)
    /// captured during edge routing.
    pub fn map_with_diagnostics<'id>(
        ir_diagram: &IrDiagram<'id>,
        taffy_node_mappings: &TaffyNodeMappings<'id>,
        edge_animation_active: EdgeAnimationActive,
    ) -> TaffyToSvgElementsOutcome<'id> {
        Self::map_with_focus(
            ir_diagram,
            taffy_node_mappings,
            edge_animation_active,
            TailwindFocusMode::Interactive,
        )
    }

    /// Maps the IR diagram and `TaffyNodeMappings` to SVG elements, baking the
    /// given focus state into the focus-dependent edge animation classes.
    ///
    /// [`Self::map`] is the public entry point, which uses
    /// [`TailwindFocusMode::Interactive`].
    pub(crate) fn map_with_focus<'id>(
        ir_diagram: &IrDiagram<'id>,
        taffy_node_mappings: &TaffyNodeMappings<'id>,
        edge_animation_active: EdgeAnimationActive,
        focus_mode: TailwindFocusMode<'_, 'id>,
    ) -> TaffyToSvgElementsOutcome<'id> {
        let TaffyNodeMappings {
            taffy_tree,
            node_inbuilt_to_taffy,
            node_id_to_taffy,
            taffy_id_to_node: _,
            taffy_id_to_kind: _,
            edge_spacer_taffy_nodes,
            entity_highlighted_spans,
            edge_label_taffy_nodes,
            edge_description_taffy_nodes,
            edge_description_highlighted_spans,
            node_id_to_envelope_taffy_node,
            md_node_taffy_ids: _,
            entity_image_spans,
            edge_description_image_spans,
            edge_grid_router_taffy_nodes,
            dimension,
        } = taffy_node_mappings;

        // Get root layout for the laid out area's size
        let root_taffy_node_id = node_inbuilt_to_taffy
            .get(&NodeInbuilt::Root)
            .copied()
            .expect("Expected root taffy node to exist.");
        let root_layout = taffy_tree
            .layout(root_taffy_node_id)
            .expect("Expected root layout to exist.");
        let layout_width = f64::from(root_layout.size.width);
        let layout_height = f64::from(root_layout.size.height);
        let layout_area = Rect::new(0.0, 0.0, layout_width, layout_height);

        // Default shape for nodes without explicit shape configuration
        let default_shape = NodeShape::Rect(NodeShapeRect::new());

        // Determine whether processes should be rendered fully expanded.
        //
        // When expanded, the collapsed-height logic (and the focus-driven
        // expand animation) is not used, so the process step heights and
        // process infos are left empty.
        let process_count = ir_diagram
            .node_hierarchy
            .iter()
            .filter(|(node_id, _children)| {
                ir_diagram
                    .entity_types
                    .get(node_id.as_ref())
                    .is_some_and(|types| types.contains(&EntityType::ProcessDefault))
            })
            .count();
        let process_render_expanded = ir_diagram
            .render_options
            .process_render_collapse
            .process_render_expanded(process_count);

        // When the diagram has no processes, interaction edges are never
        // revealed by focusing a process step, so animating them only
        // `OnProcessStepFocus` would leave them static forever. Force `Always`
        // so they animate continuously (and `TailwindClassesBuilder` makes them
        // visible by default in the same no-process case).
        let edge_animation_active = if process_count == 0 {
            EdgeAnimationActive::Always
        } else {
            edge_animation_active
        };

        // First, collect process information for y-coordinate calculations.
        //
        // Not necessary when processes are rendered expanded.
        let process_steps_heights = if process_render_expanded {
            Vec::new()
        } else {
            ProcessStepHeightsCalculator::calculate(ir_diagram, taffy_tree, node_id_to_taffy)
        };

        // Build process_infos map from process_steps_heights
        // We need to compute the actual values for each process node
        let svg_process_info_build_context = SvgProcessInfoBuildContext {
            ir_diagram,
            taffy_tree,
            default_shape: &default_shape,
            process_steps_heights: &process_steps_heights,
        };
        let svg_process_infos = process_steps_heights.iter().enumerate().fold(
            NodeIdToSvgProcessInfo::<'id>::new(),
            |mut svg_process_infos, (process_idx, process_steps_height)| {
                let process_node_id = &process_steps_height.process_id;

                // Look up taffy layout for the process node
                if let Some(taffy_node_ids) = node_id_to_taffy.get(process_node_id).copied() {
                    let taffy_node_id = taffy_node_ids.wrapper_taffy_node_id();
                    if let Ok(layout) = taffy_tree.layout(taffy_node_id) {
                        let svg_process_info = SvgProcessInfoBuilder::build(
                            svg_process_info_build_context,
                            process_idx,
                            process_steps_height,
                            process_node_id,
                            taffy_node_id,
                            layout,
                        );

                        svg_process_infos
                            .insert(process_steps_height.process_id.clone(), svg_process_info);
                    }
                }

                svg_process_infos
            },
        );

        // Clone `tailwind_classes` from `ir_diagram`, and append to each entity
        // additional tailwind classes e.g. for translating process nodes when
        // collapsing / expanding them.
        let tailwind_classes = ir_diagram.tailwind_classes.clone();

        // Build an `SvgNodeInfo` for each node in the order specified by
        // `node_ordering`.
        let svg_node_info_build_context = SvgNodeInfoBuildContext {
            ir_diagram,
            taffy_tree,
            entity_highlighted_spans,
            entity_image_spans,
            default_shape: &default_shape,
            process_steps_heights: &process_steps_heights,
            svg_process_infos: &svg_process_infos,
            node_id_to_envelope_taffy_node,
            process_render_expanded,
            focus_mode,
        };
        let (svg_node_infos, mut tailwind_classes) = ir_diagram.node_ordering.iter().fold(
            (Vec::new(), tailwind_classes),
            |(mut svg_node_infos, mut entity_tailwind_classes), (node_id, &tab_index)| {
                if let Some(taffy_node_ids) = node_id_to_taffy.get(node_id).copied() {
                    let svg_node_info = SvgNodeInfoBuilder::build(
                        svg_node_info_build_context,
                        taffy_node_ids,
                        &mut entity_tailwind_classes,
                        node_id,
                        tab_index,
                    );

                    svg_node_infos.push(svg_node_info);
                }

                (svg_node_infos, entity_tailwind_classes)
            },
        );

        // Build a lookup map from NodeId to SvgNodeInfo for edge building
        let svg_node_info_map: SvgNodeInfoByNodeId<'_, 'id> = svg_node_infos
            .iter()
            .map(|info| (&info.node_id, info))
            .collect();

        // Clone css from ir_diagram; edge animation CSS will be appended.
        let mut css = ir_diagram.css.clone();

        // Build edge information and compute animation data for interaction
        // edges.
        let SvgEdgeInfosBuilt {
            mut svg_edge_infos,
            edge_routing_diagnostics,
            edge_description_positions,
        } = SvgEdgeInfosBuilder::build(
            ir_diagram,
            &svg_node_info_map,
            taffy_tree,
            edge_spacer_taffy_nodes,
            edge_label_taffy_nodes,
            edge_description_taffy_nodes,
            edge_grid_router_taffy_nodes,
            &mut tailwind_classes,
            &mut css,
            edge_animation_active,
            focus_mode,
        );

        // Append the git-graph connectors between process steps. These bypass
        // the thing/tag edge router entirely; their tailwind classes are
        // already present in `tailwind_classes` (resolved from the
        // theme's edge_defaults during IR mapping).
        svg_edge_infos.extend(ProcessStepGraphEdgesBuilder::build(
            ir_diagram,
            taffy_tree,
            node_id_to_taffy,
        ));

        // Append the delta translate-y classes that shift each connector by
        // the same amount its own process's step nodes shift when the
        // process collapses/expands. The invisible/visible hide-reveal
        // classes are already present in `tailwind_classes` (resolved during
        // IR mapping alongside the connector's style classes).
        SvgConnectorTranslateClassesBuilder::build(
            ir_diagram,
            &process_steps_heights,
            &svg_process_infos,
            focus_mode,
            &mut tailwind_classes,
        );

        let edge_label_infos = SvgEdgeLabelsBuilder::build(
            taffy_tree,
            edge_label_taffy_nodes,
            entity_highlighted_spans,
            entity_image_spans,
            &ir_diagram.edge_route_reversals,
        );

        let edge_description_infos = SvgEdgeDescriptionsBuilder::build(
            taffy_tree,
            edge_description_taffy_nodes,
            edge_description_highlighted_spans,
            edge_description_image_spans,
            &edge_description_positions,
        );

        let content_bounds = SvgContentBoundsCalculator::calculate(
            layout_area,
            &svg_edge_infos,
            &edge_label_infos,
            &edge_description_infos,
        );
        let SvgCanvas {
            width: svg_width,
            height: svg_height,
            content_transform,
        } = SvgCanvas::fit(content_bounds, *dimension);

        let svg_elements = SvgElements::new(
            svg_width,
            svg_height,
            content_transform,
            svg_node_infos,
            svg_edge_infos,
            edge_label_infos,
            edge_description_infos,
            svg_process_infos,
            tailwind_classes,
            css,
        );

        TaffyToSvgElementsOutcome {
            svg_elements,
            edge_routing_diagnostics,
        }
    }
}
