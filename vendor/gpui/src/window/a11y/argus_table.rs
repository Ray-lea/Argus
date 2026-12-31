//! Cells prepainted by a virtual row use its geometry directly. Keep the
//! semantic parent on the stack so text and nested controls belong to the
//! same cell as in a table built from individual elements.
use super::{A11ySubtreeBuilder, Bounds, Pixels, Window, device_rect};
use accesskit::{Node, Role};

impl Window {
    /// Set the total row count (including the header) on the nearest table.
    /// Its body may draw virtual rows unknown to the header component.
    pub fn report_a11y_table_row_count(&mut self, count: usize) {
        if self.a11y.is_active()
            && let Some(table) = self
                .a11y
                .nodes
                .nodes_stack
                .iter_mut()
                .rev()
                .find(|node| matches!(node.role(), Role::Grid | Role::Table))
            && table.row_count() != Some(count)
        {
            table.set_row_count(count);
        }
    }

    /// Prepaint a directly drawn cell in the current accessible row. Its ID
    /// follows that row and the absolute column, even while scrolling.
    pub fn with_a11y_table_cell<R>(
        &mut self,
        column: usize,
        bounds: Bounds<Pixels>,
        label: Option<&str>,
        prepaint: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !self.a11y.is_active() {
            return prepaint(self);
        }
        let scale = self.scale_factor();
        let nodes = &mut self.a11y.nodes;
        let Some(&row) = nodes.ids_stack.last().filter(|_| {
            nodes
                .nodes_stack
                .last()
                .is_some_and(|node| node.role() == Role::Row)
        }) else {
            return prepaint(self);
        };
        let id = A11ySubtreeBuilder::new(row, nodes).synthetic_node_id(("table-cell", column));
        let mut cell = Node::new(Role::Cell);
        cell.set_bounds(device_rect(bounds, scale));
        cell.set_column_index(column);
        if let Some(label) = label {
            cell.set_label(label);
        }
        if !nodes.push(id, cell) {
            return prepaint(self);
        }
        self.a11y.node_bounds.insert(id, bounds);
        #[cfg(debug_assertions)]
        {
            let view = self.a11y.view_type_names.get(&self.current_view()).copied();
            self.a11y.nodes.record_node_info(
                id,
                super::debug::NodeDebugInfo {
                    synthetic: true,
                    view,
                    element_id: None,
                    source_location: None,
                },
            );
        }
        let result = prepaint(self);
        self.a11y.nodes.pop();
        result
    }
}
