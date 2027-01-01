use disposition_input_ir_model::IrDiagramAndIssues;
use disposition_input_model::{
    edge::{EdgeGroup as InputEdgeGroup, EdgeKind},
    entity::EntityTypes,
    process::{ProcessDiagram, Processes},
    tag::TagNames,
    theme::{ThemeDefault, ThemeTypesStyles},
    thing::{
        ThingCopyText, ThingDependencies, ThingHierarchy as InputThingHierarchy, ThingId,
        ThingInteractions, ThingLayoutEdges, ThingLayouts, ThingNames,
    },
    InputDiagram,
};
use disposition_ir_model::{
    edge::{Edge, EdgeGroup, EdgeGroups, InteractionEdgeHaloOptions},
    entity::{EntityTailwindClasses, EntityType},
    enum_iterator,
    layout::{FlexDirection, FlexLayout, LeafLayout, NodeLayout, NodeLayouts},
    node::{
        NodeCopyText, NodeFaceEdges, NodeHierarchy, NodeId, NodeInbuilt, NodeNames, NodeOrdering,
        NodeShapes,
    },
    process::{ProcessStepEdges, ProcessStepEntities, ProcessStepRank, ProcessStepRanks},
    IrDiagram,
};
use disposition_model_common::{edge::EdgeGroupId, theme::Css, Id, Map, RankDir, Set};
use disposition_taffy_model::{MD_BLOCKQUOTE_BORDER_COLOR, MD_CODE_BG_COLOR, MD_LINK_COLOR};

use crate::{
    edge_face_assigner::EdgeFaceAssigner, edge_path_shares_calculator::EdgePathSharesCalculator,
    edge_route_normalizer::EdgeRouteNormalizer, node_ranks_calculator::NodeRanksCalculator,
    process_step_graph_calculator::ProcessStepGraphCalculator,
};

use self::{
    css_theme_vars::CssThemeVars, node_nesting_infos_builder::NodeNestingInfosBuilder,
    tailwind_classes_builder::TailwindClassesBuilder, tailwind_focus_mode::TailwindFocusMode,
    theme_attr_resolver::ThemeAttrResolver,
};

mod css_theme_vars;
mod node_nesting_infos_builder;
mod tailwind_class_state;
mod tailwind_classes_builder;
pub(crate) mod tailwind_color_shade;
pub(crate) mod tailwind_colors;
pub(crate) mod tailwind_focus_mode;
mod theme_attr_resolver;

/// Maps an input diagram to an intermediate representation diagram.
#[derive(Clone, Copy, Debug)]
pub struct InputToIrDiagramMapper;

/// Immutable theme lookup context threaded through the node-layout builders.
///
/// Bundles the three theme sources that every `ThemeAttrResolver` call needs,
/// so the layout builders take a single `Copy` context instead of repeating the
/// same trio of parameters.
#[derive(Clone, Copy)]
struct ThemeResolveCtx<'a, 'id> {
    entity_types: &'a EntityTypes<'id>,
    theme_default: &'a ThemeDefault<'id>,
    theme_types_styles: &'a ThemeTypesStyles<'id>,
}

impl InputToIrDiagramMapper {
    /// Maps an input diagram to an intermediate representation diagram.
    ///
    /// This builds the focus-independent structure via `Self::map_structure`,
    /// then applies the interactive (`peer` / `group-has`) tailwind classes via
    /// `Self::tailwind_classes_apply`.
    pub fn map<'f, 'id>(input_diagram: &'f InputDiagram<'id>) -> IrDiagramAndIssues<'id>
    where
        'id: 'f,
    {
        let mut ir_diagram_and_issues = Self::map_structure(input_diagram);
        Self::tailwind_classes_apply(
            &mut ir_diagram_and_issues.diagram,
            input_diagram,
            TailwindFocusMode::Interactive,
        );
        ir_diagram_and_issues
    }

