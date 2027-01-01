use disposition_taffy_model::{
    taffy::{
        self,
        style_helpers::{auto, line},
        Display, Style, TaffyTree,
    },
    TaffyNodeCtx,
};

/// Builds `taffy` nodes that lay out their children on top of each other.
pub(crate) struct TaffyStackBuilder;

impl TaffyStackBuilder {
    /// Returns a new node that lays out `child_ids` in the same position, sized
    /// to the largest child.
    ///
    /// Each child is stretched to the size of the node, so every child has the
    /// same position and size. This is used for the labels and descriptions of
    /// edges that share a path, which are shown one at a time.
    ///
    /// # Parameters
    ///
    /// * `taffy_tree`: the tree that contains `child_ids`.
    /// * `stack_style`: style of the new node, e.g. its margin. The `display`
    ///   and grid tracks are replaced.
    /// * `child_ids`: nodes to lay out on top of each other.
    pub(crate) fn build(
        taffy_tree: &mut TaffyTree<TaffyNodeCtx>,
        stack_style: Style,
        child_ids: &[taffy::NodeId],
    ) -> taffy::NodeId {
        child_ids.iter().for_each(|&child_id| {
            let child_style = taffy_tree
                .style(child_id)
                .expect("Expected stacked node to have a style.")
                .clone();
            let child_style_placed = Style {
                grid_row: line(1),
                grid_column: line(1),
                ..child_style
            };
            taffy_tree
                .set_style(child_id, child_style_placed)
                .expect("Expected to place stacked node in the grid cell.");
        });

        let style = Style {
            display: Display::Grid,
            grid_template_columns: vec![auto()],
            grid_template_rows: vec![auto()],
            ..stack_style
        };
        taffy_tree
            .new_with_children(style, child_ids)
            .expect("Expected to create stack node.")
    }
}
