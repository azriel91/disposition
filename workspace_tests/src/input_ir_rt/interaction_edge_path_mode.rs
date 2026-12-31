use disposition::{
    input_ir_model::IrDiagramAndIssues,
    input_model::InputDiagram,
    ir_model::IrDiagram,
    model_common::{id, Id},
    svg_model::SvgElements,
    taffy_model::DimensionAndLod,
};
use disposition_input_ir_rt::{
    EdgeAnimationActive, InputDiagramMerger, InputToIrDiagramMapper, IrToTaffyBuilder,
    TaffyToSvgElementsMapper,
};

use crate::input_ir_rt::INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE;

/// Followers in `0071`, with the leader that each follower's path is taken
/// from.
const FOLLOWERS_AND_LEADERS: [(&str, &str); 3] = [
    ("edge_ix_client_server__1", "edge_ix_client_server__0"),
    ("edge_ix_server_database__1", "edge_ix_server_database__0"),
    ("edge_ix_client_self__1", "edge_ix_client_self__0"),
];

#[test]
fn single_mode_shares_paths_within_each_interaction_edge_group() {
    let diagram = ir_diagram_build(INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE);

    let followers_and_leaders = diagram
        .edge_path_shares
        .iter()
        .map(|(edge_id_follower, edge_id_leader)| {
            (edge_id_follower.as_str(), edge_id_leader.as_str())
        })
        .collect::<Vec<(&str, &str)>>();

    assert_eq!(FOLLOWERS_AND_LEADERS.to_vec(), followers_and_leaders);
}

#[test]
fn split_mode_does_not_share_paths() {
    let input_diagram = split_mode_input_diagram();
    let diagram = ir_diagram_build(&input_diagram);
    let svg_elements = svg_elements_build(&diagram);

    assert!(diagram.edge_path_shares.is_empty());
    assert!(!svg_elements.css.contains("--visibility"));
}

#[test]
fn single_mode_follower_path_runs_opposite_to_the_leader_path() {
    let diagram = ir_diagram_build(INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE);
    let svg_elements = svg_elements_build(&diagram);

    FOLLOWERS_AND_LEADERS
        .iter()
        .for_each(|&(edge_id_follower, edge_id_leader)| {
            let (follower_start, follower_end) =
                path_start_and_end(&svg_elements, edge_id_follower);
            let (leader_start, leader_end) = path_start_and_end(&svg_elements, edge_id_leader);

            assert_eq!(leader_end, follower_start, "{edge_id_follower}");
            assert_eq!(leader_start, follower_end, "{edge_id_follower}");
        });
}

#[test]
fn single_mode_stacks_the_descriptions_of_edges_that_share_a_path() {
    let diagram = ir_diagram_build(INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE);
    let svg_elements = svg_elements_build(&diagram);

    let description_rect = |edge_id: &str| {
        svg_elements
            .edge_description_infos
            .iter()
            .find(|description| description.edge_id.as_str() == edge_id)
            .map(|description| {
                (
                    description.x,
                    description.y,
                    description.width,
                    description.height,
                )
            })
            .expect("Expected description to exist.")
    };

    assert_eq!(
        description_rect("edge_ix_client_server__0"),
        description_rect("edge_ix_client_server__1"),
    );
}

#[test]
fn single_mode_places_both_labels_of_a_node_face_in_the_same_position() {
    let diagram = ir_diagram_build(INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE);
    let svg_elements = svg_elements_build(&diagram);

    let labels = |edge_id: &str| {
        svg_elements
            .edge_label_infos
            .iter()
            .find(|label| label.edge_id.as_str() == edge_id)
            .expect("Expected labels to exist.")
    };
    let leader = labels("edge_ix_client_server__0");
    let follower = labels("edge_ix_client_server__1");

    // The leader travels from the client to the server, and the follower
    // travels back, so the leader's `from` label is at the same node face as
    // the follower's `to` label.
    let leader_from = leader.from_label.as_ref().expect("Expected `from` label.");
    let follower_to = follower.to_label.as_ref().expect("Expected `to` label.");

    assert_eq!(
        (leader_from.x, leader_from.y),
        (follower_to.x, follower_to.y)
    );
}

