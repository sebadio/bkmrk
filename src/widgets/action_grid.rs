//! Grid of labeled rows with shared, content-sized action columns.

use iced::advanced::widget::{self, Operation, Tree};
use iced::advanced::{Layout, Shell, layout, mouse, overlay, renderer};
use iced::widget::space;
use iced::{Element, Event, Length, Rectangle, Size, Vector, Widget as _};

/// A labeled row with optional action cells.
type Row<'a, Message, Theme, Renderer> = (
    Element<'a, Message, Theme, Renderer>,
    Vec<Option<Element<'a, Message, Theme, Renderer>>>,
);

/// Lays out labeled rows in which every action column has a shared width.
///
/// The width of each action column is measured from its widest widget, so
/// buttons in the same column line up even when their labels differ. Rows offer
/// up to the widest action list; missing cells are left empty.
pub(crate) struct ActionGrid<'a, Message, Theme, Renderer> {
    cells: Vec<Element<'a, Message, Theme, Renderer>>,
    action_columns: usize,
    row_spacing: f32,
    column_spacing: f32,
    label_spacing: f32,
}

impl<'a, Message, Theme, Renderer> ActionGrid<'a, Message, Theme, Renderer> {
    /// Build a grid from rows of a label and optional action cells.
    pub(crate) fn new(rows: impl IntoIterator<Item = Row<'a, Message, Theme, Renderer>>) -> Self {
        let rows: Vec<_> = rows.into_iter().collect();
        let action_columns = rows
            .iter()
            .map(|(_, actions)| actions.len())
            .max()
            .unwrap_or(0);
        let mut cells = Vec::with_capacity(rows.len() * (1 + action_columns));

        for (label, actions) in rows {
            cells.push(label);
            let mut actions = actions.into_iter();
            for _ in 0..action_columns {
                cells.push(actions.next().flatten().unwrap_or_else(placeholder));
            }
        }

        Self {
            cells,
            action_columns,
            row_spacing: 0.0,
            column_spacing: 0.0,
            label_spacing: 0.0,
        }
    }

    /// Set the vertical space between rows.
    pub(crate) fn row_spacing(mut self, spacing: f32) -> Self {
        self.row_spacing = spacing;
        self
    }

    /// Set the horizontal space between action columns.
    pub(crate) fn column_spacing(mut self, spacing: f32) -> Self {
        self.column_spacing = spacing;
        self
    }

    /// Set the horizontal space between the label and the action columns.
    pub(crate) fn label_spacing(mut self, spacing: f32) -> Self {
        self.label_spacing = spacing;
        self
    }
}

fn placeholder<'a, Message, Theme, Renderer>() -> Element<'a, Message, Theme, Renderer> {
    space().boxed()
}

impl<Message, Theme, Renderer> widget::Meta for ActionGrid<'_, Message, Theme, Renderer> {}

