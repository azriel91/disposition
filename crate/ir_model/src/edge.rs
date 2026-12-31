pub use disposition_model_common::edge::{EdgeDescs, EdgeId, EdgeLabel, EdgeLabels};

pub use self::{
    edge::Edge, edge_face_assignment::EdgeFaceAssignment,
    edge_face_assignments::EdgeFaceAssignments, edge_group::EdgeGroup, edge_groups::EdgeGroups,
    edge_path_shares::EdgePathShares, edge_route_reversals::EdgeRouteReversals,
    interaction_edge_halo_options::InteractionEdgeHaloOptions,
};

#[allow(clippy::module_inception)] // We have an `edge` inner module, but it is intentional.
mod edge;
mod edge_face_assignment;
mod edge_face_assignments;
mod edge_group;
mod edge_groups;
mod edge_path_shares;
mod edge_route_reversals;
mod interaction_edge_halo_options;
