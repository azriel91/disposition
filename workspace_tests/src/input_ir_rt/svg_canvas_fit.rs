use disposition::{
    input_ir_model::IrDiagramAndIssues,
    input_model::InputDiagram,
    ir_model::IrDiagram,
    svg_model::{SvgContentTransform, SvgElements},
    taffy_model::{DiagramLod, Dimension, DimensionAndLod},
};
use disposition_input_ir_rt::{
    EdgeAnimationActive, InputDiagramMerger, InputToIrDiagramMapper, IrToTaffyBuilder,
    SvgElementsToSvgMapper, TaffyToSvgElementsMapper,
};
use kurbo::{BezPath, Rect, Shape};

/// Symmetric interaction whose edges are routed outside the laid out nodes.
const INPUT_DIAGRAM_EDGES_BEYOND_NODES: &str = "
things:
  t_a: {}
  t_b: {}
  t_c: {}
  t_d: {}
  t_e: {}

thing_interactions:
  edge_ix__t_a__t_b:
    kind: symmetric
    things:
      - t_a
      - t_e
      - t_b
      - t_c
      - t_d

render_options:
  interaction_edge_path_mode: single
";

/// Diagram whose edges are within the laid out nodes' area.
const INPUT_DIAGRAM_EDGES_WITHIN_NODES: &str = "
things:
  t_a: {}
  t_b: {}

thing_dependencies:
  edge_dep__t_a__t_b:
    kind: sequence
    things:
      - t_a
      - t_b
";

/// Number of pixels of floating point error allowed in coordinates.
const TOLERANCE: f64 = 0.01;

#[test]
fn edges_above_and_below_grow_the_canvas_height() {
    let svg_elements = svg_elements_build(INPUT_DIAGRAM_EDGES_BEYOND_NODES, Dimension::NoLimit);

    assert!(svg_elements.content_transform.translate_y > 0.0);
    assert_eq!(1.0, svg_elements.content_transform.scale);
    assert_edges_within_canvas(&svg_elements);
}

#[test]
fn edges_left_and_right_grow_the_canvas_width() {
    let input_diagram = format!("{INPUT_DIAGRAM_EDGES_BEYOND_NODES}  rank_dir: left_to_right\n");
    let svg_elements = svg_elements_build(&input_diagram, Dimension::NoLimit);

    assert!(svg_elements.content_transform.translate_x > 0.0);
    assert_eq!(1.0, svg_elements.content_transform.scale);
    assert_edges_within_canvas(&svg_elements);
}

#[test]
fn edges_beyond_a_set_dimension_scale_the_content_down() {
    let dimension = Dimension::Custom {
        width: 470.0,
        height: 140.0,
    };
    let svg_elements = svg_elements_build(INPUT_DIAGRAM_EDGES_BEYOND_NODES, dimension);

    assert!(f64::from(svg_elements.svg_width) <= 470.0 + TOLERANCE);
    assert!(f64::from(svg_elements.svg_height) <= 140.0 + TOLERANCE);
    assert!(svg_elements.content_transform.scale < 1.0);
    assert_edges_within_canvas(&svg_elements);
}

#[test]
fn edges_within_a_set_dimension_grow_the_canvas_without_scaling() {
    let svg_elements = svg_elements_build(INPUT_DIAGRAM_EDGES_BEYOND_NODES, Dimension::_2xl);

    assert!(svg_elements.content_transform.translate_y > 0.0);
    assert_eq!(1.0, svg_elements.content_transform.scale);
    assert_edges_within_canvas(&svg_elements);
}

#[test]
fn transformed_content_is_wrapped_in_a_group() {
    let svg_elements = svg_elements_build(INPUT_DIAGRAM_EDGES_BEYOND_NODES, Dimension::NoLimit);
    let SvgContentTransform {
        translate_x,
        translate_y,
        scale,
    } = svg_elements.content_transform;

    let svg = SvgElementsToSvgMapper::map(&svg_elements);

    let group_open =
        format!("<g transform=\"translate({translate_x} {translate_y}) scale({scale})\">");
    assert!(svg.contains(&group_open));
    assert!(svg.ends_with("</g></svg>"));
}

#[test]
fn content_within_the_canvas_is_not_transformed() {
    let svg_elements = svg_elements_build(INPUT_DIAGRAM_EDGES_WITHIN_NODES, Dimension::NoLimit);

    let svg = SvgElementsToSvgMapper::map(&svg_elements);

    assert_eq!(
        SvgContentTransform::IDENTITY,
        svg_elements.content_transform
    );
    assert!(!svg.contains(") scale("));
}

fn svg_elements_build(input_diagram: &str, dimension: Dimension) -> SvgElements<'static> {
    let overlay_diagram = serde_saphyr::from_str::<InputDiagram>(input_diagram).unwrap();
    let merged = InputDiagramMerger::merge(InputDiagram::base(), &overlay_diagram);
    let IrDiagramAndIssues { diagram, .. } = InputToIrDiagramMapper::map(&merged);
    let diagram: IrDiagram<'static> = diagram.into_static();

    let dimension_and_lods = vec![DimensionAndLod::new(dimension, DiagramLod::Normal)];
    let ir_to_taffy_builder = IrToTaffyBuilder::builder()
        .with_ir_diagram(&diagram)
        .with_dimension_and_lods(dimension_and_lods)
        .build();
    let taffy_node_mappings = ir_to_taffy_builder
        .build()
        .expect("Expected taffy_node_mappings to be built.")
        .next()
        .expect("Expected one `TaffyNodeMappings`.");

    TaffyToSvgElementsMapper::map(&diagram, &taffy_node_mappings, EdgeAnimationActive::Always)
}

/// Asserts that every edge's focus outline and halo rails are drawn within the
/// SVG canvas.
fn assert_edges_within_canvas(svg_elements: &SvgElements<'static>) {
    let SvgContentTransform {
        translate_x,
        translate_y,
        scale,
    } = svg_elements.content_transform;
    let translate_x = f64::from(translate_x);
    let translate_y = f64::from(translate_y);
    let scale = f64::from(scale);
    let svg_width = f64::from(svg_elements.svg_width);
    let svg_height = f64::from(svg_elements.svg_height);

    assert!(!svg_elements.svg_edge_infos.is_empty());
    svg_elements
        .svg_edge_infos
        .iter()
        .for_each(|svg_edge_info| {
            [
                &svg_edge_info.locus_path_d,
                &svg_edge_info.halo_outline_rail_a_path_d,
                &svg_edge_info.halo_outline_rail_b_path_d,
            ]
            .into_iter()
            .filter(|path_d| !path_d.is_empty())
            .for_each(|path_d| {
                let bez_path = BezPath::from_svg(path_d).expect("Expected a valid path.");
                let Rect { x0, y0, x1, y1 } = bez_path.bounding_box();
                let edge_id = &svg_edge_info.edge_id;

                assert!(
                    x0 * scale + translate_x >= -TOLERANCE
                        && y0 * scale + translate_y >= -TOLERANCE
                        && x1 * scale + translate_x <= svg_width + TOLERANCE
                        && y1 * scale + translate_y <= svg_height + TOLERANCE,
                    "`{edge_id}` is drawn beyond the {svg_width}x{svg_height} canvas: \
                     x {x0}..{x1}, y {y0}..{y1}"
                );
            });
        });
}
