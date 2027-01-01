# Edge Paths

1. Nodes are connected to other nodes via edges
2. Nodes are laid out in a flex layout with recursive flex layout containers
3. Between nodes, "spacer nodes" may be inserted, which serve as coordinate markers for edge paths, so that when edge paths are calculated, the path is routed through spacer nodes to avoid drawing lines over the diagram nodes.
4. Nodes have a `NodeRank` that positions them along the rank axis within their container level. Ranks are stored in [`NodeRanksNested`](crate/ir_model/src/node/node_ranks_nested.rs), which holds a rank map for the root level and for each container node's direct children. Dependency edges that cross container boundaries are attributed to the lowest common ancestor (LCA) level. See [Node Rank Calculation](#node-rank-calculation) for details.
5. Part of the information gathered for calculating spacer nodes is collecting a `BTreeMap<NodeRank, Vec<taffy::NodeId>>`.
6. Calculation of where to place spacer nodes is done in [`ir_to_taffy_builder.rs`](crate/input_ir_rt/src/ir_to_taffy_builder.rs), in `fn build_taffy_child_nodes_for_node_by_rank`, called by `fn build_taffy_nodes_for_node_with_child_hierarchy`. Cross-container spacers (alongside sibling children of a container that an edge passes through) are only inserted for siblings whose rank is **strictly less than** the target child's rank. Siblings at the same rank as the target are side-by-side and do not block the incoming edge path; siblings at higher ranks are beyond the target and are similarly not in the path. In particular, edges that connect to a rank-0 node inside a container require no cross-container spacers at all, because there are no siblings between the container entry and rank 0. Furthermore, **at most one spacer is created per rank group**: if multiple siblings share the same rank (and therefore occupy the same layout row), a single spacer is sufficient to route the edge around the entire row -- creating one spacer per sibling would cause the path builder to zigzag through redundant waypoints.
7. Edge path calculation is done in two passes.
8. Both passes are called in [`svg_edge_infos_builder.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/svg_edge_infos_builder.rs)
9. The first pass calculates a path between the from-node and to-node without taking into account spacer nodes, and the information from this first path is used in subsequent calculations. This is defined in [`edge_path_builder_pass_1.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_path_builder_pass_1.rs)
10. Between the first and second pass, offsets from where the edge path exits the from-node, and where it enters the to-node, are computed, so that multiple edges do not all touch the from-node / to-node at the same coordinate, for visual clarity. See the [Offset Calculation](#offset-calculation) section below for details.
11. Also, for orthogonal (strictly horizontal / vertical) edge paths, a "protrusion" length is calculated so that the paths exit the node perpendicular to the node face for some length, so that the path is not drawn directly on the node face as a tangential line. See the [Protrusion Calculation](#protrusion-calculation) section below for details.
12. Offsets are the coordinate shift to where the edge path contacts the node face.
13. Protrusion is the length that the edge path extends out of the node face, so that an edge path isn't drawn directly on a node face.
14. The second pass is defined in [`edge_path_builder_pass_2.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_path_builder_pass_2.rs)
15. The second pass computes the edge paths with the offsets and protrusion, which should result in paths that are visually non-overlapping with other paths and node content, creating visual clarity.


## Edge Curvature

The shape of each edge path is controlled by [`EdgeCurvature`](crate/model_common/src/edge/edge_curvature.rs). It is configured independently for dependency edges (`RenderOptions::dependency_edge_curvature`) and interaction edges (`RenderOptions::interaction_edge_curvature`), selected per edge group in `svg_edge_infos_builder.rs`.

The second pass (`EdgePathBuilderPass2::build`) branches on the curvature:

* `Orthogonal`: orthogonal (90-degree) lines routed through spacer waypoints, with rounded corners. This is the dependency-edge default.
* `Curved`: smooth bezier curves routed through spacer waypoints.
* `DirectStraight`: a straight line drawn directly from the `from` node to the `to` node, **ignoring spacer waypoints**.
* `DirectCurved`: a smooth bezier curve drawn directly from the `from` node to the `to` node, **ignoring spacer waypoints**. This is the interaction-edge default.

The `Direct*` variants bypass edge spacers. The spacer taffy nodes are still inserted (the taffy tree structure is unchanged), but for edges whose effective curvature `is_direct()`, the spacer nodes are built with zero `min_size` so they reserve no layout space and the layout stays compact. See [Edge Spacers](edge_spacers.md) for where this is applied.

Because `Direct*` edges skip spacer routing and protrusion (see [Protrusion Calculation](#protrusion-calculation) -- direct-curvature groups are excluded from `OrthoProtrusionCalculator` entirely), they would otherwise curve away from the node face immediately with no stub -- fine for a short unlabeled contact, but visually detached whenever the endpoint has a label (the contact point sits at the label's edge, some distance from the node's own face, per [Label-based offset](#label-based-offset) below). `EdgePathBuilderPass2::build` gives each direct-curvature endpoint a straight stub leg, sized from `OrthoProtrusionCalculator::own_envelope_clearance` (the same quantity used to size protrusions for spacer-routed edges -- the distance from the node's inner face to its envelope face on that side), before the curved/straight segment begins. The stub is `0.0` on faces with no label, so unlabeled direct edges are visually unchanged. `EdgePathBuilderPass1::build_curved_edge_path_with_stubs`/`build_straight_edge_path_with_stubs` implement this; passing `0.0` for both stub lengths reproduces the original two-point path exactly, so every other curvature/call site is unaffected.


## Node Rank Calculation

Node ranks are stored in [`NodeRanksNested`](crate/ir_model/src/node/node_ranks_nested.rs) and computed by [`NodeRanksCalculator`](crate/input_ir_rt/src/node_ranks_calculator.rs). Ranks are hierarchy-aware: each container node has its own [`NodeRanks`](crate/ir_model/src/node/node_ranks.rs) for its direct children, computed independently from other levels.


### Why hierarchy-aware ranks exist

In a nested node hierarchy, dependency edges may connect nodes at different nesting depths. A flat rank assignment would assign ranks globally, conflating unrelated nodes at different levels. By computing `NodeRanks` per level, each container's children are ranked relative to their siblings only, which correctly drives their layout position within their container.


### Concepts

- **Level**: a set of sibling nodes sharing the same parent container. The root level consists of the top-level nodes in the diagram. Each container node defines its own level for its direct children.
- **Container**: a node that has at least one direct child. Its direct children form a level with their own `NodeRanks`.
- **LCA (Lowest Common Ancestor)**: for two nodes `A` and `B`, the deepest node in the hierarchy that is an ancestor of both. For same-level siblings, the LCA is their shared parent. For top-level nodes, the LCA is the diagram root.
- **Divergent ancestor**: given two nodes and their LCA, the divergent ancestor of a node is the direct child of the LCA that is an ancestor of (or equal to) that node. It is the element at depth `lca_depth` in the node's `ancestor_chain`.
- **LCA-level edge**: for an edge `(from, to)`, the corresponding edge `(divergent_from, divergent_to)` between the two divergent ancestors at the LCA. Cross-container edges are "lifted" to the LCA level.


### Algorithm

`NodeRanksNested` is computed in four steps:

1. **Build container-to-children map.** Using [`NodeNestingInfos`](crate/ir_model/src/node/node_nesting_infos.rs), group each node under its parent container: the second-to-last element of its `ancestor_chain`, or `None` for top-level nodes.

2. **Collect dependency edges.** Dependency edges are extracted from `EdgeGroups` by checking entity types for `DependencyEdge*` variants.

3. **Lift edges to LCA level.** For each dependency edge `(from, to)`:
   - Look up `NodeNestingInfo` for both endpoints.
   - Compute the LCA depth: the length of the common prefix of the two `ancestor_chain`s.
   - Derive `divergent_from = ancestor_chain_from[lca_depth]` and `divergent_to = ancestor_chain_to[lca_depth]`.
   - Derive `lca_container = ancestor_chain_from[lca_depth - 1]` (or `None` if `lca_depth == 0`).
   - Skip edges where one node is an ancestor of the other (`lca_depth >= min chain length`).
   - Group the LCA-level edge `(divergent_from, divergent_to)` under `lca_container`.

4. **Compute ranks per level.** For each container and its direct children, run the SCC-based longest-path rank assignment using only the LCA-level edges for that container. Nodes in cycles receive the same rank.


### Example

For the hierarchy and edges:

```yaml
node_hierarchy:
  a: { a_child: {} }
  b: { b_child_0: {}, b_child_1: {} }
  c: { c_child: {} }
  d: { d_child: {} }

edges:
  edge_dep_a__b:                  { from: a,         to: b         }
  edge_dep_b_child_0__b_child_1:  { from: b_child_0, to: b_child_1 }
  edge_dep_b_child_0__c_child:    { from: b_child_0, to: c_child   }
```

Edge attribution:

- `edge_dep_a__b`: `ancestor_chain(a) = [a]`, `ancestor_chain(b) = [b]`, LCA depth = 0, LCA = root, LCA-level edge = `(a, b)` at root level.
- `edge_dep_b_child_0__b_child_1`: `ancestor_chain(b_child_0) = [b, b_child_0]`, `ancestor_chain(b_child_1) = [b, b_child_1]`, LCA depth = 1, LCA = `b`, LCA-level edge = `(b_child_0, b_child_1)` at `b`'s level.
- `edge_dep_b_child_0__c_child`: `ancestor_chain(b_child_0) = [b, b_child_0]`, `ancestor_chain(c_child) = [c, c_child]`, LCA depth = 0, LCA = root, divergent ancestors = `b` and `c`, LCA-level edge = `(b, c)` at root level.

Resulting `NodeRanksNested`:

```yaml
node_ranks_nested:
  root:
    a: 0
    b: 1
    c: 2  # LCA-lifted from edge_dep_b_child_0__c_child: b -> c
    d: 0
  containers:
    a:
      a_child: 0  # no edges in a's level
    b:
      b_child_0: 0
      b_child_1: 1
    c:
      c_child: 0  # edge_dep_b_child_0__c_child is at root level, not c's level
    d:
      d_child: 0  # no edges in d's level
```


## Offset Calculation (Label-Aligned with Slot Fallback)

Offset calculation places each edge's contact point along a node face at a position that either aligns with the edge's description label or, when no label is present, spreads contacts evenly so they do not overlap. The offset for each edge is a signed pixel distance from the face midpoint. Offsets are computed in `fn face_offsets_compute` in [`svg_edge_infos_builder.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/svg_edge_infos_builder.rs), with label spans resolved via `SvgEdgeInfosBuilder::label_face_span_compute` / `SvgEdgeInfosBuilder::taffy_node_absolute_xy_compute`, and slot-based fallback arithmetic provided by [`edge_face_contact_tracker.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_face_contact_tracker.rs).


### Why offsets exist

When multiple edges connect to the same face of a node (e.g. three edges all exit from the Bottom face), their paths would all originate from the exact same point -- the face midpoint. Offsets shift each edge's contact point along the face so the paths fan out, making individual edges visually distinguishable. When an edge has a description label rendered on the face, the offset additionally serves to route the edge path's contact point to the entry-side edge of that label, preventing the path from cutting through the label text.


### Concepts

- **Face contact**: a single edge endpoint touching a specific face of a specific node. Each edge contributes up to two contacts: one for its from-node face and one for its to-node face.
- **Slot**: an ordered position within the list of contacts on a single (node, face) pair. Slot 0 is the first sorted contact, slot 1 the second, etc.
- **Face length**: the pixel length of the face: width for `Top`/`Bottom` faces, collapsed height for `Left`/`Right` faces. Computed by `fn face_length_for_node`.
- **Gap**: the pixel spacing between adjacent contact points. Starts at 10% of the face length (`CONTACT_GAP_RATIO = 0.10`), clamped to at least 12 px (`CONTACT_GAP_MIN_PX = 12.0`, sized to clear the arrow head's 4 px half-width on both sides with margin). If `contact_count * gap > face_length`, the gap is shrunk to `face_length / contact_count` so all contacts fit.
- **Label-based offset**: when an edge has a non-zero description label node on a face (looked up from `TaffyNodeMappings::edge_label_taffy_nodes`), the contact point is routed to the entry-side edge of the label -- the side the path arrives at first. Because sibling insertion order is reversed for reversed rank directions (see [Sibling order for reversed rank directions](#sibling-order-for-reversed-rank-directions)), the entry side is the same for all rank directions:
  - `Top`/`Bottom` faces (offset along x): the left x (`label_abs_x`).
  - `Left`/`Right` faces (offset along y): the top y (`label_abs_y`).
  - `offset = label_contact - face_midpoint_along_axis` where `face_midpoint_x = node_info.x + node_info.width / 2` and `face_midpoint_y = node_info.y + node_info.height_collapsed / 2`.
  - The label-based offset is used only when the label has **actual content** -- the endpoint's `*_md_node_taffy_ids` is `Some` (non-empty label text). Every edge gets a padded label leaf with non-zero width even when it has no description, so a width check alone would always pin the contact to the leaf's pre-layout position (ordered structurally by `NodeFaceEdges`, not by where the edge geometrically approaches). Descriptionless edges therefore fall through to the slot-based fallback, which knows the real post-layout positions and orders contacts by approach side.
  - `SvgEdgeInfosBuilder::label_face_span_compute` resolves not just this entry-side offset but the label's **full occupied span** (`LabelFaceSpan { near, far }`, both already adjusted by the halo pullback/push described above) -- the far edge is used by the slot-based fallback below to steer other edges clear of real label boxes.

- **~~Bidirectional pair offset~~ (removed)**: `kind: symmetric` interactions/dependencies produce a forward (`EdgeType::PairRequest`) and reverse (`EdgeType::PairResponse`) edge pair. `EdgePathBuilderPass2::build` used to additionally shift each unlabeled endpoint by `node.width` (or `height_collapsed` for `Left`/`Right` faces) `* BIDIRECTIONAL_OFFSET_RATIO (0.1)`, in a direction fixed by `PairRequest`/`PairResponse`, so the two arrows of an unlabeled pair wouldn't land on the exact same face-midpoint line. This is now redundant: `face_offsets_compute` already registers each direction of a symmetric pair as its own `FaceContactEntry` and spreads every contact on a face -- label-based or slot-fallback -- via `EdgeFaceContactTracker::offset_for_index`, so both directions are separated before pass 2 ever runs. Applying the shift on top double-counted that separation and could push one pair member's contact onto an unrelated edge's already-correct slot (e.g. a same-face self-loop pair colliding with the next sequence edge's contact). It also made the `edge-routing` CLI diagnostic (which reads `face_offsets_by_node_face` directly, before this pass-2-only shift) silently stale for any `Pair*` edge whose contact wasn't label-based. The block, `BIDIRECTIONAL_OFFSET_RATIO`, and the `EdgeFaceOffset`/`EdgeContactPointOffsets` `is_label_based`/`from_offset_is_label`/`to_offset_is_label` plumbing that only existed to gate it have all been deleted.

- **Face contact clamp**: after the label/slot offset is applied, `EdgePathBuilderPass1::face_contact_clamp` clamps the contact point to the node's own face span (leaving `FACE_CONTACT_MARGIN_PX` on each side), as a defensive backstop against any offset source placing the contact outside the node's own rectangle. This runs before the curvature-specific branch, so it applies to `Orthogonal`, `Curved`, and `Direct*` edges alike.

- **Edge-kind pools**: dependency and interaction edges are spread in **separate** slot pools per `(node, face)`. The entries are partitioned by kind, each kind is sorted and slotted independently, and each kind's slot-based offsets are computed against that kind's own contact count. This keeps a co-located interaction edge (e.g. a `txn_*` edge running between the same two nodes as a dependency edge) from pushing the dependency edge's contact off the face midpoint -- each kind fans symmetrically around the midpoint, and the interaction edge's curved path bows away from the overlapping dependency contact.

- **Fallback clearance from real label geometry** (`fn face_offsets_slot_offset_labels_clear`): the per-kind slot arithmetic above has no awareness of where any edge's *real* label rendered, including a co-located edge from the *other* kind pool sharing the same face -- e.g. `edge_dep_client_server__1` (no label, dependency-pool fallback) and `edge_ix_client_server__0` (real `to_label`, interaction pool) in `0057_interaction_halo_with_desc_cyclic`, both touching the same `t_server` face. Before this, the fallback's naive centered offset could land inside the other edge's real, text-bearing label box. `face_offsets_compute` now resolves every entry's `label_face_span_compute` result up front (regardless of kind) into `label_spans_occupied`, and passes it to `face_offsets_slot_offset_labels_clear`, which nudges a slot-based offset to the nearer edge of any span it falls inside (plus `CONTACT_GAP_MIN_PX` clearance). A face with no real labels at all -- e.g. every edge in `0044_edge_offsets_and_protrusion_complex_2` -- has an empty span list, so this is a no-op and 0044's centered/coincident fallback behaviour (co-located label-less pairs sharing the exact face-midpoint contact) is unchanged.

- **Label-cleared collision separation** (`fn face_offsets_label_cleared_collisions_separate`): the clearing step above nudges one entry against one span at a time, so two *different* fallback entries -- possibly from different kind pools -- can each be nudged to the same span's boundary (identical offsets), or to the boundaries of two different but adjacent real label spans (offsets that end up only a pixel or two apart). Nothing about the clearing step itself coordinates between entries. `face_offsets_compute` tracks a parallel `was_label_cleared` flag (`cleared_offset != slot_offset`) and, after `face_offsets_self_loop_separation_enforce`, runs this pass: sort all contacts on the face by offset, split into runs of consecutive `was_label_cleared` entries bounded by fixed anchors (real labels *and* untouched fallback offsets, e.g. 0044's intentional same-kind-pool `0.0` coincidence), and redistribute each run around its own centroid with at least `CONTACT_GAP_MIN_PX` between neighbours and bounds. A face with no label-cleared entries at all is a structural no-op.


### Algorithm

The algorithm in `face_offsets_compute` proceeds in three phases:

1. **Collect face contact entries.** For each edge in every group, if the from-face or to-face is known, a `FaceContactEntry` is recorded in a map keyed by `(NodeId, NodeFace)`. Each entry captures the `rank_distance` (absolute rank difference between from and to), the target node's x/y coordinates, and the edge's group/index.

2. **Sort entries and assign slot indices (`fn face_entries_sort_by_rank_and_coordinate`).** For each (node, face) group, entries are first partitioned into a dependency sub-list and an interaction sub-list (see **Edge-kind pools** above), each sorted independently by:
    - **Primary key**: `rank_distance` ascending. Edges spanning fewer ranks get slots closer to the face midpoint, keeping short-range paths on the inside.
    - **Secondary key** (tie-breaker) -- the coordinate of the **other** endpoint (the side the edge approaches this face from) along the face axis: for a from-endpoint contact the to-node's coordinate, for a to-endpoint contact the from-node's coordinate (`fn face_entry_approach_coord`). Using the other endpoint matters when several edges enter the **same** target face: their to-coordinate is identical, so ordering by it would collapse to input order and cross. Ordering by the from-coordinate instead fans the contacts in the spatial order of their sources.
    - The dependency sub-list is then concatenated before the interaction sub-list, and each entry is assigned its slot index (0-based position in the concatenation). These slot indices are written back into `from_slot_indices` / `to_slot_indices` on the pass-1 group.

3. **Compute offset values.** For each contact entry, the offset is chosen as follows:
    - **Label-based** (preferred): if the edge has a non-zero label node on this face (looked up from `edge_label_taffy_nodes` via `label_face_span_compute`), the offset is the span's `near` value, i.e. `label_contact_on_face_axis - face_midpoint_on_face_axis`, where `label_contact` is the entry-side edge of the label (left x for `Top`/`Bottom` faces; top y for `Left`/`Right` faces). The absolute position is computed via `taffy_node_absolute_xy_compute`.
    - **Slot-based fallback**: when the edge has no label content on this face, `EdgeFaceContactTracker::offset_for_index` is used: `offset[i] = (i - (n - 1) / 2.0) * gap`, where `i` is the entry's index **within its kind's sub-list** and `n` is that kind's contact count. This distributes each kind's offsets symmetrically around 0 (the face midpoint). The first slot gets the most negative offset (leftward/upward), the middle slot(s) get ~0, and the last slot gets the most positive offset (rightward/downward). The result is then passed through `face_offsets_slot_offset_labels_clear` (see **Fallback clearance from real label geometry** above) to nudge it clear of any real label span on the same face.
    - **Self-loop separation enforcement** (`fn face_offsets_self_loop_separation_enforce`): a self-loop's from and to contacts share one (node, face), but come from different sources -- the from contact is label-aligned (the edge label leaf always has a non-zero padded size, e.g. 4 px from `EDGE_LABEL_PADDING_PX`, so the zero-size fallback never triggers), while the to contact has no label leaf (`to_face` is `None` in the IR assignment) and uses the slot-based fallback. The two coordinate systems are unrelated, so the contacts can land arbitrarily close together (e.g. 3 px apart), placing the from segment inside the arrow head drawn at the to contact. When the separation is below the face's contact gap, the to offset is moved to `from_offset +/- gap`, preferring the candidate that stays within the face and has the most clearance from the other contacts on the face.
    - **Label-cleared collision separation** (`fn face_offsets_label_cleared_collisions_separate`, see above): runs last, re-separating any fallback offsets that independently converged after label-clearing.

4. **Cross-node coincident-contact separation** (`fn face_offsets_collisions_separate`): the per-`(node, face)` slot logic above only spreads contacts that share a single node face. Two (or more) edges that exit the **same face direction of different nodes** can still resolve to the **same absolute coordinate** -- most commonly an edge from a container and an edge from a node nested and **centered** within it (taffy centers a single child, so the container and child share a face midpoint), e.g. in `0036` the `Bottom`-face edges from `t_a_0`, `t_a_00`, and `t_a_01` all land at x = 71. Because they are in different `(node, face)` groups, the slot logic never sees them together, so their protrusion stubs overlap.

    This post-pass runs after the per-face loop, on the final `face_offsets_by_node_face` map. It flattens every contact into a `FaceContactCollisionRecord` carrying the contact's **absolute** coordinate (`face_midpoint + offset`) and its **rank-axis** coordinate (`main_axis_coord` -- the outward face position, y for Top/Bottom, x for Left/Right), groups records by exact `NodeFace`, sorts by absolute coordinate, and clusters adjacent records whose coordinate gap is within `CONTACT_GAP_MIN_PX`.

    Sharing a face-axis coordinate is necessary but not sufficient for a real collision: the stubs must also protrude into the **same inter-rank gap**. So each abs-coordinate cluster is further partitioned (`fn collision_components_assign`, union-find) into connected components under a **collision-compatibility** relation (`fn collision_records_compatible`): two records are compatible when they share a node, sit in the same rank row (equal `main_axis_coord`), or one node is nested inside the other (collinear stub through the container boundary). Vertically-stacked siblings at different ranks line up along the face axis but protrude into different gaps, so they land in separate components and are **not** merged -- this keeps the per-kind centering (above) from being undone for stacked nodes.

    Each component is only adjusted when it spans **two or more distinct `(node, face)` groups** (a component wholly within one group is already spread, and a single-record component needs no separation -- so layouts without cross-node coincidence are byte-for-byte unchanged). Each separated component of `n` records is redistributed **symmetrically around the component's shared midpoint** (`center = mean of absolute coordinates`), with a gap of `EdgeFaceContactTracker::gap_calculate(n, min_face_length)` (sized from the narrowest node's face so the fan fits within all of them). Records are ordered deterministically by `(rank_distance asc, pass1_group_index asc, edge_index asc)` so closer-ranked edges sit innermost, and the new offset (`abs_pos - midpoint`) is written back per slot via `EdgeContactPointOffsets::offset_set`. For `0036` the three nested `Bottom`-face contacts spread from a shared x = 71 to x = 59 / 71 / 83.

5. **Gap-transit separation** (`fn face_offsets_gap_transit_separate`): the steps above only consider edges that **contact** a node face. But an edge entering a **container** `C` at face `F` can conflict with another edge that merely **transits** the inter-rank gap just before `C` on its way to a node nested *inside* `C` -- the transiting edge never contacts `C`, so the offset machinery cannot see it. Two ways this manifests: in `0037` (`left_to_right`) `edge_dep_b_0_c_0` enters `t_c_0`'s `Left` face at y = 99.375 while `edge_dep_a_01_c_01` (routing to `t_c_01` nested in `t_c_0`) transits at y = 100.5 -- the legs sit ~1 px apart and read as one line; in `0036` (`top_to_bottom`) `b_0_c_0`'s approach **sweep** (from `t_b_0` at x = 56 toward its contact at x = 144) crosses `a_01_c_01`'s vertical transit at x = 124.5.

    This post-pass runs after the cross-node separation, on `face_offsets_by_node_face`. For each container to-face contact, it finds edges whose to-node is a **strict descendant** of the container (`fn node_is_descendant_of`) and resolves the cross-axis coordinate of the descendant edge's spacer that transits the gap **just before** that face (`fn transit_cross_axis_before_face`, picking the nearest spacer on the approach side -- robust to `RankDir`). It then keeps the container contact on the **same side of each transit as the edge's from-node** (the approach origin, taken as the from-face midpoint), clearing every transit by `CONTACT_GAP_MIN_PX` while staying within the face (`fn contact_offset_cleared_from_transits`). Because the whole approach -- from the from-node cross-axis to the contact -- then stays on one side of the transit, neither the contact (proximity) nor the sweep (crossing) touches it. Only container faces with a transiting descendant edge are adjusted, and only when the contact must move, so other layouts are unchanged. For `0037` the contact moves from y = 99.375 to y = 88.5; for `0036` from x = 144 to x = 112.5.


### Sibling order for reversed rank directions

For `BottomToTop` and `RightToLeft`, rank containers are laid out with a reversed flex direction (`RowReverse` / `ColumnReverse`). The reversed direction is retained because the rank-stacking parent inverts it to stack ranks bottom-up / right-to-left. Left as-is, the reversed direction would also render siblings *within* a rank in reverse declaration order, which is the reverse of what a human reading the input expects and would invert the spatial assumptions of the offset sort order, causing edge paths to cross.

To compensate, `TaffyContainerBuilder::rank_taffy_ids_reverse_if_direction_reversed` (in [`taffy_container_builder.rs`](crate/input_ir_rt/src/ir_to_taffy_builder/taffy_container_builder.rs)) reverses each rank's child insertion order when the rank container style uses a reversed flex direction. It is called after edge spacers are inserted into the per-rank vectors (so spacers flip together with their neighbouring nodes), both for first-level rank containers and for nested container children. As a result, visual order matches declaration order for **all** rank directions, and no offset negation or per-direction entry-side selection is needed downstream.


### How offsets are applied

Offsets are stored in `EdgeContactPointOffsets` (a `Vec<f32>` indexed by slot) and looked up during pass 2 via the slot indices assigned in phase 2. The offset is applied by `EdgePathBuilderPass1::face_offset_apply`:

- For `Top`/`Bottom` faces: `x += offset` (shifts the contact point horizontally along the face).
- For `Left`/`Right` faces: `y += offset` (shifts the contact point vertically along the face).


## Edge Grid Routing

Orthogonal edges cross the gaps between node ranks on the rows of an `EdgeGridRouter`, so each edge turns at a different depth.

Positions are described on two axes:

- The **rank axis**, along which ranks are stacked, e.g. `y` for `TopToBottom`.
- The **cross axis**, perpendicular to the rank axis, e.g. `x` for `TopToBottom`.

An edge travels along **columns** (cross axis coordinates), and changes column on a **row** (a rank axis coordinate).

### Reserving rows (before layout)

`EdgeGridRouterBuilder` inserts router leaves into each rank gap that edges cross, with one row per crossing edge. A gap has one router, unless [descriptions of U-shaped edges](edge_descriptions.md#u-shaped-edges) separate its rows. See [Edge Grid Routers](taffy_node_hierarchy.md#edge-grid-routers) for the leaf's position and size.

The builder counts an edge in a gap when the edge is orthogonal, and both of its faces are on the rank axis:

- An edge from rank 1 to rank 4 is counted in all 3 gaps.
- An edge between two nodes of the same rank is counted in the gap that its face points into, e.g. a self loop.
- An edge that enters a container is counted in the container's gaps between the outside and the nested node.

Rows are spaced `RenderOptions::edge_grid_size` apart, which defaults to `5.0`.

### Routing (after layout)

[`EdgeGridRouter`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_grid_router.rs) turns each edge into the corner points of its path:

1. The columns are the `from` contact, each spacer, and the `to` contact.
2. A contact that is the only contact on its face moves onto the neighbouring column, so the edge is straight.
3. Each stretch between two columns picks one of the edge's routers to turn in. A stretch without a router turns half way along, and [`EdgeGridTurnStagger`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_grid_router/edge_grid_turn_stagger.rs) spaces apart the turns that would be drawn over each other.
4. [`EdgeGridColumns::separate`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_grid_router/edge_grid_columns.rs) moves apart columns that would be drawn over each other.
5. [`EdgeGridRowOrder`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_grid_router/edge_grid_row_order.rs) orders the rows of each router to reduce crossings.
6. [`EdgeGridDescPlacer`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_grid_router/edge_grid_desc_placer.rs) moves the [descriptions of U-shaped edges](edge_descriptions.md#u-shaped-edges) and their rows next to the nodes, and routes other edges around the descriptions.

The cost of placing one span above another is the number of columns that cross the two spans, plus a large penalty for each pair of columns that would overlap.

`EdgePathBuilderPass2Ortho::build_routed_path` draws the corner points, and rounds each corner with an arc of up to `ARC_RADIUS`.

The `edge-routing` CLI data kind lists every row that an edge turns on, in `edge_grid_rows`.

## Protrusion Calculation

A protrusion is the stretch of an edge path that leaves a node face before the path first turns, stored in `OrthoProtrusionParams`.

For edges routed through an edge grid, `from_protrusion` and `to_protrusion` are measured from the contacts to the first and last rows, and are `0.0` for a straight edge.

[`OrthoProtrusionCalculator`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/ortho_protrusion_calculator.rs) determines the protrusions of the other orthogonal edges:

- Cycle edges and self loops on faces across the rank axis, e.g. `Left` / `Right` for `TopToBottom`.
- Same rank edges, e.g. between a nested node and a sibling of its container.
- Edges between entity types, which do not share a rank gap.

The calculator applies these steps:

1. Same rank edges protrude far enough at the `to` node to clear the arrow head, including edges between adjacent siblings. Edges that pass through spacers also protrude at the `from` node (`same_rank_edge_protrusions_write`).
2. Endpoints inside containers protrude far enough to clear the sibling nodes of their divergent ancestor, staggered `MIN_PROTRUSION_PX` apart (`protrusions_adjust_for_divergent_siblings`).
3. A symmetric pair of edges whose bends cross is nested (`protrusions_nest_symmetric_pair_bends`).
4. Cycle edges get one depth for both ends, stacked from `TO_PROTRUSION_MIN_PX` (`protrusions_assign_cycle_edges`).

Only nodes of the same category (`Thing`, `Tag`, `Process`, or `Other`) are considered as siblings, so thing edges are not routed around process nodes.

### Protrusion-tip crossing guard (`fn from_protrusion_capped`)

The `from_protrusion` is capped when the two protrusions add up to more than the gap between the two faces.

Without the cap, the from tip is past the to tip, and the bend between the tips re-enters the destination container.

### Same-axis collinear check in `connect_waypoints`

44. `connect_waypoints` uses a dot-product check to detect when two consecutive waypoints are collinear with the departure direction and should be joined by a straight line rather than a Z/S or L-shaped bend. The original check was `dot_p.abs() > 0.95`, which accepted both collinear (`dot_p > 0.95`) and *anti*-collinear (`dot_p < -0.95`) cases.

    The anti-collinear case includes two fundamentally different situations:

    - **Same-axis return** -- the return leg from a protrusion tip back to the node contact point. Both points have the same x-coordinate (for a vertical face) or same y-coordinate (for a horizontal face). The displacement is purely backward (dot_p = -1), and a straight line is correct.

    - **Anti-collinear with perpendicular offset** -- the protrusion tips cross (see the crossing guard above) or the path connects two tips at different positions with a large backward component. `dot_p` approaches -1 when the perpendicular offset is small relative to the backward displacement. A straight diagonal line is *incorrect* here; an orthogonal Z/S bend is required.

    The fix replaces `dot_p.abs() > 0.95` with `dot_p > 0.95 || is_same_axis`, where `is_same_axis` is `true` when both waypoints share the same routing axis (no perpendicular component): `|dx| < 1e-3` for a vertical departure, `|dy| < 1e-3` for a horizontal departure. This correctly draws straight lines for same-axis returns while routing the anti-collinear-with-offset case through the Z/S logic.

### V-spike guard for opposite-direction tips at the same axis coordinate

45. After `from_protrusion_capped` lands both protrusion tips at the same Y (or X for horizontal routing), the two tip waypoints have **opposite** departure directions. Since the path runs from-node to to-node, the segment is traversed from the from-tip to the to-tip: the from-tip departs downward (`Bottom` face, `dir = (0,+1)`) and the to-tip departs upward (`Top` face, `dir = (0,-1)`). The standard Z/S U-bend logic would route:

    1. **Leg 1** -- downward from the from-tip `p = (px, py)` to a bend at `(px, py + ARC_RADIUS)`.
    2. **Leg 2** -- horizontally across to `(qx, py + ARC_RADIUS)`.
    3. **Leg 3** -- upward from the bend to the to-tip `q = (qx, qy)` (same Y as p).

    But the continuation from q (the `is_same_axis` return leg toward the to-contact point) immediately travels **upward** again past q, reversing direction. The resulting up-then-down **V-spike** at q is visually incoherent.

    The fix is in `connect_waypoints`: at the start of the vertical Z/S branch, before computing the bend point, a guard fires when `|py - qy| < 1e-3` **and** `p_dy * q_dy < 0` (opposite vertical directions). In that case a **straight horizontal line** is drawn from p to q and the function returns early. The horizontal analogue applies for the horizontal Z/S branch (`|px - qx| < 1e-3`, `p_dx * q_dx < 0`).

    This guard is a safety net for layouts where both tips are at the same coordinate.


## Spacer Coordinate Direction Awareness

43. Spacer nodes are taffy leaf nodes, `edge_grid_size` px wide and tall, inserted at intermediate ranks. After taffy computes the layout, each spacer's absolute position is resolved into a `SpacerCoordinates { entry_x, entry_y, exit_x, exit_y }`, representing the entry and exit points that the edge path passes through.
44. The entry and exit points of a spacer depend on the diagram's `RankDir`. This is implemented in `fn calculate` in [`edge_spacer_coordinates_calculator.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_spacer_coordinates_calculator.rs):
    - `TopToBottom` -- entry at the top midpoint (smallest y), exit at the bottom midpoint (largest y). The path passes vertically downward through the spacer.
    - `BottomToTop` -- entry at the bottom midpoint (largest y), exit at the top midpoint (smallest y). The path passes vertically upward through the spacer.
    - `LeftToRight` -- entry at the left midpoint (smallest x), exit at the right midpoint (largest x). The path passes horizontally rightward through the spacer.
    - `RightToLeft` -- entry at the right midpoint (largest x), exit at the left midpoint (smallest x). The path passes horizontally leftward through the spacer.
45. When cross-container spacers are merged with rank-based spacers, they are sorted by the main-axis coordinate (`entry_y` for vertical flows, `entry_x` for horizontal flows) so that the spacers appear in the correct visual order along the edge path. This sorting is implemented in `fn spacer_coordinates_from_spacers` in [`svg_edge_infos_builder.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/svg_edge_infos_builder.rs) and `fn spacer_coordinates_resolve` in [`ortho_protrusion_calculator.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/ortho_protrusion_calculator.rs).
46. **Cross-container column snap.** Before merging, an edge's cross-container spacers are collapsed onto a single straight **cross-axis column** by `fn cross_container_spacers_snap_to_column` in [`spacer_coordinates_resolver.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/spacer_coordinates_resolver.rs). Cross-container spacers are *appended* to each rank row, so their cross-axis position is set by how much sibling content precedes them in that row. When an edge routes through several rows whose preceding content differs -- e.g. a deeper row drops a sibling edge's spacer that had padded this edge's spacer outward in the shallower rows -- the per-row spacers land at different cross-axis coordinates and the path zig-zags, which can cross a neighbouring straight-column edge (`edge_dep_ranks_slots` vs `edge_dep_labels_offsets` in `0043`). All of an edge's cross-container spacers sit on the **same** side of the rows' nodes (the gap side they were appended on), so collapsing them onto the single **outermost** coordinate (max cross-axis for `TopToBottom` / `LeftToRight`, min for the reversed-flex `BottomToTop` / `RightToLeft`) keeps the column clear of every row's node -- each row's node ends at or inside its own spacer. Because the snap acts only on the resolved coordinates shared by both the path builder and the protrusion calculator, both agree on the straightened column. A single cross-container spacer is already a straight column, so the snap is a no-op below two and only `0043` triggers it among the current fixtures.

47. **Text-content (node-label) spacers are excluded from the snap.** Spacers in `EdgeSpacerTaffyNodes::text_content_spacer_taffy_node_ids` (see [Edge Spacers -- Text-Content (Node-Label) Spacers](edge_spacers.md)) are resolved as routing waypoints but **not** passed to `cross_container_spacers_snap_to_column`. A text-content spacer marks a column just past a described node's label so a cross-container edge can bow around it; snapping it together with the rank-row spacers would pull the edge's whole descent column onto the label's far side (and up above the node), instead of keeping the detour local to the text band. So the edge approaches at its normal column, bows out only around the label, then returns to its rank column for the descendants. Each edge turns back to its rank column on a separate row of the router after the label.

48. **Spacer turn minimization.** The column snap (item 46) only unifies spacers of the *same* kind (cross-container spacers among themselves); a text-content spacer excluded from that snap (item 47), or any other spacer whose own local position happens to sit strictly between two other spacers' turns, can still leave a "notch" -- the path bows out to a wider column, dips back in to visit the notch spacer, then bows out again, an unnecessary extra bend. `EdgePathBuilderPass1::spacers_turn_minimize` in [`edge_path_builder_pass_1.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_path_builder_pass_1.rs) removes this: for a straight rank-aligned flow (both faces on the same axis) with two or more spacers, it iteratively drops any spacer that is at or inside **both** its (currently kept) neighbours' cross-axis coordinates -- and strictly inside at least one -- snapping the dropped spacer's cross-axis coordinate to the next kept turn (or the to-node contact) so its leg merges with that turn's leg. Clean monotonic staircases (no spacer inside both neighbours) are left byte-for-byte unchanged. This is a *general* notch-elimination pass over whichever spacers the curvature-specific builder receives -- it is not limited to text-content spacers, and applies equally to a cross-container spacer that happens to be less extreme than its neighbours.

    Because it depends on the resolved `start`/`end` contact points and faces -- not available where spacers are merged in `SpacerCoordinatesResolver::resolve` -- it runs later, once per curvature-specific path builder: `EdgePathBuilderPass2Ortho::build_spacer_edge_path` and `EdgePathBuilderPass2Curve::build_spacer_edge_path` both call it on the spacer slice they receive before building waypoints/curve segments. Both builders call it identically, so a notch is removed the same way regardless of `EdgeCurvature`. (In `0062_edges_from_higher_rank_to_lower_rank`, `t_aws_az1`'s own text-content spacer sits inside the wider column its cross-container spacers establish further along the path; this pass removes the resulting dip for both `Orthogonal` and `Curved` edges.)


## Cycle Edge Routing

46. Edges between nodes at the **same `NodeRank`** (cycle edges) need special treatment for two reasons. First, they need clockwise face selection to route around the outside of nodes (rather than connecting nearest faces, which would route through nodes). Second, their protrusions must be distributed using the adjacent rank gap's available space, so that multiple cycle edges sharing the same gap get distinct protrusion depths instead of all collapsing to the same fixed minimum. Without special handling the Z/S routing bend falls exactly at the node face boundary and the segment overlaps the node.
47. Same-rank edges are detected in `build_edge_pass1_infos` in [`svg_edge_infos_builder.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/svg_edge_infos_builder.rs) by comparing the ranks of the `from` and `to` nodes at their **LCA (Lowest Common Ancestor) level** before face selection. Using local context ranks (each node's rank within its own parent container) would give false positives for cross-container edges: two nodes in different containers can both have rank 0 in their respective parent contexts while sitting at visually different positions in the diagram. The LCA-level ranks avoid this by comparing the ranks of the *divergent ancestors* -- the direct children of the LCA that are ancestors of (or equal to) each node. When `rank_from == rank_to` at the LCA level, the `is_same_rank` flag is set to `true` and passed to `faces_select`. The `is_cycle_edge` flag is set to `true` only when all of the following conditions hold:
    - `rank_from == rank_to` at the LCA level (same visual rank),
    - the two nodes are **not** adjacent siblings (nesting-path index difference > 1).


### Self-loop routing

Self-loop edges (`from == to`) are a degenerate cycle edge: both endpoints are
at the same rank, and both checks in the `is_cycle_edge` condition return
`false` for identical nodes, so `is_cycle_edge` is `true`. They are routed as
follows:

- **Face selection**: both contacts sit on the **rank-direction face** -- the
  face a forward edge would exit (`Bottom` for `TopToBottom`, `Top` for
  `BottomToTop`, `Right` for `LeftToRight`, `Left` for `RightToLeft`),
  resolved by `EdgePathBuilderPass1::self_loop_face` /
  `EdgeFaceAssigner::forward_faces`. The IR-level `EdgeFaceAssignment` stores
  only `from_face` (one label slot); pass 1 duplicates the face into both
  `from_face` and `to_face` so the offset and protrusion machinery sees two
  contacts on the same face.
- **Offsets**: both contacts register with `EdgeFaceContactTracker`, so they
  receive distinct slot offsets (or a label-aligned offset for the from
  contact when a description label is present).
- **Depth**: a self loop on a rank axis face turns on an edge grid row.
  Otherwise, `protrusions_assign_cycle_edges` gives both contacts the same
  depth.
- **Path**: `EdgeCurvature::Orthogonal` produces a U-shape via the standard
  waypoint machinery (same-face pair, equal protrusion tips bridged by the
  same-coordinate Z/S rule). `EdgeCurvature::Curved` uses
  `EdgePathBuilderPass1::self_loop_path_build`, a bezier loop generalised over
  the four faces.

### Clockwise face selection (`fn cycle_edge_faces_select`)

48. When `is_same_rank` is `true`, `faces_select` delegates to `cycle_edge_faces_select` in [`edge_path_builder_pass_1.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_path_builder_pass_1.rs). This function returns a pair of node faces that routes the edge **clockwise around the outside** of the involved nodes.
49. The selection is purely geometric and does not depend on the `RankDir`:

    | Relative position of `from` vs `to` | `from` face | `to` face | Routing path |
    |--------------------------------------|-------------|-----------|----------------------------------------------|
    | `from` left of `to` (`dx > 0`)       | `Top`       | `Top`     | Protrude up, arc right above, enter top |
    | `from` right of `to` (`dx < 0`)      | `Bottom`    | `Bottom`  | Protrude down, arc left below, enter bottom |
    | `from` above `to` (`|dy| > |dx|`, `dy > 0`) | `Right` | `Right` | Protrude right, arc down right side, enter right |
    | `from` below `to` (`|dy| > |dx|`, `dy < 0`) | `Left`  | `Left`  | Protrude left, arc up left side, enter left |

    The tie-breaking condition `dx.abs() >= dy.abs()` means that when the horizontal displacement equals the vertical displacement, the horizontal rule applies.


### Cycle edge protrusions (`fn protrusions_assign_cycle_edges`)

Cycle edges on the rank axis turn on an edge grid row. Cycle edges on faces across the rank axis get their depth here.

An edge that clears sibling nodes protrudes that far at both ends. Other edges are grouped by face and rank, and stacked `MIN_PROTRUSION_PX` apart from `TO_PROTRUSION_MIN_PX`, ordered by face offset and then by cross axis coordinate.


### Z/S bend direction for same-coordinate protrusion tips

53. The `connect_waypoints` function in [`edge_path_builder_pass_2_ortho.rs`](crate/input_ir_rt/src/taffy_to_svg_elements_mapper/edge_path_builder_pass_2/edge_path_builder_pass_2_ortho.rs) connects two consecutive waypoints with a Z/S-shaped three-leg segment when both waypoints have the same axis orientation (both vertical or both horizontal). The bend point is determined by a sign computed from the relative positions of the two waypoints.
54. For cycle edges using `Top`/`Top` or `Bottom`/`Bottom` faces, both protrusion tips end up at the same Y coordinate (because both nodes are at the same `y` in the typical same-rank layout). The standard heuristic (`sign = if py < qy { -1 } else { 1 }`) would pick `sign = 1` when `py == qy`, placing the bend below the protrusion tips and **inside** the node bounding boxes.
55. To fix this, when the two waypoints are at the **same coordinate on the routing axis** (`|py - qy| < 1e-3` for vertical, `|px - qx| < 1e-3` for horizontal), the bend direction is determined from the **departure direction** (`p_dir`) of the source waypoint instead:
    - Vertical Z/S: if `p_dy < 0.0` (face points upward, e.g. `Top`) then `sign = -1` (bend upward); if `p_dy > 0.0` (face points downward, e.g. `Bottom`) then `sign = +1` (bend downward).
    - Horizontal Z/S: if `p_dx < 0.0` (face points leftward, e.g. `Left`) then `sign = -1` (bend leftward); if `p_dx > 0.0` (face points rightward, e.g. `Right`) then `sign = +1` (bend rightward).

    This ensures the U-shaped bend of the routing segment is placed entirely outside the node bounding boxes.

### Small-gap guard for Z/S bends

56. A second edge case arises when the gap between the two protrusion tips is **smaller than `ARC_RADIUS`**. The standard formula `bend = qy + sign * ARC_RADIUS` (for vertical) or `bend = qx + sign * ARC_RADIUS` (for horizontal) can then place the bend **past `p`** in the direction opposite to `p`'s departure, making Leg 1 travel against the departure direction.

    **Example**: in a `TopToBottom` diagram with an edge from a nested node `alice` (inside `alice_outer`) to another nested node `charlie_1` (inside `charlie_outer`), the path runs from-node to to-node, so the segment is traversed from the from-tip to the to-tip. The from-protrusion tip `p = (58, 152.696)` is 36.7 px below alice's bottom face and the to-protrusion tip `q = (70, 155)` is at the top of `charlie_outer`. The gap `qy - py = 2.304 < ARC_RADIUS = 4.0`, so with `sign = -1` the formula gives `bend_y = qy - ARC_RADIUS = 151 < py = 152.696`. Leg 1 then goes **upward** from `p` (back toward alice) even though `p.dir = (0, +1)` says the path should depart **downward**.

57. There is a second failure mode: placing the bend **below both tips** (e.g. `bend_y = max(py, qy) + ARC_RADIUS = 159`) fixes Leg 1 (which now travels downward from `p`), but makes Leg 3 travel **upward** from the bend to `q`. Since the next path segment continues downward from `q` into the to-node, this creates a sharp direction reversal (V-spike) at `q`. In the visual arrow direction the edge loops backward -- going downward past `q` before returning upward to it.

58. The guard after the sign/bend computation detects the Leg-1 failure and recomputes the bend. For the **typical case** where `p` and `q` are on opposite sides of each other in the departure direction (e.g. `py < qy` for a downward-departing `p`, as in the from-tip to to-tip example above), the bend is reset to the **midpoint** `(py + qy) / 2`. This places the bend strictly inside the routing gap between the two containers, so both Leg 1 and Leg 3 travel in the correct direction and no backward loop appears:

    - Vertical, downward departure (`p_dy > 0.0`), `bend_y <= py` **and** `py < qy`: reset `bend_y = (py + qy) / 2`.
    - Vertical, upward departure (`p_dy < 0.0`), `bend_y >= py` **and** `py > qy`: reset `bend_y = (py + qy) / 2`.
    - Horizontal: symmetric conditions on `p_dx`, `bend_x`, `px`, and `qx`.

    For the **unusual case** where `p` and `q` are on the same side (e.g. `py >= qy` for a downward-departing `p`, which does not arise in normal `TopToBottom` routing), the bend is placed `ARC_RADIUS` beyond `p` in its departure direction so Leg 1 is still correct.

## Fitting Edges in the SVG Canvas

The SVG canvas is sized to fit the edges as well as the laid out nodes. Edges are routed after layout, so protrusions may have negative coordinates or exceed the size of the root `taffy` node.

`SvgContentBoundsCalculator` returns the smallest rectangle that contains:

* The root `taffy` node.
* Each edge's focus outline and halo rails.
* Each edge label and edge description.

`SvgCanvas::fit` sizes the canvas to that rectangle, and returns an `SvgContentTransform` that moves the rectangle's top left corner to the origin. When the rectangle is larger than the diagram's `Dimension`, the content and canvas are scaled down by the same factor.

`SvgElements` coordinates exclude the transform. `SvgElementsToSvgMapper` applies it to a `<g>` element around the content, e.g. `<g transform="translate(0 62) scale(1)">`.
