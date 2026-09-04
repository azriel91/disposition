use std::cmp::Ordering;

use disposition_ir_model::{
    edge::{Edge, EdgeFaceAssignment, EdgeFaceAssignments, EdgeGroups},
    entity::EntityTypes,
    node::{NodeFace, NodeId, NodeNestingInfos, NodeRank, NodeRanksNested},
};
use disposition_model_common::RankDir;

use crate::EdgeIdGenerator;

/// Computes pre-layout [`EdgeFaceAssignment`]s for every edge in the diagram.
///
/// Uses rank and sibling data from [`NodeNestingInfos`] and
/// [`NodeRanksNested`] to determine which face of each endpoint node an edge
/// exits or enters, without reading post-layout pixel coordinates.
///
/// The result is stored in [`EdgeFaceAssignments`] and used to build envelope
/// taffy nodes with the right number of edge label slots per face.
///
/// # Assignment rules (applied in priority order)
///
/// | Case                                           | from_face                  | to_face       |
/// |------------------------------------------------|----------------------------|---------------|
/// | Self-loop (`from == to`)                       | rank-dir face              | `None`        |
/// | Contained (from is ancestor of to)             | rank-dir face              | opposite      |
/// | Contained (to is ancestor of from)             | opposite                   | rank-dir face |
/// | Cycle edge, adjacent divergent siblings        | direct cross-axis face*    | opposite*     |
/// | Cycle edge, non-adjacent divergent siblings    | clockwise by sibling index | clockwise     |
/// | Forward edge (`lca_rank_from < lca_rank_to`)   | rank-dir face              | opposite      |
/// | Reverse edge (`lca_rank_from > lca_rank_to`)   | opposite                   | rank-dir face |
///
/// \* The adjacent-divergent-sibling case assumes each endpoint sits flush
/// against the shared boundary between the two divergent ancestors. When
/// either endpoint (or one of its ancestors up to its divergent ancestor) is
/// not the extremal same-rank sibling in its own parent container -- i.e. a
/// later or earlier same-rank sibling would sit between it and that boundary
/// -- *both* faces fall back to the same plain rank-dir face (`from_face`'s
/// rank-dir value, for both ends) instead of the cross-axis pair, to avoid
/// cutting through the intervening sibling and to avoid a path that must
/// double back from one endpoint's rank-dir face to the other's untouched
/// cross-axis face. See `cycle_faces`'s doc comment.
///
/// **Rank-direction face** for a forward edge's `from` node:
///
/// | `RankDir`     | `from_face` | `to_face` |
/// |---------------|-------------|-----------|
/// | `LeftToRight` | `Right`     | `Left`    |
/// | `RightToLeft` | `Left`      | `Right`   |
/// | `TopToBottom` | `Bottom`    | `Top`     |
/// | `BottomToTop` | `Top`       | `Bottom`  |
///
/// **Clockwise cycle face** by sibling index at the LCA level:
///
/// | `RankDir`                     | `from_sibling < to_sibling` | `from_sibling > to_sibling` |
/// |-------------------------------|-----------------------------|-----------------------------|
/// | `LeftToRight` / `RightToLeft` | `(Right, Right)`            | `(Left, Left)`              |
/// | `TopToBottom` / `BottomToTop` | `(Top, Top)`                | `(Bottom, Bottom)`          |
#[derive(Clone, Copy, Debug)]
pub struct EdgeFaceAssigner;

/// LCA information for a pair of nodes, used by [`EdgeFaceAssigner`].
struct LcaInfo<'id> {
    /// The divergent ancestor of the `from` node at the LCA level.
    divergent_from: NodeId<'id>,
    /// The divergent ancestor of the `to` node at the LCA level.
    divergent_to: NodeId<'id>,
    /// The LCA container node, or `None` for the root level.
    lca_container: Option<NodeId<'id>>,
    /// Sibling index of `divergent_from` within the LCA container.
    sibling_index_from: usize,
    /// Sibling index of `divergent_to` within the LCA container.
    sibling_index_to: usize,
    /// Depth (index into `ancestor_chain`) of the divergent ancestors.
    ///
    /// Used to bound the recursive sibling-extremal check in
    /// `EdgeFaceAssigner::sibling_is_extremal_recursive` -- ancestors at or
    /// above this depth are not re-checked, since their relative order was
    /// already established by the `sibling_index_from`/`sibling_index_to`
    /// comparison.
    lca_depth: usize,
}

