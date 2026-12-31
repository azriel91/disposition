# Taffy Node Hierarchy

The taffy tree represents the entire diagram layout. It is built by `IrToTaffyBuilder` in
[`crate/input_ir_rt/src/ir_to_taffy_builder.rs`](crate/input_ir_rt/src/ir_to_taffy_builder.rs) and
is used to compute SVG node and text coordinates (`TaffyNodeMappings`).

The tree has one root and two major kinds of node: **inbuilt container nodes** (always-present
structural nodes) and **diagram nodes** (one taffy sub-tree per node in the user's `IrDiagram`).


## Inbuilt Container Nodes

The following structural nodes are always present at the top of the tree regardless of diagram
content:

```yaml
Root:
  TagsContainer:
    # [rank containers for tags]
    #   [tag diagram nodes]
  ThingsAndProcessesContainer:
    ProcessesContainer:
      # [rank containers for processes]
      #   [process diagram nodes]
    ThingsContainer:
      # [rank containers for things]
      #   [thing diagram nodes]
```

`TagsContainer`, `ThingsContainer`, and `ProcessesContainer` each have their flex direction
**inverted** from the direction the user configured. This inversion is intentional: rank
sub-containers carry the user's configured direction (e.g. `Row`), so the parent that stacks those
rank containers must use the perpendicular direction (`Column`) to make them stack correctly.


## Rank Containers

Top-level nodes are grouped by their `NodeRank`. For each distinct rank value a separate **rank
container** taffy node is created. All diagram nodes at rank `n` are placed as direct children of
the rank `n` container, and rank containers are placed as children of the relevant inbuilt container
(`TagsContainer`, `ProcessesContainer`, or `ThingsContainer`).

The same grouping applies recursively inside container diagram nodes: the direct children of a
container diagram node are grouped by their rank value, and a dedicated rank container is created
for each rank at that nesting level. See [Container diagram nodes](#container-diagram-nodes-rect-shape)
below for the exact sub-tree shape.

Edge spacer nodes may also be inserted into rank containers. See `edge_spacers.md` for details.


## Leaf Diagram Nodes (Rect Shape)

A diagram node that has no children and uses a rectangular shape maps to a single taffy leaf node:

    text_node    (leaf, DiagramNodeCtx context, measured for text size)

Stored as `NodeToTaffyNodeIds::Leaf { text_node_id }`.


## Markdown Content Nodes

When rendering at `DiagramLod::Normal` and a node has a description, the single `text_node` is
replaced by an `md_content_node` sub-tree that renders markdown with inline images:

```yaml
md_content_node:          # (flex column, wraps md blocks)
  block_row_0:            # (flex row, wraps first block)
    word_leaf_0: {}       # (leaf, MdToken context, measured for individual token)
    word_leaf_1: {}       # (leaf, MdToken context)
    # ...
  block_row_1:            # (flex row, wraps second block)
    word_leaf_2: {}       # (leaf, MdToken context)
    image_leaf_0: {}      # (leaf, MdImage context, fixed size from image dimensions)
    word_leaf_3: {}       # (leaf, MdToken context)
    # ...
  # ...
```

This structure is built by `MdBlocksParser` (which parses markdown into `MdBlock` structures) and
`MdNodeBuilder` (which creates the taffy sub-tree). Each word or whitespace span becomes a separate
`MdToken` leaf, and each image becomes an `MdImage` leaf with fixed dimensions.

After layout is computed, `MdSpansComputer::compute` walks the layout tree and merges adjacent
word leaves on the same line into consolidated text spans for rendering, while image leaves are
converted directly to image spans.

Stored as `NodeToTaffyNodeIds::MdContent { md_node_taffy_ids }`, where `md_node_taffy_ids` is an
`MdNodeTaffyIds` struct containing the `content_node_id` and a vector of `MdBlockTaffyIds` (one per
block row, each holding the row's `block_row_node_id` and `token_node_ids`).


## Leaf Diagram Nodes (Circle Shape)

A diagram node that has no children and uses a circular shape maps to a small sub-tree:

```yaml
wrapper_node:      # (flex row, align items center, gap 4px)
  circle_node: {}  # (fixed square size = diameter, flex_shrink 0)
  text_node: {}    # (leaf, DiagramNodeCtx context, measured for text size)
```

Stored as `NodeToTaffyNodeIds::LeafWithCircle { wrapper_node_id, circle_node_id, text_node_id }`.

The `wrapper_node` lays the circle and the text side-by-side in a row, vertically centred.


## Container Diagram Nodes (Rect Shape)

A diagram node that has children and uses a rectangular shape maps to:

```yaml
wrapper_node:              # (flex column, wrapper_style)
  text_node: {}            # (leaf, DiagramNodeCtx context)
  rank_container_0:        # (child_container_style, children at rank 0)
    # [child diagram nodes at rank 0]
    # [edge spacer nodes at rank 0, if any]
  rank_container_1:        # (child_container_style, children at rank 1)
    # [child diagram nodes at rank 1]
    # [edge spacer nodes at rank 1, if any]
  # ...
```

Stored as `NodeToTaffyNodeIds::Wrapper { wrapper_node_id, text_node_id }`.

The `wrapper_node` is always `flex_direction: Column` so the label and the rank sub-containers
stack vertically. Each `rank_container_n` uses the user-configured flex direction for its children.


## Container Diagram Nodes (Circle Shape)

A diagram node that has children and uses a circular shape maps to:

```yaml
wrapper_node:              # (flex column, wrapper_style)
  label_wrapper_node:      # (flex row, align items center, gap 4px)
    circle_node: {}        # (fixed square size = diameter, flex_shrink 0)
    text_node: {}          # (leaf, DiagramNodeCtx context)
  rank_container_0:        # (child_container_style, children at rank 0)
    # [child diagram nodes at rank 0]
  rank_container_1:        # (child_container_style, children at rank 1)
    # [child diagram nodes at rank 1]
  # ...
```

Stored as
`NodeToTaffyNodeIds::WrapperCircle { wrapper_node_id, label_wrapper_node_id, circle_node_id, text_node_id }`.

The `label_wrapper_node` mirrors the leaf-with-circle layout (circle + text in a row, centred), and
the rank containers below it follow the same pattern as the rect-shape container.


## Process Step Graph (git-graph layout)

A process whose steps have a [`ProcessStepGraph`](crate/ir_model/src/process/process_step_graph.rs)
does **not** use rank containers for its steps. Instead its `wrapper_node` holds
the process label followed by one **step row** per step (ordered by row), where
each row places the step circle in its lane and the step label in a shared,
left-aligned text column:

```yaml
process_wrapper_node:        # flex column
  process_text_node: {}
  step_row:                  # flex row, align items center -- one per step
    lane_gutter:             # fixed width = lane_count * LANE_WIDTH
      circle_node: {}        # margin-left places the circle in its lane
    text_node: {}            # step label (md_content_node sub-tree), aligned text column
  # ...
```

Each step is stored as a `NodeToTaffyNodeIds::ProcessStepGraphLeaf` (the circle
is nested inside the gutter rather than being a direct sibling of the text, so
text-span offsets are computed differently than for `LeafWithCircle`) and is
**not** wrapped in an envelope. Connector lines between steps are drawn afterward
by `ProcessStepGraphEdgesBuilder`. See `process_step_graph.md` for the full
algorithm.


## Edge Description Containers

For each edge that has an entry in `edge_descs` and whose two divergent ancestors at the LCA
level belong to the same entity type, an **edge description container** is interleaved among the
rank containers at that LCA level. It sits as a sibling of rank containers inside `ThingsContainer`,
`TagsContainer`, or `ProcessesContainer` (at the top level), or inside a container diagram node's
`wrapper_node` (at a nested level).

```yaml
ThingsContainer:        # or TagsContainer / ProcessesContainer / wrapper_node
  rank_container_0:
    # [diagram nodes at rank 0]
  edge_description_container:   # (same style as rank containers, no TaffyNodeCtx)
    edge_description:            # (leaf, EdgeDescriptionCtx context, measured for text)
    # [spacer leaves for crossing edges, if any]
  rank_container_1:
    # [diagram nodes at rank 1]
  # ...
```

The **edge description container** uses the same `rank_container_style` as the surrounding rank
containers (i.e. `taffy_container_style` for the relevant entity type), except that a
`RowReverse`/`ColumnReverse` direction (under `rank_dir: bottom_to_top`/`right_to_left`) is
stripped down to plain `Row`/`Column` (`EdgeDescriptionBuilder::container_style_build`): the
container's children are freshly sorted into visual order every time, unlike ordinary rank
containers whose sibling order is separately corrected for the reversed direction, so a reversed
direction here would instead render them back to front. It carries no `TaffyNodeCtx` (same as
rank containers). See `edge_descriptions.md` -- Same-Rank (Cycle Edge) Placement for the
same-rank (cycle edge) case, whose container additionally inverts the axis.

The **edge description leaf** (`edge_description`) is a child of the container. It carries
`TaffyNodeCtx::EdgeDescription(EdgeDescriptionCtx { edge_id })` and is measured at
`DiagramLod::Normal` using the description text from `edge_descs`. Its computed layout position
is used by `SvgEdgeDescriptionsBuilder` to produce `SvgEdgeDescriptionInfo` values.

Any other edge whose rank span crosses the position of this container receives an
`EdgeSpacer` leaf child inside the container (see `edge_spacers.md`).


## Edge Grid Routers

An **edge grid router** is an empty leaf that makes room between two node ranks for the edges that cross the gap.

```yaml
ThingsContainer:          # or TagsContainer / ProcessesContainer / wrapper_node
  rank_container_0:
    # [diagram nodes at rank 0]
  edge_description_container: # if the gap has edge descriptions
  edge_grid_router_0:         # one row per edge crossing the gap
  rank_container_1:
    # [diagram nodes at rank 1]
```

The router is as long as `2 * 11 + (rows - 1) * edge_grid_size` px along the rank axis, where the 11 px at each end keeps bends clear of arrow heads. It stretches across its parent on the cross axis.

A gap with descriptions of U-shaped edges has up to three routers, so that each description is next to its edge's nodes. The router between a rank and the descriptions of the rank's U-shaped edges is `TO_PROTRUSION_MIN_PX + ARC_RADIUS + rows * edge_grid_size` px long. See [U-Shaped Edges](edge_descriptions.md#u-shaped-edges) for the order of the items.

A router sits in one of three places:

- **Between two items**: the space between the items is the larger of the flex `gap` and the router's length.
- **Before the first item**: the parent grows by the router's length.
- **After the last item**: the parent grows by the router's length.

The last two apply when edges turn outside the first or last rank, e.g. a self loop. A container's label counts as an item when the label and the ranks are siblings.

`EdgeGridRouterBuilder::gaps_overlap` sets a `-gap` margin on the item next to each router. The margin is not set on the router, because `taffy` sizes a parent wrongly when an item's size plus margins is negative.

For a router between two items, `center_offset` moves its rows to the middle of the space between the two items.

`TaffyNodeMappings::edge_grid_router_taffy_nodes` lists each router with the edges that have a row in it. See [Edge Grid Routing](edge_paths.md#edge-grid-routing) for how rows are assigned to edges.


## Envelope Node

Every diagram node is wrapped in an **envelope node** -- a CSS Grid container that reserves
face-wrapper slots for edge label text on each of the four sides of the node.  The envelope
uses a 3x3 grid, with the center cell holding the node's own content and four edge-wrapper
cells on the cardinal faces.  The four corner cells are left empty.

```yaml
envelope_node:               # (grid 3x3, auto-sized columns and rows)
  edge_wrapper_top:          # row 1, col 2 -- flex row, label leaves for Top edges
  edge_wrapper_left:         # row 2, col 1 -- flex column, label leaves for Left edges
  diagram_node_wrapper_node: # row 2, col 2 -- the node's own content sub-tree
  edge_wrapper_right:        # row 2, col 3 -- flex column, label leaves for Right edges
  edge_wrapper_bottom:       # row 3, col 2 -- flex row, label leaves for Bottom edges
```

All four corner cells (row 1 col 1, row 1 col 3, row 3 col 1, row 3 col 3) are empty and
occupy zero space.  When no edges attach to a face the corresponding `edge_wrapper_*` node
has no children and collapses to zero size.

The `diagram_node_wrapper_node` is given explicit `grid_row: line(2)` / `grid_column: line(2)`
placement (via `set_style`) after it is created, so it always lands in the center cell
regardless of the order in which children are appended to `envelope_node`.

Because grid tracks are `auto`-sized, the center cell expands to accommodate whichever
adjacent cell is largest.  For example, if the `edge_wrapper_top` label is wide, column 2
grows to fit it, and `diagram_node_wrapper_node` stretches to fill that wider column.

Each label leaf inside an `edge_wrapper_*` node is created with `TaffyNodeCtx::EdgeLabel`
context so it is measured for text during layout.  Faces that have no edges still produce an
`edge_wrapper_*` node (but with zero children), keeping the grid structure consistent.


## Taffy Node Styles

### Container Style (`taffy_container_style`)

Used for inbuilt containers, rank containers at the top level, and leaf diagram nodes.

- `display: Flex`
- `border: 1px`
- `align_items: Stretch`, `align_content: Start`, `justify_items: Start`, `justify_content: Start`
- `flex_direction`: from node layout
- `flex_wrap`: from node layout
- `gap`: from node layout
- `margin`, `padding`: from `NodeLayout::Flex` or `NodeLayout::Leaf`

### Wrapper Style (`taffy_wrapper_node_styles` -- `wrapper_style` field)

Used for the outer `wrapper_node` of container diagram nodes (both rect and circle shapes).

- `display: Flex`
- `flex_direction: Column` (always column -- text label and rank sub-containers stack vertically)
- `flex_wrap: NoWrap`
- `align_items: FlexStart` (and related alignment fields)
- `margin`, `padding`, `border`: from node layout

### Text Style (`taffy_wrapper_node_styles` -- `text_style` field)

Used for the `text_node` that lives inside a `wrapper_node`.

- `padding` left/right: from node layout
- `padding` top/bottom: zero (to avoid double-counting with the wrapper node's padding)

### Child Container Style (`taffy_wrapper_node_styles` -- `child_container_style` field)

Used for rank sub-containers that sit inside a container diagram node.

- `display: Flex`
- `flex_shrink: 0` (prevents the container from compressing below its content size)
- `flex_direction`: from node layout (the user-configured direction for children)
- `flex_wrap`: from node layout
- `gap`: from node layout


## TaffyNodeCtx Variants

Each taffy node optionally carries a context value. The context is used during layout measurement
and post-layout coordinate extraction.

- `TaffyNodeCtx::MdToken(MdTokenCtx { text, .. })` -- attached to word / text-fragment leaves
  inside an `md_content_node` sub-tree. Diagram node text (name, and description at
  `DiagramLod::Normal`) is always rendered through this markdown path, so the `text_node` of every
  diagram node wraps an `md_content_node` whose leaves carry this context. Measured individually
  based on the fragment text and markdown style.
- `TaffyNodeCtx::MdImage(MdImageCtx { src, .. })` -- attached to image leaves inside an
  `md_content_node` sub-tree. Sized by `MdImageSizer::compute_size`.
- `TaffyNodeCtx::EdgeSpacer(EdgeSpacerCtx { edge_id, rank })` -- attached to spacer leaf nodes
  inserted to help route edge paths.
- `TaffyNodeCtx::EdgeLabel(EdgeLabelCtx { edge_id, node_id })` -- attached to edge label leaf
  nodes inside `edge_wrapper_*` cells of the envelope node. Measured at `DiagramLod::Normal`
  using the `from` or `to` text of the edge's `EdgeLabel`.
- `TaffyNodeCtx::EdgeDescription(EdgeDescriptionCtx { edge_id })` -- attached to the
  `edge_description` leaf node inside an `edge_description_container`. Measured at
  `DiagramLod::Normal` using the edge's description from `edge_descs`.
- `None` -- structural nodes carry no context. This includes `wrapper_node`, `circle_node`,
  `label_wrapper_node`, rank containers, `edge_description_container` nodes, and all inbuilt
  containers.


## Text Measurement

Text nodes are measured during `taffy_tree.compute_layout_with_measure(...)` via
`IrToTaffyBuilder::node_size_measure`.

The text content depends on the diagram level of detail (`DiagramLod`):

Node text is always rendered through an `md_content_node` sub-tree (see
`TaffyDiagramNodeBuilder::text_leaf_build`); the level of detail only changes what text that
sub-tree holds:

- `DiagramLod::Simple`: the node name only.
- `DiagramLod::Normal`: the node name, with the description appended when one exists.

Each `MdToken` leaf is measured individually based on its text content and markdown style (bold,
italic, heading level, etc.). `MdImage` leaves have fixed sizes determined by
`MdImageSizer::compute_size` from the image's intrinsic dimensions or explicit width/height
attributes.

Width is estimated using a monospace character width ratio
(`MONOSPACE_CHAR_WIDTH_RATIO * TEXT_FONT_SIZE`). The estimator computes wrapped line widths and
line counts from the available width constraint, then converts them to pixel dimensions that taffy
uses to size the node.

Syntax highlighting spans are computed **after** layout is complete, not during measurement, to
avoid redundant work during the iterative constraint-solving phase. For markdown content,
`MdSpansComputer::compute` merges adjacent word leaves on the same rendered line into consolidated
text spans and converts image leaves to image spans.


## Node ID Maps

Two maps are maintained alongside the taffy tree to allow fast look-up in both directions:

- `node_id_to_taffy`: given a diagram `NodeId`, returns the `NodeToTaffyNodeIds` variant for that
  node (containing all taffy `NodeId` values for its sub-tree).
- `taffy_id_to_node`: given a taffy `NodeId`, returns the diagram `NodeId` it belongs to. This
  reverse map is used when traversing the computed layout to extract positions.