    /// Builds the focus-independent intermediate representation structure.
    ///
    /// This produces every part of the [`IrDiagram`] except the focus-dependent
    /// tailwind classes (and the CSS theme variables derived from them). The
    /// returned diagram has empty `tailwind_classes` and un-augmented `css`;
    /// call [`Self::tailwind_classes_apply`] to populate those for a given
    /// [`TailwindFocusMode`].
    pub(crate) fn map_structure<'f, 'id>(
        input_diagram: &'f InputDiagram<'id>,
    ) -> IrDiagramAndIssues<'id>
    where
        'id: 'f,
    {
        let issues = Vec::new();

        let InputDiagram {
            things,
            thing_names,
            thing_copy_text,
            thing_layouts,
            thing_dependencies,
            thing_interactions,
            thing_layout_edges,
            thing_descs,
            processes,
            tags,
            tag_things: _,
            edge_descs,
            edge_labels,
            entity_tooltips,
            entity_types,
            theme_default,
            theme_types_styles,
            theme_thing_dependencies_styles: _,
            theme_tag_things_focus: _,
            render_options,
            css,
        } = input_diagram;

        // 1. Build NodeNames from the things hierarchy (with thing_names
        //    labels), tags, processes, and process steps
        let nodes = Self::build_node_names(things, thing_names, tags, processes);

        // 2. Build NodeCopyText from thing_copy_text
        let node_copy_text = Self::build_node_copy_text(thing_copy_text);

        // 3. Build NodeHierarchy from tags, processes (with steps), and the
        //    things hierarchy
        let node_hierarchy = Self::build_node_hierarchy(tags, processes, things);

        // 3a. Build ProcessStepEdges from process_step_dependencies (needed
        //     for process_step_ranks below, ahead of its later use at step
        //     14c for process_step_graphs)
        let process_step_edges = Self::build_process_step_edges(processes);

        // 3b. Compute ProcessStepRanks from process steps and their edges
        //     (needed by build_node_ordering so process step tab indices
        //     follow the same visual row order as the git-graph layout)
        let process_step_ranks = Self::build_process_step_ranks(processes, &process_step_edges);

        // 4. Build NodeOrdering from the things hierarchy, tags, and processes
        let node_ordering = Self::build_node_ordering(things, tags, processes, &process_step_ranks);

        // 5. Build EdgeGroups from thing_dependencies and thing_interactions
        let mut edge_groups = Self::build_edge_groups(thing_dependencies, thing_interactions);

        // 6. Clone ThingDescs from input thing_descs
        let thing_descs = thing_descs.clone();

        // 7. Build EdgeLabels from input edge_labels
        let mut edge_labels = edge_labels.clone();

        // 8. Clone EdgeDescs from input edge_descs
        let edge_descs = edge_descs.clone();

        // 9. Build EntityTooltips from input entity_tooltips
        let entity_tooltips = entity_tooltips.clone();

        // 10. Build EntityTypes with defaults for each node type
        let ir_entity_types = Self::build_entity_types(
            things,
            tags,
            processes,
            entity_types,
            thing_dependencies,
            thing_interactions,
        );

        // 11. Build NodeLayouts from node_hierarchy and theme
        let flex_direction_default = match render_options.rank_dir {
            RankDir::LeftToRight => FlexDirection::Column,
            RankDir::RightToLeft => FlexDirection::ColumnReverse,
            RankDir::TopToBottom => FlexDirection::Row,
            RankDir::BottomToTop => FlexDirection::RowReverse,
        };
        let theme_resolve_ctx = ThemeResolveCtx {
            entity_types: &ir_entity_types,
            theme_default,
            theme_types_styles,
        };
        let node_layouts = Self::build_node_layouts(
            &node_hierarchy,
            flex_direction_default,
            theme_resolve_ctx,
            tags,
            processes,
            thing_layouts,
        );

        // 12. Build NodeShapes from theme
        let node_shapes =
            Self::build_node_shapes(&nodes, &ir_entity_types, theme_default, theme_types_styles);

        // 12a. Resolve the interaction edge halo's stroke width from theme,
        //      so its outline rails (built later, per edge) can be sized
        //      proportionally to it.
        let interaction_edge_halo_stroke_width =
            ThemeAttrResolver::resolve_interaction_edge_halo_stroke_width(
                theme_default,
                theme_types_styles,
            );

        // 12b. Resolve the interaction edge halo's (and its outline's) base
        //      opacity from theme, so the halo's animated active/inactive
        //      keyframe opacities (built later, per edge) can scale it.
        let interaction_edge_halo_opacity =
            ThemeAttrResolver::resolve_interaction_edge_halo_opacity(
                theme_default,
                theme_types_styles,
            );
        let interaction_edge_halo_outline_opacity =
            ThemeAttrResolver::resolve_interaction_edge_halo_outline_opacity(
                theme_default,
                theme_types_styles,
            );
        let interaction_edge_halo = InteractionEdgeHaloOptions {
            stroke_width: interaction_edge_halo_stroke_width,
            opacity: interaction_edge_halo_opacity,
            outline_opacity: interaction_edge_halo_outline_opacity,
        };

        // 13. Tailwind classes (and the CSS theme variables they produce) are
        //     focus-dependent, so they are applied separately via
        //     `tailwind_classes_apply`.

        // 14. Build ProcessStepEntities from step_thing_interactions
        let process_step_entities = Self::build_process_step_entities(processes);

        // 14c. Compute ProcessStepGraphs (git-graph lane layout) from ranks
        //      and edges (process_step_edges / process_step_ranks were
        //      computed earlier at steps 3a/3b, ahead of node_ordering)
        let process_step_graphs = ProcessStepGraphCalculator::calculate(
            processes,
            &process_step_ranks,
            &process_step_edges,
        );

        // 14d. Process step connector classes (14d) and markdown span colour
        //      theme variables (14e) are emitted as part of the focus-dependent
        //      tailwind pass -- see `tailwind_classes_apply`.

        // 15. Compute NodeNestingInfos from node_hierarchy
        let node_nesting_infos = NodeNestingInfosBuilder::build(&node_hierarchy);

        // 15a. Build layout edges from thing_layout_edges -- these never
        //      enter edge_groups, so they only ever contribute to rank
        //      computation below, never to rendering.
        let layout_edges = Self::build_layout_edges(thing_layout_edges);

        // 16. Compute NodeRanksNested from dependency and layout edges, using
        //     nesting infos to attribute cross-container edges to the correct
        //     level
        let node_ranks_nested = NodeRanksCalculator::calculate(
            &edge_groups,
            &ir_entity_types,
            &node_nesting_infos,
            &layout_edges,
        );

        // 16a. Reverse the stored direction of descending-rank `Curved` edges
        //      so every later stage (spacer construction, face assignment,
        //      offsets, protrusions, path building) computes the cleaner
        //      mirror geometry. The SVG path is reversed back at emission.
        let edge_route_reversals = EdgeRouteNormalizer::normalize(
            &mut edge_groups,
            &mut edge_labels,
            &ir_entity_types,
            &node_nesting_infos,
            &node_ranks_nested,
            render_options,
        );

        // 16b. Determine which interaction edges are drawn along the path of
        //      another edge.
        let edge_path_shares =
            EdgePathSharesCalculator::calculate(&edge_groups, &ir_entity_types, render_options);

        // 17. Compute EdgeFaceAssignments from rank/sibling data before layout
        let mut edge_face_assignments = EdgeFaceAssigner::compute(
            &edge_groups,
            &ir_entity_types,
            &node_nesting_infos,
            &node_ranks_nested,
            render_options.rank_dir,
        );
        EdgePathSharesCalculator::face_assignments_share(
            &mut edge_face_assignments,
            &edge_groups,
            &edge_path_shares,
        );

        // 18. Derive NodeFaceEdges from edge_face_assignments and edge_groups,
        //     ordering each face's edges by the other endpoint's nesting path
        //     so edge label slots minimise crossings.
        let node_face_edges = NodeFaceEdges::from_assignments(
            &edge_face_assignments,
            &edge_groups,
            &edge_path_shares,
            &node_nesting_infos,
        );

        let diagram = IrDiagram {
            nodes,
            node_copy_text,
            node_hierarchy,
            node_ordering,
            edge_groups,
            edge_route_reversals,
            edge_path_shares,
            thing_descs,
            thing_layout_edges: thing_layout_edges.clone(),
            edge_descs,
            edge_labels,
            entity_tooltips,
            entity_types: ir_entity_types,
            tailwind_classes: EntityTailwindClasses::default(),
            node_layouts,
            node_ranks_nested,
            node_nesting_infos,
            edge_face_assignments,
            node_face_edges,
            node_shapes,
            process_step_entities,
            process_step_edges,
            process_step_ranks,
            process_step_graphs,
            render_options: *render_options,
            css: css.clone(),
            interaction_edge_halo,
        };

        IrDiagramAndIssues { diagram, issues }
    }

