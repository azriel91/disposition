use disposition_input_ir_model::EdgeAnimationActive;
use disposition_ir_model::IrDiagram;
use disposition_model_common::{
    edge::{ARC_RADIUS, TO_PROTRUSION_MIN_PX},
    Map,
};
use disposition_taffy_model::{
    taffy::{self, FlexDirection, LengthPercentageAuto, Position, TaffyTree},
    EdgeDescPlacement, TaffyNodeCtx, TaffyNodeKind, TaffyNodeMappings,
};

use crate::{TaffyNodeAbsoluteCoordinatesCalculator, TaffyToSvgElementsMapper};

/// Smallest distance in pixels that is worth laying the diagram out again for.
const DISTANCE_MIN: f32 = 1.0;

/// Pixels kept between a moved description and the next item, which leaves
/// room for an arrow head and a rounded corner.
const SPACE_KEPT: f32 = TO_PROTRUSION_MIN_PX + ARC_RADIUS;

/// Start and end of an item along the flex direction of its container.
///
/// Coordinates increase in the order that items are laid out, so both values
/// are negated for reversed flex directions.
#[derive(Clone, Copy, Debug)]
struct FlowExtent {
    /// Coordinate where the item starts, e.g. `150.0`.
    start: f32,
    /// Coordinate where the item ends, e.g. `173.0`.
    end: f32,
}

impl FlowExtent {
    /// Returns the extent of a rectangle along `flex_direction`.
    fn from_rect(x: f32, y: f32, width: f32, height: f32, flex_direction: FlexDirection) -> Self {
        let (start, length) = match flex_direction {
            FlexDirection::Column | FlexDirection::ColumnReverse => (y, height),
            FlexDirection::Row | FlexDirection::RowReverse => (x, width),
        };
        match flex_direction {
            FlexDirection::Column | FlexDirection::Row => FlowExtent {
                start,
                end: start + length,
            },
            FlexDirection::ColumnReverse | FlexDirection::RowReverse => FlowExtent {
                start: -(start + length),
                end: -start,
            },
        }
    }

    /// Returns the smallest extent that contains both extents.
    fn union(self, other: FlowExtent) -> Self {
        let start = self.start.min(other.start);
        let end = self.end.max(other.end);
        FlowExtent { start, end }
    }
}

/// Where the U shaped edge descriptions of one container are laid out and
/// drawn.
#[derive(Clone, Copy, Debug)]
struct ContainerMovement {
    /// `taffy` node of the container.
    container_id: taffy::NodeId,
    /// Flex direction of the container's parent.
    flex_direction: FlexDirection,
    /// Extent of the description boxes where they are laid out.
    laid_out: FlowExtent,
    /// Extent of the description boxes where they are drawn.
    drawn: FlowExtent,
}

/// Reclaims the space that `taffy` reserves for descriptions of U shaped edges,
/// which are drawn elsewhere.
///
/// Routing moves these descriptions towards their nodes after layout, which
/// leaves the space they were laid out in empty. Laying the diagram out again
/// with the content after each description pulled up closes that space.
///
/// The margins, padding, and flex `gap` between a moved description and the
/// item beside it are also reduced, down to the space for an arrow head. Space
/// next to an edge router is kept.
pub(super) struct UTurnDescSpaceReclaimer;

impl UTurnDescSpaceReclaimer {
    /// Changes the styles of `taffy_node_mappings` to close the empty spaces.
    ///
    /// Returns whether any style changed, in which case the layout has to be
    /// computed again.
    pub(super) fn reclaim(
        ir_diagram: &IrDiagram<'static>,
        taffy_node_mappings: &mut TaffyNodeMappings<'static>,
    ) -> bool {
        let movements = Self::movements(ir_diagram, taffy_node_mappings);

        movements.into_iter().fold(false, |is_changed, movement| {
            let is_movement_reclaimed = Self::movement_reclaim(taffy_node_mappings, movement);
            is_changed || is_movement_reclaimed
        })
    }