#[test]
fn single_mode_shows_one_edge_of_a_shared_path_at_a_time() {
    let diagram = ir_diagram_build(INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE);
    let svg_elements = svg_elements_build(&diagram);

    let classes_leader = tailwind_classes(&svg_elements, id!("edge_ix_client_server__0"));
    let classes_follower = tailwind_classes(&svg_elements, id!("edge_ix_client_server__1"));

    assert!(classes_leader.contains("animate-[edge-ix-client-server--0--visibility_"));
    assert!(!classes_leader.contains("[clip-path:inset(100%)]"));
    assert!(classes_follower.contains("animate-[edge-ix-client-server--1--visibility_"));
    assert!(classes_follower.contains("[clip-path:inset(100%)]"));
    assert!(svg_elements
        .css
        .contains("@keyframes edge-ix-client-server--0--visibility { 0.0% { clip-path: none; }"));
    assert!(svg_elements.css.contains(
        "@keyframes edge-ix-client-server--1--visibility { 0.0% { clip-path: inset(100%); }"
    ));
}

#[test]
fn single_mode_animates_visibility_when_a_process_step_is_focused() {
    let input_diagram = "\
things:
  t_client: {}
  t_server: {}
thing_interactions:
  edge_ix_client_server:
    kind: symmetric
    things: [t_client, t_server]
processes:
  proc_fetch:
    steps:
      proc_fetch_step_items: Items
    step_thing_interactions:
      proc_fetch_step_items: [edge_ix_client_server]
render_options:
  interaction_edge_path_mode: single
";
    let diagram = ir_diagram_build(input_diagram);
    let svg_elements = svg_elements_build_with(&diagram, EdgeAnimationActive::OnProcessStepFocus);

    let classes_follower = tailwind_classes(&svg_elements, id!("edge_ix_client_server__1"));

    assert!(classes_follower.contains(
        "group-has-[#proc_fetch_step_items:focus-within]:\
         animate-[edge-ix-client-server--1--visibility_"
    ));
}

/// Returns `0071` with each interaction edge drawn along a separate path.
fn split_mode_input_diagram() -> String {
    INPUT_DIAGRAM_0071_INTERACTION_EDGE_PATH_MODE_SINGLE.replace(
        "interaction_edge_path_mode: single",
        "interaction_edge_path_mode: split",
    )
}

fn ir_diagram_build(input_diagram: &str) -> IrDiagram<'static> {
    let overlay_diagram = serde_saphyr::from_str::<InputDiagram>(input_diagram).unwrap();
    let merged = InputDiagramMerger::merge(InputDiagram::base(), &overlay_diagram);
    let IrDiagramAndIssues { diagram, .. } = InputToIrDiagramMapper::map(&merged);
    diagram.into_static()
}

fn svg_elements_build(diagram: &IrDiagram<'static>) -> SvgElements<'static> {
    svg_elements_build_with(diagram, EdgeAnimationActive::Always)
}

fn svg_elements_build_with(
    diagram: &IrDiagram<'static>,
    edge_animation_active: EdgeAnimationActive,
) -> SvgElements<'static> {
    let dimension_and_lods = vec![DimensionAndLod::default_2xl()];
    let ir_to_taffy_builder = IrToTaffyBuilder::builder()
        .with_ir_diagram(diagram)
        .with_dimension_and_lods(dimension_and_lods)
        .build();
    let taffy_node_mappings = ir_to_taffy_builder
        .build()
        .expect("Expected taffy_node_mappings to be built.")
        .next()
        .expect("Expected one `TaffyNodeMappings`.");

    TaffyToSvgElementsMapper::map(diagram, &taffy_node_mappings, edge_animation_active)
}

/// Returns the first and last points of an edge's path.
fn path_start_and_end(svg_elements: &SvgElements<'static>, edge_id: &str) -> (String, String) {
    let svg_edge_info = svg_elements
        .svg_edge_infos
        .iter()
        .find(|svg_edge_info| svg_edge_info.edge_id.as_str() == edge_id)
        .expect("Expected edge to exist.");
    let mut points = svg_edge_info
        .path_d
        .split(|c: char| c.is_ascii_alphabetic() || c.is_whitespace())
        .filter(|point| !point.is_empty());
    let point_start = points.next().expect("Expected a start point.").to_string();
    let point_end = points
        .next_back()
        .expect("Expected an end point.")
        .to_string();
    (point_start, point_end)
}

fn tailwind_classes<'f>(svg_elements: &'f SvgElements<'static>, edge_id: Id<'static>) -> &'f str {
    svg_elements
        .tailwind_classes
        .get(&edge_id)
        .map(String::as_str)
        .expect("Expected edge to have tailwind classes.")
}