impl<Message, Theme, Renderer> widget::Widget<Message, Theme, Renderer>
    for ActionGrid<'_, Message, Theme, Renderer>
{
    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fill,
            height: Length::Fit,
        }
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.cells);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let size = self.size();
        let limits = limits.width(size.width).height(size.height);
        let available_width = limits.max.width;
        let stride = self.action_columns + 1;
        let rows = self.cells.len() / stride;

        if self.action_columns == 0 {
            let mut y = 0.0;
            for row in 0..rows {
                let index = row * stride;
                self.cells[index].layout(
                    &mut tree.children[index],
                    renderer,
                    &limits.width(Length::Fixed(available_width)),
                );
                let height = tree.children[index].size.height;
                tree.children[index].translation = Vector::new(0.0, y);
                y += height + self.row_spacing;
            }

            tree.size = limits.resolve(
                size.width,
                size.height,
                Size::new(available_width, total_height(rows, y, self.row_spacing)),
            );
            return;
        }

        let mut column_widths = vec![0.0_f32; self.action_columns];
        let measure_limits = limits.width(Length::Shrink).height(Length::Shrink);

        for row in 0..rows {
            for (column, width) in column_widths.iter_mut().enumerate() {
                let index = row * stride + 1 + column;
                self.cells[index].layout(&mut tree.children[index], renderer, &measure_limits);
                *width = width.max(tree.children[index].size.width);
            }
        }

        let action_width = column_widths.iter().sum::<f32>()
            + self.column_spacing * self.action_columns.saturating_sub(1) as f32;
        let label_width = (available_width - action_width - self.label_spacing).max(0.0);
        let action_x = (available_width - action_width).max(0.0);
        let action_limits = |column: usize| {
            limits
                .width(Length::Fixed(column_widths[column]))
                .height(Length::Shrink)
        };
        let label_limits = limits
            .width(Length::Fixed(label_width))
            .height(Length::Shrink);
        let mut y = 0.0;

        for row in 0..rows {
            let label_index = row * stride;
            self.cells[label_index].layout(
                &mut tree.children[label_index],
                renderer,
                &label_limits,
            );
            let label_height = tree.children[label_index].size.height;
            let mut row_height = label_height;

            for column in 0..self.action_columns {
                let index = row * stride + 1 + column;
                self.cells[index].layout(
                    &mut tree.children[index],
                    renderer,
                    &action_limits(column),
                );
                row_height = row_height.max(tree.children[index].size.height);
            }

            tree.children[label_index].translation =
                Vector::new(0.0, y + (row_height - label_height) / 2.0);

            let mut x = action_x;
            for (column, width) in column_widths.iter().enumerate() {
                let index = row * stride + 1 + column;
                let height = tree.children[index].size.height;
                tree.children[index].translation = Vector::new(x, y + (row_height - height) / 2.0);
                x += width + self.column_spacing;
            }

            y += row_height + self.row_spacing;
        }

        tree.size = limits.resolve(
            size.width,
            size.height,
            Size::new(available_width, total_height(rows, y, self.row_spacing)),
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            self.cells
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
                .for_each(|(cell, (layout, state))| {
                    cell.operate(state, layout, viewport, renderer, operation);
                });
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for (cell, (layout, tree)) in self
            .cells
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
        {
            cell.update(tree, event, layout, cursor, renderer, shell, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.cells
            .iter()
            .zip(layout.iter(&tree.children))
            .map(|(cell, (layout, tree))| {
                cell.mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if layout.bounds().intersection(viewport).is_some() {
            for (cell, (layout, tree)) in self
                .cells
                .iter()
                .zip(layout.iter(&tree.children))
                .filter(|(_, (layout, _))| layout.bounds().intersects(viewport))
            {
                cell.draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.cells,
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

fn total_height(rows: usize, y: f32, row_spacing: f32) -> f32 {
    if rows == 0 {
        0.0
    } else {
        (y - row_spacing).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Theme;
    use iced::advanced::Widget;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;

    type TestElement = Element<'static, (), Theme, ()>;

    struct TestItem {
        width: f32,
        height: f32,
    }

    impl widget::Meta for TestItem {}

    impl widget::Widget<(), Theme, ()> for TestItem {
        fn size(&self) -> Size<Length> {
            Size {
                width: Length::Fit,
                height: Length::Fit,
            }
        }

        fn layout(&mut self, tree: &mut Tree, _renderer: &(), limits: &layout::Limits) {
            tree.size =
                limits.resolve(Length::Fit, Length::Fit, Size::new(self.width, self.height));
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }
    }

    fn item(width: f32, height: f32) -> TestElement {
        TestItem { width, height }.boxed()
    }

    #[test]
    fn action_columns_use_their_widest_cell_and_align_across_rows() {
        let mut grid = ActionGrid::new([
            (
                item(80.0, 20.0),
                vec![Some(item(30.0, 20.0)), Some(item(50.0, 20.0))],
            ),
            (item(100.0, 20.0), vec![None, Some(item(70.0, 20.0))]),
            (
                item(90.0, 20.0),
                vec![Some(item(60.0, 20.0)), Some(item(40.0, 20.0))],
            ),
        ])
        .row_spacing(10.0)
        .column_spacing(8.0)
        .label_spacing(12.0);

        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        grid.layout(
            &mut tree,
            &(),
            &Limits::new(Size::ZERO, Size::new(400.0, 400.0)),
        );

        assert_eq!(tree.size, Size::new(400.0, 80.0));

        let widths = tree
            .children
            .iter()
            .map(|child| child.size.width)
            .collect::<Vec<_>>();
        assert_eq!(
            widths,
            vec![250.0, 60.0, 70.0, 250.0, 60.0, 70.0, 250.0, 60.0, 70.0]
        );

        let xs = tree
            .children
            .iter()
            .map(|child| child.translation.x)
            .collect::<Vec<_>>();
        assert_eq!(
            xs,
            vec![0.0, 262.0, 330.0, 0.0, 262.0, 330.0, 0.0, 262.0, 330.0]
        );

        let ys = tree
            .children
            .iter()
            .map(|child| child.translation.y)
            .collect::<Vec<_>>();
        assert_eq!(ys, vec![0.0, 0.0, 0.0, 30.0, 40.0, 30.0, 60.0, 60.0, 60.0]);
    }

    #[test]
    fn action_columns_recompute_when_content_changes() {
        let mut grid = ActionGrid::new([
            (
                item(80.0, 20.0),
                vec![Some(item(30.0, 20.0)), Some(item(50.0, 20.0))],
            ),
            (item(80.0, 20.0), vec![None, Some(item(70.0, 20.0))]),
        ])
        .column_spacing(8.0)
        .label_spacing(12.0);

        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        let limits = Limits::new(Size::ZERO, Size::new(300.0, 300.0));
        grid.layout(&mut tree, &(), &limits);
        assert_eq!(tree.children[1].size.width, 30.0);
        assert_eq!(tree.children[2].size.width, 70.0);

        let mut grid = ActionGrid::new([
            (
                item(80.0, 20.0),
                vec![Some(item(90.0, 20.0)), Some(item(50.0, 20.0))],
            ),
            (item(80.0, 20.0), vec![None, Some(item(20.0, 20.0))]),
        ])
        .column_spacing(8.0)
        .label_spacing(12.0);

        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        assert_eq!(tree.children[1].size.width, 90.0);
        assert_eq!(tree.children[2].size.width, 50.0);
    }
}