    /// Returns how far each container of U shaped edge descriptions is drawn
    /// from where it is laid out.
    fn movements(
        ir_diagram: &IrDiagram<'static>,
        taffy_node_mappings: &TaffyNodeMappings<'static>,
    ) -> Vec<ContainerMovement> {
        let desc_taffy_nodes = taffy_node_mappings
            .edge_description_taffy_nodes
            .iter()
            .filter(|(_, nodes)| nodes.placement == EdgeDescPlacement::BesideUTurn)
            .collect::<Vec<_>>();
        if desc_taffy_nodes.is_empty() {
            return Vec::new();
        }

        // Routing determines where the descriptions are drawn.
        let svg_elements = TaffyToSvgElementsMapper::map(
            ir_diagram,
            taffy_node_mappings,
            EdgeAnimationActive::Always,
        );
        let taffy_tree = &taffy_node_mappings.taffy_tree;

        let container_id_to_movement = desc_taffy_nodes.into_iter().fold(
            Map::<taffy::NodeId, ContainerMovement>::new(),
            |mut container_id_to_movement, (edge_id, nodes)| {
                let desc_info = svg_elements
                    .edge_description_infos
                    .iter()
                    .find(|desc_info| desc_info.edge_id == *edge_id);
                // Boxes of edges that share a path are children of a stack
                // node, so the container isn't necessarily the box's parent.
                let container_id = Some(nodes.container_taffy_node_id);
                let layout = taffy_tree.layout(nodes.description_taffy_node_id).ok();
                let (Some(desc_info), Some(container_id), Some(layout)) =
                    (desc_info, container_id, layout)
                else {
                    return container_id_to_movement;
                };
                let flex_direction = taffy_tree
                    .parent(container_id)
                    .and_then(|parent_id| taffy_tree.style(parent_id).ok())
                    .map(|style| style.flex_direction);
                let Some(flex_direction) = flex_direction else {
                    return container_id_to_movement;
                };
                let coordinates = TaffyNodeAbsoluteCoordinatesCalculator::calculate(
                    taffy_tree,
                    nodes.description_taffy_node_id,
                    layout,
                );
                let laid_out = FlowExtent::from_rect(
                    coordinates.x,
                    coordinates.y,
                    layout.size.width,
                    layout.size.height,
                    flex_direction,
                );
                let drawn = FlowExtent::from_rect(
                    desc_info.x,
                    desc_info.y,
                    desc_info.width,
                    desc_info.height,
                    flex_direction,
                );

                let movement =
                    container_id_to_movement
                        .entry(container_id)
                        .or_insert(ContainerMovement {
                            container_id,
                            flex_direction,
                            laid_out,
                            drawn,
                        });
                movement.laid_out = movement.laid_out.union(laid_out);
                movement.drawn = movement.drawn.union(drawn);
                container_id_to_movement
            },
        );

        container_id_to_movement.into_values().collect()
    }

    /// Pulls items together around a container whose descriptions are moved.
    ///
    /// Descriptions drawn before where they are laid out leave space after the
    /// container, and descriptions drawn after it leave space before the next
    /// rank's content. The space is shared between the container and the items
    /// after it, because `taffy` sizes a parent wrongly when an item's size
    /// plus margins is negative.
    fn movement_reclaim(
        taffy_node_mappings: &mut TaffyNodeMappings<'static>,
        movement: ContainerMovement,
    ) -> bool {
        let TaffyNodeMappings {
            taffy_tree,
            taffy_id_to_kind,
            ..
        } = taffy_node_mappings;
        let ContainerMovement {
            container_id,
            flex_direction,
            laid_out,
            drawn,
        } = movement;

        let distance_moved = drawn.start - laid_out.start;
        if distance_moved.abs() < DISTANCE_MIN {
            return false;
        }
        let Some(parent_id) = taffy_tree.parent(container_id) else {
            return false;
        };
        let Ok(siblings) = taffy_tree.children(parent_id) else {
            return false;
        };
        let Some(index) = siblings.iter().position(|&id| id == container_id) else {
            return false;
        };
        let is_router = |taffy_node_id: &taffy::NodeId| {
            matches!(
                taffy_id_to_kind.get(taffy_node_id),
                Some(TaffyNodeKind::EdgeGridRouter { .. })
            )
        };
        let previous_item_id = siblings[..index].iter().rfind(|id| !is_router(id)).copied();
        let follower_ids = siblings[index + 1..]
            .iter()
            .filter(|id| !is_router(id))
            .copied()
            .collect::<Vec<_>>();
        // Extents of the items directly beside the container. The space next to
        // a router is kept, because edges turn there.
        let sibling_previous = index
            .checked_sub(1)
            .map(|index| siblings[index])
            .filter(|id| !is_router(id))
            .and_then(|id| Self::flow_extent(taffy_tree, id, flex_direction));
        let sibling_next = siblings
            .get(index + 1)
            .copied()
            .filter(|id| !is_router(id))
            .and_then(|id| Self::flow_extent(taffy_tree, id, flex_direction));

        // Followers are not pulled over the content before the container.
        let distance_free = previous_item_id
            .zip(follower_ids.first().copied())
            .and_then(|(previous_id, follower_id)| {
                let previous = Self::flow_extent(taffy_tree, previous_id, flex_direction)?;
                let follower = Self::flow_extent(taffy_tree, follower_id, flex_direction)?;
                Some(follower.start - previous.end)
            })
            .unwrap_or(f32::MAX);

        let is_drawn_before = distance_moved < 0.0;
        let distance_after = if is_drawn_before {
            let distance_spare = sibling_next
                .map(|next| next.start - drawn.end - SPACE_KEPT)
                .unwrap_or(0.0);
            distance_spare.max(-distance_moved)
        } else {
            distance_moved
        };
        let distance_after = distance_after.min(distance_free).max(0.0);
        // Descriptions drawn towards the next rank also have spare space before
        // them.
        let distance_before = if is_drawn_before {
            0.0
        } else {
            sibling_previous
                .map(|previous| laid_out.start - previous.end - SPACE_KEPT)
                .unwrap_or(0.0)
                .max(0.0)
        };

        // Reducing the margin before the container moves the followers too.
        let reclaimed_before = Self::margin_reduce(
            taffy_tree,
            container_id,
            flex_direction,
            false,
            distance_before,
        );
        let mut distance_remaining = distance_after;
        std::iter::once(container_id)
            .chain(follower_ids)
            .for_each(|taffy_node_id| {
                // The container gives up space after it, and each follower
                // before it.
                let is_after = taffy_node_id == container_id;
                let reclaimed = Self::margin_reduce(
                    taffy_tree,
                    taffy_node_id,
                    flex_direction,
                    is_after,
                    distance_remaining,
                );
                distance_remaining -= reclaimed;
            });
        let reclaimed_after = distance_after - distance_remaining;

        // A description that is drawn before where it is laid out moves with
        // the content before it, so the container moves instead of the
        // followers only.
        if is_drawn_before {
            let is_reverse = matches!(
                flex_direction,
                FlexDirection::RowReverse | FlexDirection::ColumnReverse
            );
            let flow_sign = if is_reverse { -1.0 } else { 1.0 };
            let offset = -flow_sign * reclaimed_after.min(-distance_moved);
            Self::inset_set(taffy_tree, container_id, flex_direction, offset);
        }

        reclaimed_before + reclaimed_after > 0.0
    }