impl EdgeFaceAssigner {
    /// Computes an [`EdgeFaceAssignment`] for every edge in `edge_groups`.
    ///
    /// `entity_types` is accepted for API consistency with similar calculators
    /// but is not used in the current implementation (all edges are assigned a
    /// face regardless of type).
    pub fn compute<'id>(
        edge_groups: &EdgeGroups<'id>,
        _entity_types: &EntityTypes<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        rank_dir: RankDir,
    ) -> EdgeFaceAssignments<'id> {
        let mut assignments = EdgeFaceAssignments::new();

        for (edge_group_id, edge_group) in edge_groups.iter() {
            for (edge_index, edge) in edge_group.iter().enumerate() {
                let edge_id = EdgeIdGenerator::generate(edge_group_id, edge_index);
                let assignment = Self::edge_face_assignment_compute(
                    edge,
                    node_nesting_infos,
                    node_ranks_nested,
                    rank_dir,
                );
                assignments.insert(edge_id, assignment);
            }
        }

        assignments
    }

    /// Computes the [`EdgeFaceAssignment`] for a single edge.
    fn edge_face_assignment_compute<'id>(
        edge: &Edge<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        rank_dir: RankDir,
    ) -> EdgeFaceAssignment {
        // Case 1: Self-loop -- the from face is the rank-direction face a
        // forward edge would exit; no to face is needed since from == to,
        // only one label slot is used. The path routing duplicates the from
        // face for both contacts.
        if edge.is_self_loop() {
            return EdgeFaceAssignment {
                from_face: Some(Self::forward_faces(rank_dir).0),
                to_face: None,
            };
        }

        // Compute LCA info; returns None for contained edges.
        let Some(lca_info) = Self::lca_info_compute(&edge.from, &edge.to, node_nesting_infos)
        else {
            // Case 2: Contained edge -- assign faces based on hierarchy
            // direction.
            return Self::contained_edge_face_assignment(
                &edge.from,
                &edge.to,
                node_nesting_infos,
                rank_dir,
            );
        };

        // Get LCA-level ranks for both divergent ancestors.
        let (rank_from, rank_to) = Self::lca_ranks_compute(&lca_info, node_ranks_nested);

        let (from_face, to_face) = if rank_from == rank_to {
            // Case 3: Cycle edge -- same LCA rank.
            Self::cycle_faces(
                edge,
                &lca_info,
                node_nesting_infos,
                node_ranks_nested,
                rank_dir,
            )
        } else if rank_from < rank_to {
            // Case 4: Forward edge.
            Self::forward_faces(rank_dir)
        } else {
            // Case 5: Reverse edge -- swap the forward faces.
            let (f, t) = Self::forward_faces(rank_dir);
            (t, f)
        };

        EdgeFaceAssignment {
            from_face: Some(from_face),
            to_face: Some(to_face),
        }
    }

    /// Computes LCA information for two nodes.
    ///
    /// Returns `None` when one node is an ancestor of the other (contained
    /// edge) or when either node is absent from `node_nesting_infos`.
    fn lca_info_compute<'id>(
        from_id: &NodeId<'id>,
        to_id: &NodeId<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
    ) -> Option<LcaInfo<'id>> {
        let info_from = node_nesting_infos.get(from_id)?;
        let info_to = node_nesting_infos.get(to_id)?;

        let chain_from = &info_from.ancestor_chain;
        let chain_to = &info_to.ancestor_chain;

        // Length of the common ancestor prefix.
        let lca_depth = chain_from
            .iter()
            .zip(chain_to.iter())
            .take_while(|(a, b)| a == b)
            .count();

        // Contained edge: one chain is a prefix of the other.
        if lca_depth >= chain_from.len() || lca_depth >= chain_to.len() {
            return None;
        }

        let divergent_from = chain_from[lca_depth].clone();
        let divergent_to = chain_to[lca_depth].clone();

        // Degenerate self-loop at LCA level (should not occur for distinct
        // nodes).
        if divergent_from == divergent_to {
            return None;
        }

        let lca_container = lca_depth.checked_sub(1).map(|i| chain_from[i].clone());

        let sibling_index_from = info_from.nesting_path[lca_depth];
        let sibling_index_to = info_to.nesting_path[lca_depth];

        Some(LcaInfo {
            divergent_from,
            divergent_to,
            lca_container,
            sibling_index_from,
            sibling_index_to,
            lca_depth,
        })
    }

    /// Returns the LCA-level ranks for the divergent ancestors in `lca_info`.
    fn lca_ranks_compute<'id>(
        lca_info: &LcaInfo<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
    ) -> (NodeRank, NodeRank) {
        let container_ranks = node_ranks_nested.ranks_for(lca_info.lca_container.as_ref());
        let rank_from = container_ranks
            .and_then(|ranks| ranks.get(&lca_info.divergent_from).copied())
            .unwrap_or_default();
        let rank_to = container_ranks
            .and_then(|ranks| ranks.get(&lca_info.divergent_to).copied())
            .unwrap_or_default();
        (rank_from, rank_to)
    }

    /// Returns the `(from_face, to_face)` pair for a forward edge in the given
    /// `rank_dir`.
    ///
    /// For a reverse edge, swap the returned tuple.
    pub(crate) fn forward_faces(rank_dir: RankDir) -> (NodeFace, NodeFace) {
        match rank_dir {
            RankDir::LeftToRight => (NodeFace::Right, NodeFace::Left),
            RankDir::RightToLeft => (NodeFace::Left, NodeFace::Right),
            RankDir::TopToBottom => (NodeFace::Bottom, NodeFace::Top),
            RankDir::BottomToTop => (NodeFace::Top, NodeFace::Bottom),
        }
    }

    /// Returns the clockwise `(from_face, to_face)` pair for a cycle edge.
    ///
    /// Uses sibling indices at the LCA level as a proxy for relative position
    /// along the non-rank axis, matching the geometry used by
    /// `EdgePathBuilderPass1::cycle_edge_faces_select`. Sibling order matches
    /// visual order for every `RankDir` (reversed directions reverse the
    /// taffy insertion order to compensate for their reversed flex direction,
    /// see `TaffyContainerBuilder::rank_taffy_ids_reverse_if_direction_reversed`),
    /// so only the rank axis matters:
    ///
    /// - `LeftToRight` / `RightToLeft`: siblings are stacked vertically; a
    ///   smaller sibling index means the node is higher on screen, so the edge
    ///   exits the `Right` face (arcs down the right side) or the `Left` face
    ///   (arcs up the left side).
    /// - `TopToBottom` / `BottomToTop`: siblings sit side-by-side horizontally;
    ///   a smaller sibling index means the node is to the left, so the edge
    ///   exits the `Top` face (arcs above) or the `Bottom` face (arcs below).
    ///
    /// | `RankDir` | `from_sibling < to_sibling` | else |
    /// |---|---|---|
    /// | `LeftToRight` / `RightToLeft` | `(Right, Right)` | `(Left, Left)` |
    /// | `TopToBottom` / `BottomToTop` | `(Top, Top)` | `(Bottom, Bottom)` |
    ///
    /// For the adjacent-sibling case (3a), the direct cross-axis connection
    /// assumes the two LCA-level divergent ancestors are flush against each
    /// other. That only holds for the endpoint node itself when it (and every
    /// ancestor between it and the divergent ancestor) is the extremal
    /// (last/first) same-rank sibling in its own parent container --
    /// otherwise a later/earlier sibling sits between the endpoint and the
    /// shared boundary, and the edge would cut through it. When that check
    /// fails, `cycle_faces_adjacent_overlap_avoid` falls back to the plain
    /// rank-direction face (`forward_faces`) for that side instead.
    fn cycle_faces<'id>(
        edge: &Edge<'id>,
        lca_info: &LcaInfo<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        rank_dir: RankDir,
    ) -> (NodeFace, NodeFace) {
        let sibling_index_from_cmp_to = lca_info.sibling_index_from.cmp(&lca_info.sibling_index_to);
        let sibling_index_abs_diff = lca_info
            .sibling_index_from
            .abs_diff(lca_info.sibling_index_to);
        let faces = match (rank_dir, sibling_index_from_cmp_to, sibling_index_abs_diff) {
            // 3a: adjacent siblings don't use clockwise edges
            (RankDir::LeftToRight | RankDir::RightToLeft, Ordering::Less, 1) => {
                (NodeFace::Bottom, NodeFace::Top)
            }
            (
                RankDir::LeftToRight | RankDir::RightToLeft,
                Ordering::Equal | Ordering::Greater,
                1,
            ) => (NodeFace::Top, NodeFace::Bottom),
            (RankDir::TopToBottom | RankDir::BottomToTop, Ordering::Less, 1) => {
                (NodeFace::Right, NodeFace::Left)
            }
            (
                RankDir::TopToBottom | RankDir::BottomToTop,
                Ordering::Equal | Ordering::Greater,
                1,
            ) => (NodeFace::Left, NodeFace::Right),

            // 3b: non-adjacent siblings use clockwise edges
            (RankDir::LeftToRight | RankDir::RightToLeft, Ordering::Less, _) => {
                (NodeFace::Right, NodeFace::Right)
            }
            (
                RankDir::LeftToRight | RankDir::RightToLeft,
                Ordering::Equal | Ordering::Greater,
                _,
            ) => (NodeFace::Left, NodeFace::Left),
            (RankDir::TopToBottom | RankDir::BottomToTop, Ordering::Less, _) => {
                (NodeFace::Top, NodeFace::Top)
            }
            (
                RankDir::TopToBottom | RankDir::BottomToTop,
                Ordering::Equal | Ordering::Greater,
                _,
            ) => (NodeFace::Bottom, NodeFace::Bottom),
        };

        if sibling_index_abs_diff == 1 {
            Self::cycle_faces_adjacent_overlap_avoid(
                edge,
                lca_info,
                faces,
                node_nesting_infos,
                node_ranks_nested,
                rank_dir,
            )
        } else {
            faces
        }
    }

    /// Resolves the adjacent-sibling (3a) `(from_face, to_face)` pair
    /// returned by `cycle_faces`.
    ///
    /// Keeps the naive cross-axis pair (e.g. `(Right, Left)`) when both
    /// endpoints are the extremal same-rank sibling recursively up to their
    /// LCA-level divergent ancestor -- see `cycle_faces`'s doc comment for
    /// why that's required.
    ///
    /// Otherwise, at least one endpoint is not flush against the shared
    /// boundary the naive faces assume. Rather than falling back
    /// independently per side (which can pair one node's rank-direction face
    /// with the other's untouched cross-axis face, e.g. `(Bottom, Left)`,
    /// forcing the path to double back from below one node to the side of
    /// the other -- a visually confusing near-180-degree turn), both ends
    /// are routed via the *same* rank-direction face
    /// (`forward_faces(rank_dir).0`, e.g. `Bottom` for `TopToBottom`,
    /// regardless of which endpoint plays the `from`/`to` role for this
    /// particular edge instance). This matches how a genuinely-ranked
    /// forward/reverse edge already routes through the rank gap, and keeps
    /// both directions of a symmetric edge pair (e.g. `..._push__0` and
    /// `..._push__1`) using the same pair of faces.
    fn cycle_faces_adjacent_overlap_avoid<'id>(
        edge: &Edge<'id>,
        lca_info: &LcaInfo<'id>,
        faces: (NodeFace, NodeFace),
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
        rank_dir: RankDir,
    ) -> (NodeFace, NodeFace) {
        let (naive_from_face, naive_to_face) = faces;

        let from_is_extremal = Self::cycle_faces_adjacent_endpoint_is_extremal(
            &edge.from,
            naive_from_face,
            lca_info.lca_depth,
            rank_dir,
            node_nesting_infos,
            node_ranks_nested,
        );
        let to_is_extremal = Self::cycle_faces_adjacent_endpoint_is_extremal(
            &edge.to,
            naive_to_face,
            lca_info.lca_depth,
            rank_dir,
            node_nesting_infos,
            node_ranks_nested,
        );

        if from_is_extremal && to_is_extremal {
            (naive_from_face, naive_to_face)
        } else {
            let (fallback_face, _) = Self::forward_faces(rank_dir);
            (fallback_face, fallback_face)
        }
    }

    /// Returns whether `node_id`'s naive adjacent-sibling cycle face
    /// (`naive_face`) is safe to use -- i.e. `node_id` (and every ancestor
    /// between it and the LCA-level divergent ancestor at `lca_depth`) is
    /// the extremal (last/first) same-rank sibling in its immediate
    /// parent's rank container.
    fn cycle_faces_adjacent_endpoint_is_extremal<'id>(
        node_id: &NodeId<'id>,
        naive_face: NodeFace,
        lca_depth: usize,
        rank_dir: RankDir,
        node_nesting_infos: &NodeNestingInfos<'id>,
        node_ranks_nested: &NodeRanksNested<'id>,
    ) -> bool {
        let (last_face, _first_face) = Self::cross_axis_extremal_faces(rank_dir);
        let want_last = naive_face == last_face;

        let Some(nesting_info) = node_nesting_infos.get(node_id) else {
            // Defensive: preserve the naive face when nesting info is
            // unexpectedly missing (should not occur -- both endpoints were
            // already resolved successfully in `lca_info_compute`).
            return true;
        };

        Self::sibling_is_extremal_recursive(
            &nesting_info.ancestor_chain,
            lca_depth,
            node_ranks_nested,
            want_last,
        )
    }

    /// Returns the `(last_face, first_face)` pair along the cross (sibling)
    /// axis for `rank_dir` -- the faces `cycle_faces`'s adjacent-sibling (3a)
    /// branch uses for a node positioned after / before its LCA-level
    /// sibling.
    fn cross_axis_extremal_faces(rank_dir: RankDir) -> (NodeFace, NodeFace) {
        match rank_dir {
            RankDir::TopToBottom | RankDir::BottomToTop => (NodeFace::Right, NodeFace::Left),
            RankDir::LeftToRight | RankDir::RightToLeft => (NodeFace::Bottom, NodeFace::Top),
        }
    }

    /// Returns whether the node at the end of `ancestor_chain` is the
    /// extremal (last, if `want_last`, else first) same-rank sibling in its
    /// immediate parent's rank container, recursively for every ancestor
    /// between (exclusive) `lca_depth` and the node itself (inclusive).
    ///
    /// Ancestors at or above `lca_depth` are not checked, since their
    /// relative order was already established by the LCA-level sibling index
    /// comparison in `cycle_faces`. Returns `true` trivially when the node
    /// itself is at `lca_depth` (nothing to check).
    fn sibling_is_extremal_recursive<'id>(
        ancestor_chain: &[NodeId<'id>],
        lca_depth: usize,
        node_ranks_nested: &NodeRanksNested<'id>,
        want_last: bool,
    ) -> bool {
        (lca_depth + 1..ancestor_chain.len()).all(|depth| {
            let parent_id = &ancestor_chain[depth - 1];
            let child_id = &ancestor_chain[depth];

            let Some(parent_ranks) = node_ranks_nested.ranks_for(Some(parent_id)) else {
                return false;
            };
            let Some(child_rank) = parent_ranks.get(child_id).copied() else {
                return false;
            };

            let mut same_rank_position = None;
            let mut same_rank_count = 0;
            for (sibling_id, sibling_rank) in parent_ranks.iter() {
                if *sibling_rank != child_rank {
                    continue;
                }
                if sibling_id == child_id {
                    same_rank_position = Some(same_rank_count);
                }
                same_rank_count += 1;
            }

            match same_rank_position {
                Some(position) if want_last => position + 1 == same_rank_count,
                Some(position) => position == 0,
                None => false,
            }
        })
    }

    /// Computes the [`EdgeFaceAssignment`] for a contained edge (one endpoint
    /// is an ancestor of the other).
    ///
    /// Assigns faces based on the hierarchy direction:
    /// - If `from` is an ancestor of `to` (downward edge), uses forward faces
    ///   matching the rank direction.
    /// - If `to` is an ancestor of `from` (upward edge), uses the reverse of
    ///   the forward faces.
    ///
    /// Falls back to `EdgeFaceAssignment::default()` (`None`, `None`) when
    /// either node is absent from `node_nesting_infos`.
    fn contained_edge_face_assignment<'id>(
        from_id: &NodeId<'id>,
        to_id: &NodeId<'id>,
        node_nesting_infos: &NodeNestingInfos<'id>,
        rank_dir: RankDir,
    ) -> EdgeFaceAssignment {
        let Some(info_from) = node_nesting_infos.get(from_id) else {
            return EdgeFaceAssignment::default();
        };
        let Some(info_to) = node_nesting_infos.get(to_id) else {
            return EdgeFaceAssignment::default();
        };

        let chain_from = &info_from.ancestor_chain;
        let chain_to = &info_to.ancestor_chain;

        let lca_depth = chain_from
            .iter()
            .zip(chain_to.iter())
            .take_while(|(a, b)| a == b)
            .count();

        let (from_face, to_face) = if lca_depth >= chain_from.len() {
            // `from` is an ancestor of `to` (downward edge) -- use forward
            // faces.
            Self::forward_faces(rank_dir)
        } else {
            // `to` is an ancestor of `from` (upward edge) -- use reverse faces.
            let (f, t) = Self::forward_faces(rank_dir);
            (t, f)
        };

        EdgeFaceAssignment {
            from_face: Some(from_face),
            to_face: Some(to_face),
        }
    }
}