    /// Applies the focus-dependent tailwind classes (and the CSS theme
    /// variables they produce) to a structural [`IrDiagram`] built by
    /// [`Self::map_structure`].
    ///
    /// This runs the tailwind class builder for the given
    /// [`TailwindFocusMode`], styles the process step connectors, registers
    /// the markdown span colour theme variables, and prepends all collected
    /// CSS theme variables to the diagram's base CSS.
    ///
    /// `ir_diagram.css` is expected to be the un-augmented base CSS (as
    /// produced by `map_structure`); calling this more than once on the
    /// same diagram would prepend the theme variables repeatedly.
    pub(crate) fn tailwind_classes_apply<'id>(
        ir_diagram: &mut IrDiagram<'id>,
        input_diagram: &InputDiagram<'id>,
        focus_mode: TailwindFocusMode<'_, 'id>,
    ) {
        let theme_default = &input_diagram.theme_default;
        let theme_types_styles = &input_diagram.theme_types_styles;

        // Tailwind classes for all nodes, edge groups, and edges.
        //
        // Process steps are hidden (until focused) only when processes are
        // rendered collapsed.
        let process_render_expanded = input_diagram
            .render_options
            .process_render_collapse
            .process_render_expanded(input_diagram.processes.len());
        let tailwind_classes_build_result = TailwindClassesBuilder::build(
            &ir_diagram.nodes,
            &ir_diagram.edge_groups,
            &ir_diagram.entity_types,
            theme_default,
            theme_types_styles,
            &input_diagram.theme_tag_things_focus,
            &input_diagram.tags,
            &input_diagram.tag_things,
            &input_diagram.processes,
            process_render_expanded,
            focus_mode,
            &input_diagram.render_options,
        );
        let mut tailwind_classes = tailwind_classes_build_result.tailwind_classes;
        let mut css_theme_vars = tailwind_classes_build_result.css_theme_vars;

        // Style process step connectors like dependency edges, sharing one
        // resolved `edge_defaults` class string across all connectors of a
        // single process -- visibility differs per process (steps hide/reveal
        // independently), so the string can't be shared across the whole
        // diagram like it used to be.
        ir_diagram
            .process_step_graphs
            .iter()
            .for_each(|(process_node_id, process_step_graph)| {
                if process_step_graph.edges.is_empty() {
                    return;
                }
                let Some(process_diagram) = input_diagram.processes.get(process_node_id.as_ref())
                else {
                    return;
                };

                let connector_classes =
                    TailwindClassesBuilder::build_process_step_connector_classes(
                        theme_default,
                        theme_types_styles,
                        &mut css_theme_vars,
                        process_render_expanded,
                        focus_mode,
                        process_node_id.as_ref(),
                        process_diagram,
                    );

                process_step_graph
                    .edges
                    .iter()
                    .for_each(|process_step_graph_edge| {
                        tailwind_classes.insert(
                            process_step_graph_edge.edge_id().into_inner(),
                            connector_classes.clone(),
                        );
                    });
            });

        // Register the markdown span colours (inline-code background and link
        // text) with `css_theme_vars`, so they emit `--tw-...` CSS variables
        // that flip per the configured `DarkModeCssSelector` (matching how
        // node/edge colours are themed). Markdown styled spans only appear for
        // node/edge descriptions and edge labels, so this is gated on the
        // diagram having any of those. The colour parts come from
        // `disposition_taffy_model` so the registered variable name matches the
        // `fill-[var(--tw-...)]` classes the spans reference.
        if !ir_diagram.thing_descs.is_empty()
            || !ir_diagram.edge_descs.is_empty()
            || !ir_diagram.edge_labels.is_empty()
        {
            css_theme_vars.register(
                MD_CODE_BG_COLOR.color,
                MD_CODE_BG_COLOR.shade_light,
                MD_CODE_BG_COLOR.shade_dark,
            );
            css_theme_vars.register(
                MD_LINK_COLOR.color,
                MD_LINK_COLOR.shade_light,
                MD_LINK_COLOR.shade_dark,
            );
            css_theme_vars.register(
                MD_BLOCKQUOTE_BORDER_COLOR.color,
                MD_BLOCKQUOTE_BORDER_COLOR.shade_light,
                MD_BLOCKQUOTE_BORDER_COLOR.shade_dark,
            );
        }

        ir_diagram.css = Self::css_with_theme_vars(&ir_diagram.css, &css_theme_vars);
        ir_diagram.tailwind_classes = tailwind_classes;
    }

    /// Prepend CSS theme variable definitions to the diagram's CSS.
    ///
    /// When `css_theme_vars` is empty the original CSS is returned unchanged.
    /// Otherwise the variable blocks are placed before any existing CSS so
    /// that the custom properties are available to all subsequent rules.
    fn css_with_theme_vars(css: &Css, css_theme_vars: &CssThemeVars) -> Css {
        if css_theme_vars.is_empty() {
            return css.clone();
        }

        let vars_css = css_theme_vars.to_css();
        if css.is_empty() {
            Css::from_string(vars_css)
        } else {
            Css::from_string(format!("{vars_css}\n{}", css.as_str()))
        }
    }

    /// Creates an Id from a String.
    fn id_from_string(s: String) -> Id<'static> {
        // Use TryFrom<String> to create an Id from an owned String.
        // This will validate the ID format and create a Cow::Owned internally.
        Id::try_from(s).expect("valid ID string")
    }

    // === Node Names === //

    /// Build NodeNames from the things hierarchy, tags, processes, and process
    /// steps.
    ///
    /// A node is created for every `ThingId` in the `things` hierarchy. Its
    /// display label is looked up in `thing_names`, defaulting to the
    /// `ThingId` string when no entry exists.
    fn build_node_names<'id>(
        things: &InputThingHierarchy<'id>,
        thing_names: &ThingNames<'id>,
        tags: &TagNames<'id>,
        processes: &Processes<'id>,
    ) -> NodeNames<'id> {
        // Add things from the hierarchy, defaulting the name to the ThingId.
        let thing_nodes = things.thing_ids_recursive().into_iter().map(|thing_id| {
            let node_id = NodeId::from(thing_id.as_ref().clone());
            let name = thing_names
                .get(thing_id.as_ref())
                .cloned()
                .unwrap_or_else(|| thing_id.as_str().to_string());
            (node_id, name)
        });

        // Add tags
        let tag_nodes = tags.iter().map(|(tag_id, name)| {
            let node_id = NodeId::from(tag_id.as_ref().clone());
            (node_id, name.clone())
        });

        // Add processes and their steps
        let process_and_step_nodes = processes.iter().flat_map(|(process_id, process_diagram)| {
            // Add process name
            let process_node_id = NodeId::from(process_id.as_ref().clone());
            let process_name = process_diagram
                .name
                .clone()
                .unwrap_or_else(|| process_id.as_str().to_string());

            // Add process steps
            let step_nodes = process_diagram.steps.iter().map(|(step_id, step_name)| {
                let step_node_id = NodeId::from(step_id.as_ref().clone());
                (step_node_id, step_name.clone())
            });

            std::iter::once((process_node_id, process_name)).chain(step_nodes)
        });

        thing_nodes
            .chain(tag_nodes)
            .chain(process_and_step_nodes)
            .collect()
    }

    // === Node Copy Text === //

    /// Build NodeCopyText from thing_copy_text.
    fn build_node_copy_text<'id>(thing_copy_text: &ThingCopyText<'id>) -> NodeCopyText<'id> {
        thing_copy_text
            .iter()
            .map(|(thing_id, text)| {
                let node_id = NodeId::from(thing_id.as_ref().clone());
                (node_id, text.clone())
            })
            .collect()
    }

    // === Node Hierarchy === //

    /// Build NodeHierarchy from tags, processes (with steps), and
    /// thing_hierarchy.
    fn build_node_hierarchy<'id>(
        tags: &TagNames<'id>,
        processes: &Processes<'id>,
        thing_hierarchy: &InputThingHierarchy<'id>,
    ) -> NodeHierarchy<'id> {
        // Add tags first (for CSS peer selector ordering)
        let tag_entries = tags.keys().map(|tag_id| {
            let node_id = NodeId::from(tag_id.as_ref().clone());
            (node_id, NodeHierarchy::new())
        });

        // Add processes with their steps
        let process_entries = processes.iter().map(|(process_id, process_diagram)| {
            let process_node_id = NodeId::from(process_id.as_ref().clone());
            let process_children: NodeHierarchy = process_diagram
                .steps
                .keys()
                .map(|step_id| {
                    let step_node_id = NodeId::from(step_id.as_ref().clone());
                    (step_node_id, NodeHierarchy::new())
                })
                .collect();

            (process_node_id, process_children)
        });

        // Add things hierarchy
        let thing_hierarchy = Self::convert_thing_hierarchy_to_node_hierarchy(thing_hierarchy);

        tag_entries
            .chain(process_entries)
            .chain(thing_hierarchy)
            .collect()
    }

    /// Recursively convert ThingHierarchy to NodeHierarchy.
    fn convert_thing_hierarchy_to_node_hierarchy<'id>(
        thing_hierarchy: &InputThingHierarchy<'id>,
    ) -> NodeHierarchy<'id> {
        thing_hierarchy
            .iter()
            .map(|(thing_id, children)| {
                let node_id = NodeId::from(thing_id.as_ref().clone());
                let child_hierarchy = Self::convert_thing_hierarchy_to_node_hierarchy(children);
                (node_id, child_hierarchy)
            })
            .collect()
    }

    // === Node Ordering === //

    /// Build NodeOrdering from things, tags, and processes.
    ///
    /// The map order defines the rendering order in the SVG:
    /// 1. Tags (for CSS peer selector ordering)
    /// 2. Processes (must come before process steps for peer styling)
    /// 3. Process steps
    /// 4. Things (in hierarchy order)
    ///
    /// The tab indices are calculated for keyboard navigation:
    /// 1. Things (starting from 1, in declaration order)
    /// 2. Processes and their steps (process first, then its steps in visual
    ///    row order -- see [`ProcessStepGraphCalculator::steps_by_row`])
    /// 3. Tags (at the end)
    fn build_node_ordering<'id>(
        things: &InputThingHierarchy<'id>,
        tags: &TagNames<'id>,
        processes: &Processes<'id>,
        process_step_ranks: &ProcessStepRanks<'id>,
    ) -> NodeOrdering<'id> {
        // First, calculate tab indices in the user-expected order:
        // things, then processes with their steps, then tags
        let mut tab_index: u32 = 1;

        // Collect things tab indices in hierarchy order (depth-first)
        let mut tab_indices = Map::<NodeId<'id>, u32>::new();
        Self::collect_thing_tab_indices_recursive(things, &mut tab_index, &mut tab_indices);

        // Collect process and step tab indices. Steps are visited in visual
        // row order (rank, then declaration index) rather than raw
        // declaration order, so the tab order matches the git-graph layout
        // even when a step's rank differs from its declaration position.
        let mut process_step_count = 0;
        processes.iter().for_each(|(process_id, process_diagram)| {
            tab_indices.insert(NodeId::from(process_id.as_ref().clone()), tab_index);
            tab_index += 1;

            ProcessStepGraphCalculator::steps_by_row(process_diagram, process_step_ranks)
                .into_iter()
                .for_each(|step_node_id| {
                    tab_indices.insert(step_node_id, tab_index);
                    tab_index += 1;
                });

            process_step_count += process_diagram.steps.len();
        });

        // Collect tag tab indices
        tags.keys().for_each(|tag_id| {
            tab_indices.insert(NodeId::from(tag_id.as_ref().clone()), tab_index);
            tab_index += 1;
        });

        // Now build the NodeOrdering map in rendering order:
        // tags, then process steps, then processes, then things
        let mut node_ordering = NodeOrdering::with_capacity(
            tags.len() + processes.len() + process_step_count + things.total_descendants(),
        );

        // 1. Tags first (for CSS peer selector ordering)
        tags.keys().for_each(|tag_id| {
            let tag_node_id = NodeId::from(tag_id.as_ref().clone());
            let tab_idx = tab_indices.get(&tag_node_id).copied().unwrap_or(0);
            node_ordering.insert(tag_node_id, tab_idx);
        });

        // 2. Processes (must come before process steps for peer styling)
        processes.keys().for_each(|process_id| {
            let process_node_id = NodeId::from(process_id.as_ref().clone());
            let tab_idx = tab_indices.get(&process_node_id).copied().unwrap_or(0);
            node_ordering.insert(process_node_id, tab_idx);
        });

        // 3. Process steps
        processes.values().for_each(|process_diagram| {
            process_diagram.steps.keys().for_each(|step_id| {
                let process_step_node_id = NodeId::from(step_id.as_ref().clone());
                let tab_idx = tab_indices.get(&process_step_node_id).copied().unwrap_or(0);
                node_ordering.insert(process_step_node_id, tab_idx);
            });
        });

        // 4. Things (in hierarchy order)
        Self::add_things_to_ordering_recursive(things, &tab_indices, &mut node_ordering);

        node_ordering
    }

    /// Recursively collect tab indices for things in hierarchy order.
    fn collect_thing_tab_indices_recursive<'id>(
        thing_hierarchy: &InputThingHierarchy<'id>,
        tab_index: &mut u32,
        tab_indices: &mut Map<NodeId<'id>, u32>,
    ) {
        thing_hierarchy.iter().for_each(|(thing_id, children)| {
            tab_indices.insert(NodeId::from(thing_id.as_ref().clone()), *tab_index);
            *tab_index += 1;

            // Recurse into children
            Self::collect_thing_tab_indices_recursive(children, tab_index, tab_indices);
        });
    }

    /// Recursively add things to ordering in hierarchy order.
    fn add_things_to_ordering_recursive<'id>(
        thing_hierarchy: &InputThingHierarchy<'id>,
        thing_tab_indices: &Map<NodeId<'id>, u32>,
        node_ordering: &mut NodeOrdering<'id>,
    ) {
        thing_hierarchy.iter().for_each(|(thing_id, children)| {
            let thing_node_id = NodeId::from(thing_id.as_ref().clone());
            let tab_idx = thing_tab_indices.get(&thing_node_id).copied().unwrap_or(0);
            node_ordering.insert(thing_node_id, tab_idx);

            // Recurse into children
            Self::add_things_to_ordering_recursive(children, thing_tab_indices, node_ordering);
        });
    }

    // === Edge Groups === //

    /// Build EdgeGroups from thing_dependencies and thing_interactions.
    fn build_edge_groups<'id>(
        thing_dependencies: &ThingDependencies<'id>,
        thing_interactions: &ThingInteractions<'id>,
    ) -> EdgeGroups<'id> {
        // Process thing_dependencies
        let dependency_entries =
            thing_dependencies
                .iter()
                .map(|(edge_group_id, input_edge_group)| {
                    (
                        edge_group_id.clone(),
                        Self::input_edge_group_to_edges(input_edge_group),
                    )
                });

        // Process thing_interactions (only add if not already present from
        // dependencies)
        let interaction_entries = thing_interactions
            .iter()
            .filter(|(edge_group_id, _)| !thing_dependencies.contains_key(edge_group_id))
            .map(|(edge_group_id, input_edge_group)| {
                (
                    edge_group_id.clone(),
                    Self::input_edge_group_to_edges(input_edge_group),
                )
            });

        dependency_entries.chain(interaction_entries).collect()
    }

    // === Layout Edges === //

    /// Build layout [`Edge`]s from `thing_layout_edges`.
    ///
    /// These never enter `edge_groups` -- they are only ever passed to
    /// [`NodeRanksCalculator`] to influence rank, and never produce an SVG
    /// path.
    fn build_layout_edges<'id>(thing_layout_edges: &ThingLayoutEdges<'id>) -> Vec<Edge<'id>> {
        thing_layout_edges
            .values()
            .map(|layout_edge| {
                Edge::new(
                    NodeId::from(layout_edge.from.clone()),
                    NodeId::from(layout_edge.to.clone()),
                )
            })
            .collect()
    }

    /// Convert an [`InputEdgeGroup`] to a list of [`Edge`]s.
    fn input_edge_group_to_edges<'id>(input_edge_group: &InputEdgeGroup<'id>) -> EdgeGroup<'id> {
        let things = &input_edge_group.things;
        let edges: Vec<Edge> = Self::edge_kind_to_edges(input_edge_group.kind, things);

        EdgeGroup::from(edges)
    }

    /// Convert an [`EdgeKind`] and a list of things to a list of [`Edge`]s.
    fn edge_kind_to_edges<'id>(edge_kind: EdgeKind, things: &[ThingId<'id>]) -> Vec<Edge<'id>> {
        match edge_kind {
            EdgeKind::Cyclic => {
                // Create edges from each thing to the next, and from last back
                // to first
                things
                    .iter()
                    .enumerate()
                    .map(|(index, thing)| {
                        let from_id = NodeId::from(thing.as_ref().clone());
                        let to_idx = (index + 1) % things.len();
                        let to_id = NodeId::from(things[to_idx].as_ref().clone());
                        Edge::new(from_id, to_id)
                    })
                    .collect()
            }
            EdgeKind::Sequence => {
                // Create edges from each thing to the next (no cycle back)
                things
                    .windows(2)
                    .map(|pair| {
                        let from_id = NodeId::from(pair[0].as_ref().clone());
                        let to_id = NodeId::from(pair[1].as_ref().clone());
                        Edge::new(from_id, to_id)
                    })
                    .collect()
            }
            EdgeKind::Symmetric => {
                // Create edges from each thing to the next, then back from last
                // to first For [A, B, C]: A -> B -> C -> B -> A
                // For [A] (1 thing): A -> A (request), A -> A (response)
                if things.len() == 1 {
                    // Special case: 1 thing creates 2 self-loop edges (request
                    // and response)
                    let node_id = NodeId::from(things[0].as_ref().clone());
                    vec![
                        Edge::new(node_id.clone(), node_id.clone()),
                        Edge::new(node_id.clone(), node_id),
                    ]
                } else {
                    let forward: Vec<Edge> = things
                        .windows(2)
                        .map(|pair| {
                            let from_id = NodeId::from(pair[0].as_ref().clone());
                            let to_id = NodeId::from(pair[1].as_ref().clone());
                            Edge::new(from_id, to_id)
                        })
                        .collect();

                    let reverse: Vec<Edge> = things
                        .windows(2)
                        .rev()
                        .map(|pair| {
                            let from_id = NodeId::from(pair[1].as_ref().clone());
                            let to_id = NodeId::from(pair[0].as_ref().clone());
                            Edge::new(from_id, to_id)
                        })
                        .collect();

                    forward.into_iter().chain(reverse).collect()
                }
            }
        }
    }

    // === Entity Types === //

    /// Build EntityTypes with defaults for each node type.
    fn build_entity_types<'id>(
        things: &InputThingHierarchy<'id>,
        tags: &TagNames<'id>,
        processes: &Processes<'id>,
        input_entity_types: &EntityTypes<'id>,
        thing_dependencies: &ThingDependencies<'id>,
        thing_interactions: &ThingInteractions<'id>,
    ) -> EntityTypes<'id> {
        // Helper to build types vector with default and optional custom types
        let build_types = |id: &Id<'id>, default_type: EntityType| {
            let mut types = Set::new();
            types.insert(default_type);
            if let Some(custom_types) = input_entity_types.get(id) {
                types.extend(custom_types.iter().cloned());
            }
            types
        };

        // Add things with type_thing_default + any custom type
        let thing_entries = things.thing_ids_recursive().into_iter().map(|thing_id| {
            let id: Id = thing_id.as_ref().clone();
            let types = build_types(&id, EntityType::ThingDefault);
            (id, types)
        });

        // Add tags with tag_type_default
        let tag_entries = tags.keys().map(|tag_id| {
            let id: Id = tag_id.as_ref().clone();
            let types = build_types(&id, EntityType::TagDefault);
            (id, types)
        });

        // Add processes with type_process_default and their steps
        let process_entries = processes.iter().flat_map(|(process_id, process_diagram)| {
            let process_id_inner: Id = process_id.as_ref().clone();
            let process_types = build_types(&process_id_inner, EntityType::ProcessDefault);

            // Add process steps with type_process_step_default
            let step_entries = process_diagram.steps.keys().map(|step_id| {
                let id: Id = step_id.as_ref().clone();
                let types = build_types(&id, EntityType::ProcessStepDefault);
                (id, types)
            });

            std::iter::once((process_id_inner, process_types)).chain(step_entries)
        });

        // node inbuilt types
        let node_inbuilt_types = enum_iterator::all::<NodeInbuilt>().map(|node_inbuilt| {
            let mut entity_types = Set::with_capacity(1);
            entity_types.insert(node_inbuilt.entity_type());

            (node_inbuilt.id(), entity_types)
        });

        let mut entity_types: Map<Id<'id>, Set<EntityType>> = node_inbuilt_types
            .chain(thing_entries)
            .chain(tag_entries)
            .chain(process_entries)
            .collect();

        // Add edge types from thing_dependencies
        Self::build_entity_types_dependencies(
            &mut entity_types,
            thing_dependencies,
            input_entity_types,
        );

        // Add edge types from thing_interactions (will merge with existing)
        Self::build_entity_types_interactions(
            &mut entity_types,
            thing_interactions,
            input_entity_types,
        );

        EntityTypes::from(entity_types)
    }

    /// Add edge types from dependencies.
    fn build_entity_types_dependencies<'id>(
        entity_types: &mut Map<Id<'id>, Set<EntityType>>,
        thing_deps: &ThingDependencies<'id>,
        input_entity_types: &EntityTypes<'id>,
    ) {
        let edge_group_entries = thing_deps
            .iter()
            .flat_map(|(edge_group_id, input_edge_group)| {
                let edge_kind = input_edge_group.kind;
                let things = &input_edge_group.things;

                // edge group entity types
                let edge_group_entity_types = Self::build_entity_types_for_edge_groups(
                    input_entity_types,
                    edge_group_id,
                    edge_kind,
                    Self::edge_group_default_type_dependency,
                );

                // edge entity types
                let edge_entity_types = Self::build_entity_types_for_edges(
                    input_entity_types,
                    edge_group_id,
                    edge_kind,
                    things,
                    EntityType::DependencyEdgeDefault,
                    Self::edge_default_type_dependency,
                );
                std::iter::once(edge_group_entity_types).chain(edge_entity_types)
            });

        entity_types.extend(edge_group_entries);
    }

    /// Add interaction types to existing edge types.
    fn build_entity_types_interactions<'id>(
        entity_types: &mut Map<Id<'id>, Set<EntityType>>,
        thing_interactions: &ThingInteractions<'id>,
        input_entity_types: &EntityTypes<'id>,
    ) {
        let edge_group_entries =
            thing_interactions
                .iter()
                .flat_map(|(edge_group_id, input_edge_group)| {
                    let edge_kind = input_edge_group.kind;
                    let things = &input_edge_group.things;

                    // edge group entity types
                    let edge_group_entity_types = Self::build_entity_types_for_edge_groups(
                        input_entity_types,
                        edge_group_id,
                        edge_kind,
                        Self::edge_group_default_type_interaction,
                    );

                    // edge entity types
                    let edge_entity_types = Self::build_entity_types_for_edges(
                        input_entity_types,
                        edge_group_id,
                        edge_kind,
                        things,
                        EntityType::InteractionEdgeDefault,
                        Self::edge_default_type_interaction,
                    );
                    std::iter::once(edge_group_entity_types).chain(edge_entity_types)
                });

        entity_types.extend(edge_group_entries);
    }

    fn build_entity_types_for_edge_groups<'id>(
        input_entity_types: &EntityTypes<'id>,
        edge_group_id: &EdgeGroupId<'id>,
        edge_kind: EdgeKind,
        edge_group_default_type_fn: fn(EdgeKind) -> EntityType,
    ) -> (Id<'id>, Set<EntityType>) {
        let edge_group_id: Id<'id> = edge_group_id.as_ref().clone();

        let edge_group_default_type = edge_group_default_type_fn(edge_kind);

        let mut types = Set::new();
        types.insert(edge_group_default_type);

        if let Some(custom_types) = input_entity_types.get(&edge_group_id) {
            types.extend(custom_types.iter().cloned());
        }

        (edge_group_id, types)
    }

    fn edge_group_default_type_dependency(edge_kind: EdgeKind) -> EntityType {
        match edge_kind {
            EdgeKind::Cyclic => EntityType::DependencyEdgeCyclicDefault,
            EdgeKind::Sequence => EntityType::DependencyEdgeSequenceDefault,
            EdgeKind::Symmetric => EntityType::DependencyEdgeSymmetricDefault,
        }
    }

    fn edge_default_type_dependency(
        edge_kind: EdgeKind,
        forward_count: usize,
        i: usize,
    ) -> EntityType {
        match edge_kind {
            EdgeKind::Cyclic => EntityType::DependencyEdgeCyclicForwardDefault,
            EdgeKind::Sequence => EntityType::DependencyEdgeSequenceForwardDefault,
            EdgeKind::Symmetric => {
                // First half are forward, second half are reverse
                if i < forward_count {
                    EntityType::DependencyEdgeSymmetricForwardDefault
                } else {
                    EntityType::DependencyEdgeSymmetricReverseDefault
                }
            }
        }
    }

    fn edge_group_default_type_interaction(edge_kind: EdgeKind) -> EntityType {
        match edge_kind {
            EdgeKind::Cyclic => EntityType::InteractionEdgeCyclicDefault,
            EdgeKind::Sequence => EntityType::InteractionEdgeSequenceDefault,
            EdgeKind::Symmetric => EntityType::InteractionEdgeSymmetricDefault,
        }
    }

    fn edge_default_type_interaction(
        edge_kind: EdgeKind,
        forward_count: usize,
        i: usize,
    ) -> EntityType {
        match edge_kind {
            EdgeKind::Cyclic => EntityType::InteractionEdgeCyclicForwardDefault,
            EdgeKind::Sequence => EntityType::InteractionEdgeSequenceForwardDefault,
            EdgeKind::Symmetric => {
                // First half are forward, second half are reverse
                if i < forward_count {
                    EntityType::InteractionEdgeSymmetricForwardDefault
                } else {
                    EntityType::InteractionEdgeSymmetricReverseDefault
                }
            }
        }
    }

    fn build_entity_types_for_edges<'id>(
        input_entity_types: &EntityTypes<'id>,
        edge_group_id: &EdgeGroupId<'id>,
        edge_kind: EdgeKind,
        things: &[ThingId<'id>],
        edge_common_default_type: EntityType,
        edge_default_type_fn: fn(EdgeKind, usize, usize) -> EntityType,
    ) -> impl Iterator<Item = (Id<'id>, Set<EntityType>)> {
        let (edge_count, forward_count) = match edge_kind {
            EdgeKind::Cyclic => (things.len(), things.len()),
            EdgeKind::Sequence => {
                let count = things.len().saturating_sub(1);
                (count, count)
            }
            EdgeKind::Symmetric => {
                // Forward edges + reverse edges
                // For 1 thing: 2 edges (1 request, 1 response)
                // For n things: (n-1) forward + (n-1) reverse
                let forward = things.len().max(1).saturating_sub(1).max(1);
                let total = if things.len() <= 1 { 2 } else { forward * 2 };
                (total, forward)
            }
        };

        (0..edge_count).map(move |i| {
            // Edge ID format: edge_group_id__index
            let edge_id_str = format!("{edge_group_id}__{i}");
            let edge_id = Self::id_from_string(edge_id_str);

            let edge_default_type = edge_default_type_fn(edge_kind, forward_count, i);

            let mut types = Set::new();
            types.insert(edge_common_default_type.clone());
            types.insert(edge_default_type);

            if let Some(custom_types) = input_entity_types.get(&edge_id) {
                types.extend(custom_types.iter().cloned());
            }

            (edge_id, types)
        })
    }

    // === Node Layouts === //

    /// Build NodeLayouts from node_hierarchy and theme data.
    #[allow(clippy::too_many_arguments)]
    fn build_node_layouts<'id>(
        node_hierarchy: &NodeHierarchy<'id>,
        flex_direction_default: FlexDirection,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
        tags: &TagNames<'id>,
        processes: &Processes<'id>,
        thing_layouts: &ThingLayouts<'id>,
    ) -> NodeLayouts<'id> {
        let mut node_layouts = NodeLayouts::new();

        // Helper to determine if a node is a tag
        let is_tag = |node_id: &NodeId<'id>| tags.contains_key(node_id);

        // Helper to determine if a node is a process
        let is_process = |node_id: &NodeId<'id>| processes.contains_key(node_id);

        // 1-3. Inbuilt top-level containers.
        Self::inbuilt_container_layout_insert(
            &mut node_layouts,
            NodeInbuilt::Root,
            FlexDirection::ColumnReverse,
            thing_layouts,
            theme_ctx,
        );
        Self::inbuilt_container_layout_insert(
            &mut node_layouts,
            NodeInbuilt::ThingsAndProcessesContainer,
            FlexDirection::RowReverse,
            thing_layouts,
            theme_ctx,
        );
        Self::inbuilt_container_layout_insert(
            &mut node_layouts,
            NodeInbuilt::ProcessesContainer,
            FlexDirection::Column,
            thing_layouts,
            theme_ctx,
        );

        // 4. Build layouts for all processes and their steps.
        node_layouts.extend(Self::process_node_layouts_build(processes, theme_ctx));

        // 5. Tags container.
        Self::inbuilt_container_layout_insert(
            &mut node_layouts,
            NodeInbuilt::TagsContainer,
            FlexDirection::Row,
            thing_layouts,
            theme_ctx,
        );

        // 6. Tags are always leaves.
        node_layouts.extend(Self::tag_node_layouts_build(tags, theme_ctx));

        // 7. Things container.
        Self::inbuilt_container_layout_insert(
            &mut node_layouts,
            NodeInbuilt::ThingsContainer,
            flex_direction_default,
            thing_layouts,
            theme_ctx,
        );

        // 8. Build layouts for all things in hierarchy.
        Self::build_thing_layouts(
            node_hierarchy,
            flex_direction_default,
            theme_ctx,
            &mut node_layouts,
            &is_tag,
            &is_process,
            thing_layouts,
        );

        node_layouts
    }

    /// Builds and inserts the flex layout for an inbuilt container node.
    ///
    /// The container's flex direction comes from `thing_layouts` if the user
    /// specified one, otherwise `direction_default`.
    fn inbuilt_container_layout_insert<'id>(
        node_layouts: &mut NodeLayouts<'id>,
        inbuilt: NodeInbuilt,
        direction_default: FlexDirection,
        thing_layouts: &ThingLayouts<'id>,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
    ) {
        let container_id = inbuilt.id();
        let direction = thing_layouts
            .get(&container_id)
            .copied()
            .unwrap_or(direction_default);
        let layout = Self::build_container_layout(&container_id, direction, false, theme_ctx);
        node_layouts.insert(NodeId::from(container_id), layout);
    }

    /// Builds the layouts for every process node and its step nodes.
    ///
    /// Processes with steps get a flex (column) layout; step nodes are always
    /// leaves.
    fn process_node_layouts_build<'id>(
        processes: &Processes<'id>,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
    ) -> Vec<(NodeId<'id>, NodeLayout)> {
        processes
            .iter()
            .flat_map(|(process_id, process_diagram)| {
                let process_node_id = NodeId::from(process_id.as_ref().clone());

                // Processes with steps get flex layout (column direction)
                let process_layout = if !process_diagram.steps.is_empty() {
                    Self::build_node_flex_layout(
                        process_node_id.clone().into_inner(),
                        FlexDirection::Column,
                        false,
                        theme_ctx,
                    )
                } else {
                    Self::build_node_leaf_layout(process_node_id.clone().into_inner(), theme_ctx)
                };

                // Process steps are always leaves (no children)
                let step_layouts = process_diagram.steps.keys().map(move |step_id| {
                    let step_node_id = NodeId::from(step_id.as_ref().clone());
                    let step_node_layout =
                        Self::build_node_leaf_layout(step_id.clone().into_inner(), theme_ctx);
                    (step_node_id, step_node_layout)
                });

                std::iter::once((process_node_id, process_layout)).chain(step_layouts)
            })
            .collect()
    }

    /// Builds the leaf layouts for every tag node.
    fn tag_node_layouts_build<'id>(
        tags: &TagNames<'id>,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
    ) -> Vec<(NodeId<'id>, NodeLayout)> {
        tags.keys()
            .map(|tag_id| {
                let tag_node_id = NodeId::from(tag_id.as_ref().clone());
                let tag_node_layout =
                    Self::build_node_leaf_layout(tag_id.clone().into_inner(), theme_ctx);
                (tag_node_id, tag_node_layout)
            })
            .collect()
    }

    /// Build a container layout with specified direction.
    fn build_container_layout<'id>(
        container_id: &Id<'id>,
        direction: FlexDirection,
        wrap: bool,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
    ) -> NodeLayout {
        let ThemeResolveCtx {
            entity_types,
            theme_default,
            theme_types_styles,
        } = theme_ctx;
        let (padding_top, padding_right, padding_bottom, padding_left) =
            ThemeAttrResolver::resolve_padding(
                Some(container_id),
                entity_types,
                theme_default,
                theme_types_styles,
            );
        let (margin_top, margin_right, margin_bottom, margin_left) =
            ThemeAttrResolver::resolve_margin(
                Some(container_id),
                entity_types,
                theme_default,
                theme_types_styles,
            );
        let gap = ThemeAttrResolver::resolve_gap(
            Some(container_id),
            entity_types,
            theme_default,
            theme_types_styles,
        );

        NodeLayout::Flex(FlexLayout {
            direction,
            wrap,
            padding_top,
            padding_right,
            padding_bottom,
            padding_left,
            margin_top,
            margin_right,
            margin_bottom,
            margin_left,
            gap,
        })
    }

    /// Build a flex layout for a specific node.
    fn build_node_flex_layout<'id>(
        id: Id<'id>,
        direction: FlexDirection,
        wrap: bool,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
    ) -> NodeLayout {
        let ThemeResolveCtx {
            entity_types,
            theme_default,
            theme_types_styles,
        } = theme_ctx;
        let (padding_top, padding_right, padding_bottom, padding_left) =
            ThemeAttrResolver::resolve_padding(
                Some(&id),
                entity_types,
                theme_default,
                theme_types_styles,
            );
        let (margin_top, margin_right, margin_bottom, margin_left) =
            ThemeAttrResolver::resolve_margin(
                Some(&id),
                entity_types,
                theme_default,
                theme_types_styles,
            );
        let gap = ThemeAttrResolver::resolve_gap(
            Some(&id),
            entity_types,
            theme_default,
            theme_types_styles,
        );

        NodeLayout::Flex(FlexLayout {
            direction,
            wrap,
            padding_top,
            padding_right,
            padding_bottom,
            padding_left,
            margin_top,
            margin_right,
            margin_bottom,
            margin_left,
            gap,
        })
    }

    /// Build a leaf layout for a specific node.
    fn build_node_leaf_layout<'id>(id: Id<'id>, theme_ctx: ThemeResolveCtx<'_, 'id>) -> NodeLayout {
        let ThemeResolveCtx {
            entity_types,
            theme_default,
            theme_types_styles,
        } = theme_ctx;
        let (padding_top, padding_right, padding_bottom, padding_left) =
            ThemeAttrResolver::resolve_padding(
                Some(&id),
                entity_types,
                theme_default,
                theme_types_styles,
            );
        let (margin_top, margin_right, margin_bottom, margin_left) =
            ThemeAttrResolver::resolve_margin(
                Some(&id),
                entity_types,
                theme_default,
                theme_types_styles,
            );

        NodeLayout::Leaf(LeafLayout {
            padding_top,
            padding_right,
            padding_bottom,
            padding_left,
            margin_top,
            margin_right,
            margin_bottom,
            margin_left,
        })
    }

    /// Recursively build layouts for things in the hierarchy.
    fn build_thing_layouts<'id, F, G>(
        hierarchy: &NodeHierarchy<'id>,
        flex_direction_default: FlexDirection,
        theme_ctx: ThemeResolveCtx<'_, 'id>,
        node_layouts: &mut NodeLayouts<'id>,
        is_tag: &F,
        is_process: &G,
        thing_layouts: &ThingLayouts<'id>,
    ) where
        F: Fn(&NodeId<'id>) -> bool,
        G: Fn(&NodeId<'id>) -> bool,
    {
        let thing_layout_entries: Vec<_> = hierarchy
            .iter()
            // Skip tags and processes (already handled)
            .filter(|(node_id, _)| !is_tag(node_id) && !is_process(node_id))
            .flat_map(|(node_id, children)| {
                let layout = if children.is_empty() {
                    // Leaf node
                    Self::build_node_leaf_layout(node_id.clone().into_inner(), theme_ctx)
                } else {
                    // Container node -- use flex layout.
                    //
                    // If the user specified a direction in `thing_layouts`, use
                    // that. Otherwise alternate based on depth: column at even
                    // depths, row at odd depths.
                    let thing_id = node_id.as_ref().clone();
                    let direction = thing_layouts
                        .get(&thing_id)
                        .copied()
                        .unwrap_or(flex_direction_default);

                    Self::build_node_flex_layout(
                        node_id.clone().into_inner(),
                        direction,
                        false,
                        theme_ctx,
                    )
                };

                // Collect children info for recursive processing
                let children_to_process = if !children.is_empty() {
                    Some(children.clone())
                } else {
                    None
                };

                std::iter::once((node_id.clone(), layout, children_to_process))
            })
            .collect();

        // Insert layouts and recursively process children
        thing_layout_entries
            .into_iter()
            .for_each(|(node_id, layout, children_opt)| {
                node_layouts.insert(node_id, layout);

                if let Some(children) = children_opt {
                    Self::build_thing_layouts(
                        &children,
                        flex_direction_default,
                        theme_ctx,
                        node_layouts,
                        is_tag,
                        is_process,
                        thing_layouts,
                    );
                }
            });
    }

    // === Node Shapes === //

    /// Build NodeShapes for all nodes from theme data.
    ///
    /// This extracts the corner radius values from the theme configuration
    /// for each node and creates a `NodeShape` (currently `Rect` with corner
    /// radii).
    fn build_node_shapes<'id>(
        nodes: &NodeNames<'id>,
        entity_types: &EntityTypes<'id>,
        theme_default: &ThemeDefault<'id>,
        theme_types_styles: &ThemeTypesStyles<'id>,
    ) -> NodeShapes<'id> {
        nodes
            .iter()
            .map(|(node_id, _name)| {
                let id: Id<'id> = node_id.as_ref().clone();
                let shape = ThemeAttrResolver::resolve_node_shape(
                    &id,
                    entity_types,
                    theme_default,
                    theme_types_styles,
                );
                (node_id.clone(), shape)
            })
            .collect()
    }

    // === Process Step Entities === //

    /// Build [`ProcessStepEntities`] from the process step thing interactions.
    ///
    /// For each process step, collects the edge group IDs it interacts with
    /// and stores them as `Id`s keyed by the process step's `NodeId`.
    fn build_process_step_entities<'id>(processes: &Processes<'id>) -> ProcessStepEntities<'id> {
        processes
            .iter()
            .flat_map(|(_process_id, process_diagram)| {
                process_diagram
                    .step_thing_interactions
                    .iter()
                    .map(|(step_id, edge_group_ids)| {
                        let node_id = NodeId::from(step_id.as_ref().clone());
                        let entity_ids: Vec<Id<'id>> = edge_group_ids
                            .iter()
                            .map(|edge_group_id| edge_group_id.as_ref().clone())
                            .collect();
                        (node_id, entity_ids)
                    })
            })
            .collect()
    }

    // === Process Step Edges === //

    /// Build [`ProcessStepEdges`] from each process's
    /// `process_step_dependencies`.
    fn build_process_step_edges<'id>(processes: &Processes<'id>) -> ProcessStepEdges<'id> {
        processes
            .values()
            .flat_map(Self::process_step_edges_for_process)
            .collect()
    }

    /// Returns the process step edges for a single process.
    ///
    /// When `process_step_dependencies` is defined, an edge is created from
    /// each dependency (prerequisite) to the dependent step, so the dependent
    /// step is ranked after its prerequisites.
    ///
    /// When `process_step_dependencies` is empty, linear dependencies are
    /// assumed in process step declaration order -- each step depends on the
    /// step declared immediately before it.
    fn process_step_edges_for_process<'id>(
        process_diagram: &ProcessDiagram<'id>,
    ) -> Vec<Edge<'id>> {
        if process_diagram.process_step_dependencies.is_empty() {
            let step_node_ids: Vec<NodeId<'id>> = process_diagram
                .steps
                .keys()
                .map(|step_id| NodeId::from(step_id.as_ref().clone()))
                .collect();

            step_node_ids
                .windows(2)
                .map(|pair| Edge::new(pair[0].clone(), pair[1].clone()))
                .collect()
        } else {
            process_diagram
                .process_step_dependencies
                .iter()
                .flat_map(|(step_id, dependency_ids)| {
                    let to_id = NodeId::from(step_id.as_ref().clone());
                    dependency_ids.iter().map(move |dependency_id| {
                        let from_id = NodeId::from(dependency_id.as_ref().clone());
                        Edge::new(from_id, to_id.clone())
                    })
                })
                .collect()
        }
    }

    // === Process Step Ranks === //

    /// Build [`ProcessStepRanks`] from process steps and their edges.
    ///
    /// Steps that depend on other steps receive a higher rank. Steps with no
    /// dependencies default to rank `0`. Ranks are computed via a longest-path
    /// topological ordering (Kahn's algorithm) over the process step edges.
    fn build_process_step_ranks<'id>(
        processes: &Processes<'id>,
        process_step_edges: &ProcessStepEdges<'id>,
    ) -> ProcessStepRanks<'id> {
        // Collect all process step node IDs in declaration order so that steps
        // without dependencies still receive a rank.
        let step_node_ids: Vec<NodeId<'id>> = processes
            .values()
            .flat_map(|process_diagram| process_diagram.steps.keys())
            .map(|step_id| NodeId::from(step_id.as_ref().clone()))
            .collect();
        let node_count = step_node_ids.len();

        // Assign each step node a numeric index.
        let node_to_index: Map<NodeId<'id>, usize> = step_node_ids
            .iter()
            .enumerate()
            .map(|(index, node_id)| (node_id.clone(), index))
            .collect();

        // Build adjacency list and in-degrees from the process step edges.
        let (adjacency, mut in_degree) = process_step_edges.iter().fold(
            (vec![Vec::new(); node_count], vec![0usize; node_count]),
            |(mut adjacency, mut in_degree), edge| {
                if let (Some(&from_idx), Some(&to_idx)) =
                    (node_to_index.get(&edge.from), node_to_index.get(&edge.to))
                {
                    adjacency[from_idx].push(to_idx);
                    in_degree[to_idx] += 1;
                }
                (adjacency, in_degree)
            },
        );

        // Longest-path ranks via Kahn's algorithm. Nodes that remain part of a
        // cycle are never dequeued and keep their default rank of `0`.
        let mut ranks: Vec<u32> = vec![0; node_count];
        let mut queue: std::collections::VecDeque<usize> = in_degree
            .iter()
            .enumerate()
            .filter(|(_index, in_degree_item)| **in_degree_item == 0)
            .map(|(index, _in_degree_item)| index)
            .collect();
        while let Some(from_idx) = queue.pop_front() {
            for &to_idx in &adjacency[from_idx] {
                let candidate_rank = ranks[from_idx] + 1;
                if candidate_rank > ranks[to_idx] {
                    ranks[to_idx] = candidate_rank;
                }
                in_degree[to_idx] -= 1;
                if in_degree[to_idx] == 0 {
                    queue.push_back(to_idx);
                }
            }
        }

        step_node_ids
            .into_iter()
            .enumerate()
            .map(|(index, node_id)| (node_id, ProcessStepRank::new(ranks[index])))
            .collect()
    }
}