    /// Returns the extent of a `taffy` node along the flex direction.
    fn flow_extent(
        taffy_tree: &TaffyTree<TaffyNodeCtx>,
        taffy_node_id: taffy::NodeId,
        flex_direction: FlexDirection,
    ) -> Option<FlowExtent> {
        let layout = taffy_tree.layout(taffy_node_id).ok()?;
        let coordinates =
            TaffyNodeAbsoluteCoordinatesCalculator::calculate(taffy_tree, taffy_node_id, layout);
        let flow_extent = FlowExtent::from_rect(
            coordinates.x,
            coordinates.y,
            layout.size.width,
            layout.size.height,
            flex_direction,
        );

        Some(flow_extent)
    }

    /// Reduces the margin on one side of a flex item, up to the space that the
    /// item's size and margins allow.
    ///
    /// Returns the pixels that the margin is reduced by.
    fn margin_reduce(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        taffy_node_id: taffy::NodeId,
        flex_direction: FlexDirection,
        is_after: bool,
        distance: f32,
    ) -> f32 {
        let (Ok(style), Ok(layout)) = (
            taffy_tree.style(taffy_node_id),
            taffy_tree.layout(taffy_node_id),
        ) else {
            return 0.0;
        };
        let mut style = style.clone();
        let margin = &mut style.margin;
        let (margin_before, margin_after, length) = match flex_direction {
            FlexDirection::Column => (&mut margin.top, &mut margin.bottom, layout.size.height),
            FlexDirection::ColumnReverse => {
                (&mut margin.bottom, &mut margin.top, layout.size.height)
            }
            FlexDirection::Row => (&mut margin.left, &mut margin.right, layout.size.width),
            FlexDirection::RowReverse => (&mut margin.right, &mut margin.left, layout.size.width),
        };
        // Margins are only set in pixels, or left as the default of zero.
        let margin_before_value = margin_before.into_raw().value();
        let margin_after_value = margin_after.into_raw().value();
        let distance_available = (length + margin_before_value + margin_after_value).max(0.0);
        let reclaimed = distance.min(distance_available);
        if reclaimed <= 0.0 {
            return 0.0;
        }
        let (margin_changed, margin_value) = if is_after {
            (margin_after, margin_after_value)
        } else {
            (margin_before, margin_before_value)
        };
        *margin_changed = LengthPercentageAuto::length(margin_value - reclaimed);

        match taffy_tree.set_style(taffy_node_id, style) {
            Ok(()) => reclaimed,
            Err(_) => 0.0,
        }
    }

    /// Moves a flex item along the flex direction without moving other items.
    fn inset_set(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        taffy_node_id: taffy::NodeId,
        flex_direction: FlexDirection,
        offset: f32,
    ) {
        let Ok(style) = taffy_tree.style(taffy_node_id) else {
            return;
        };
        let mut style = style.clone();
        // `taffy` ignores the inset of a `Position::Static` item.
        style.position = Position::Relative;
        let inset = LengthPercentageAuto::length(offset);
        match flex_direction {
            FlexDirection::Column | FlexDirection::ColumnReverse => style.inset.top = inset,
            FlexDirection::Row | FlexDirection::RowReverse => style.inset.left = inset,
        }
        taffy_tree
            .set_style(taffy_node_id, style)
            .expect("`TaffyTree::set_style` should be infallible.");
    }
}
