//! Drag-to-reorder handling for the custom feed order.

use iced::{Point, Task};
use uuid::Uuid;

use crate::core::query::{self, Sort};
use crate::{App, Message, Notice};

impl App {
    pub(crate) fn handle_drag_start(&mut self, id: Uuid) -> Task<Message> {
        self.drag_over = None;
        self.dragging = None;
        self.cursor = None;
        if self.sort != Sort::Custom {
            return Task::none();
        }
        if let Some(note) = self.read_only_error(id) {
            self.notice = Some(Notice::Sidebar(note));
            return Task::none();
        }
        if self.library.find(id).is_some() {
            self.dragging = Some(id);
        }
        Task::none()
    }

    pub(crate) fn handle_drag_over(&mut self, id: Uuid) -> Task<Message> {
        let Some(from) = self.dragging else {
            return Task::none();
        };
        if id == from || self.library.find(id).is_none() {
            if self.drag_over == Some(id) {
                self.drag_over = None;
            }
            return Task::none();
        }
        self.drag_over = Some(id);
        Task::none()
    }

    pub(crate) fn handle_drag_leave(&mut self, id: Uuid) -> Task<Message> {
        if self.drag_over == Some(id) {
            self.drag_over = None;
        }
        Task::none()
    }

    pub(crate) fn handle_cursor_moved(&mut self, position: Point) -> Task<Message> {
        if self.dragging.is_some() {
            self.cursor = Some(position);
        }
        Task::none()
    }

    pub(crate) fn handle_drop(&mut self) -> Task<Message> {
        self.cursor = None;
        let Some(from) = self.dragging.take() else {
            self.drag_over = None;
            return Task::none();
        };
        let Some(to) = self.drag_over.take() else {
            return Task::none();
        };
        if from == to {
            return Task::none();
        }
        self.move_card(from, to)
    }

    /// Repair duplicate positions after a library load and save only the
    /// bookmarks whose keys changed.
    pub(crate) fn repair_loaded_positions(&mut self) -> Task<Message> {
        let changed = self.library.repair_positions();
        self.persist_changed_positions(changed)
    }

    /// Move `from` into `to`'s current slot in the Custom order: dragging a
    /// card downward lands it after the target, and dragging upward lands it
    /// before the target. Duplicate keys are repaired before neighbor
    /// calculation, and only genuinely changed positions are persisted.
    pub(crate) fn move_card(&mut self, from: Uuid, to: Uuid) -> Task<Message> {
        if from == to || self.sort != Sort::Custom {
            return Task::none();
        }
        let Some(source) = self.library.find(from).cloned() else {
            return Task::none();
        };
        if source.is_read_only() {
            self.notice = Some(Notice::Sidebar(crate::read_only_message(&source)));
            return Task::none();
        }
        if self.library.find(to).is_none() {
            return Task::none();
        }

        let mut changed = self.library.repair_positions();
        let mut ordered: Vec<Uuid> = query::select(
            &self.library.bookmarks,
            &self.view,
            &self.search,
            Sort::Custom,
        )
        .into_iter()
        .map(|bookmark| bookmark.id)
        .collect();
        let Some(from_index) = ordered.iter().position(|id| *id == from) else {
            self.invalidate_visible();
            return self.persist_changed_positions(changed);
        };
        let Some(to_index) = ordered.iter().position(|id| *id == to) else {
            self.invalidate_visible();
            return self.persist_changed_positions(changed);
        };
        if from_index == to_index {
            self.invalidate_visible();
            return self.persist_changed_positions(changed);
        }

        let moved = ordered.remove(from_index);
        ordered.insert(to_index, moved);
        let above = to_index
            .checked_sub(1)
            .and_then(|index| ordered.get(index).copied());
        let below = ordered.get(to_index + 1).copied();

        if let (Some(above_id), Some(below_id)) = (above, below) {
            let Some(above_pos) = self
                .library
                .find(above_id)
                .map(|bookmark| bookmark.position.clone())
            else {
                self.invalidate_visible();
                return self.persist_changed_positions(changed);
            };
            let Some(below_pos) = self
                .library
                .find(below_id)
                .map(|bookmark| bookmark.position.clone())
            else {
                self.invalidate_visible();
                return self.persist_changed_positions(changed);
            };
            if above_pos >= below_pos {
                self.invalidate_visible();
                return self.persist_changed_positions(changed);
            }
        }

        if self.library.set_position_between(from, above, below) {
            changed.push(from);
        }
        changed.sort();
        changed.dedup();
        self.invalidate_visible();
        self.persist_changed_positions(changed)
    }

    fn persist_changed_positions(&mut self, ids: Vec<Uuid>) -> Task<Message> {
        let mut tasks = Vec::with_capacity(ids.len());
        for id in ids {
            tasks.push(self.persist_bookmark(id));
        }
        Task::batch(tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::query::View;
    use crate::core::store::Library;
    use fractional_index::FractionalIndex as Pos;

    fn app_with_three_bookmarks() -> (App, Uuid, Uuid, Uuid) {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let first = app.library.add_url("https://example.com/first").unwrap();
        let second = app.library.add_url("https://example.com/second").unwrap();
        let third = app.library.add_url("https://example.com/third").unwrap();
        for (bookmark, position) in [(&first, "80"), (&second, "8080"), (&third, "8180")] {
            let stored = app
                .library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == bookmark.id)
                .unwrap();
            stored.position = Pos::from_string(position).unwrap();
            stored.updated_at = String::from("2026-01-01T00:00:00.000Z");
            stored.position_updated_at = String::from("2026-01-02T00:00:00.000Z");
        }
        app.invalidate_visible();
        app.sync_visible();
        (app, first.id, second.id, third.id)
    }

    fn ordered_ids(app: &App) -> Vec<Uuid> {
        query::select(&app.library.bookmarks, &View::All, "", Sort::Custom)
            .into_iter()
            .map(|bookmark| bookmark.id)
            .collect()
    }

    #[test]
    fn drop_moves_card_into_target_slot_and_updates_only_position_timestamp() {
        let (mut app, first, second, third) = app_with_three_bookmarks();

        let _ = app.dispatch(Message::DragStart(first));
        assert_eq!(app.dragging, Some(first));
        let _ = app.dispatch(Message::DragOver(third));
        assert_eq!(app.drag_over, Some(third));
        let _ = app.dispatch(Message::Drop);

        assert_eq!(app.dragging, None);
        assert_eq!(app.drag_over, None);
        assert_eq!(ordered_ids(&app), vec![second, third, first]);
        let moved = app.library.find(first).unwrap();
        assert_eq!(moved.updated_at, "2026-01-01T00:00:00.000Z");
        assert_ne!(moved.position_updated_at, "2026-01-02T00:00:00.000Z");

        let _ = app.dispatch(Message::DragStart(first));
        let _ = app.dispatch(Message::DragOver(second));
        let _ = app.dispatch(Message::Drop);
        assert_eq!(ordered_ids(&app), vec![first, second, third]);
    }

    #[test]
    fn dragging_over_source_is_ignored_and_leave_only_clears_matching_target() {
        let (mut app, first, second, third) = app_with_three_bookmarks();

        let _ = app.dispatch(Message::DragOver(first));
        assert_eq!(app.drag_over, None);

        let _ = app.dispatch(Message::DragStart(second));
        let _ = app.dispatch(Message::DragOver(second));
        assert_eq!(app.drag_over, None);
        let _ = app.dispatch(Message::DragOver(first));
        assert_eq!(app.drag_over, Some(first));
        let _ = app.dispatch(Message::DragLeave(third));
        assert_eq!(app.drag_over, Some(first));
        let _ = app.dispatch(Message::DragLeave(first));
        assert_eq!(app.drag_over, None);
        let _ = app.dispatch(Message::Drop);
        assert_eq!(app.dragging, None);
        assert_eq!(ordered_ids(&app), vec![first, second, third]);
    }

    #[test]
    fn drag_is_unavailable_outside_custom_sort_and_for_read_only_cards() {
        let (mut app, first, _second, _third) = app_with_three_bookmarks();
        app.sort = Sort::Newest;
        let _ = app.dispatch(Message::DragStart(first));
        assert_eq!(app.dragging, None);

        app.sort = Sort::Custom;
        {
            let stored = app
                .library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == first)
                .unwrap();
            stored.schema_version = crate::core::bookmark::CURRENT_SCHEMA_VERSION + 1;
        }
        let _ = app.dispatch(Message::DragStart(first));
        assert_eq!(app.dragging, None);
        assert!(matches!(app.notice, Some(Notice::Sidebar(_))));
    }

    #[test]
    fn moving_last_of_tied_cards_to_the_top_repairs_and_lands_on_top() {
        let (mut app, first, second, third) = app_with_three_bookmarks();
        for id in [first, second, third] {
            app.library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .unwrap()
                .position = Pos::default();
        }
        let before = ordered_ids(&app);
        let source = *before.last().unwrap();
        let target = before[0];
        let mut expected = before.clone();
        let moved = expected.pop().unwrap();
        expected.insert(0, moved);

        let _ = app.dispatch(Message::DragStart(source));
        let _ = app.dispatch(Message::DragOver(target));
        let _ = app.dispatch(Message::Drop);

        assert_eq!(ordered_ids(&app), expected);
        assert_strict_positions(&app);
    }

    #[test]
    fn moving_within_a_tied_group_preserves_every_card_order() {
        let (mut app, _first, _second, _third) = app_with_three_bookmarks();
        let _fourth = app.library.add_url("https://example.com/fourth").unwrap();
        for bookmark in &mut app.library.bookmarks {
            bookmark.position = Pos::default();
        }
        let before = ordered_ids(&app);
        let source = before[2];
        let target = before[1];
        let mut expected = before.clone();
        let moved = expected.remove(2);
        expected.insert(1, moved);

        let _ = app.dispatch(Message::DragStart(source));
        let _ = app.dispatch(Message::DragOver(target));
        let _ = app.dispatch(Message::Drop);

        assert_eq!(ordered_ids(&app), expected);
        assert_strict_positions(&app);

        let source = expected[3];
        let target = expected[0];
        let mut expected_top = expected.clone();
        let moved = expected_top.remove(3);
        expected_top.insert(0, moved);
        let _ = app.dispatch(Message::DragStart(source));
        let _ = app.dispatch(Message::DragOver(target));
        let _ = app.dispatch(Message::Drop);
        assert_eq!(ordered_ids(&app), expected_top);
        assert_strict_positions(&app);
    }

    #[test]
    fn cursor_follows_drag_without_reordering_until_drop_and_clears_on_cancel() {
        let (mut app, first, second, third) = app_with_three_bookmarks();
        let before = ordered_ids(&app);
        let _ = app.dispatch(Message::CursorMoved(Point::new(1.0, 2.0)));
        assert_eq!(app.cursor, None);

        let _ = app.dispatch(Message::DragStart(first));
        assert_eq!(app.cursor, None);
        let _ = app.dispatch(Message::CursorMoved(Point::new(40.0, 50.0)));
        assert_eq!(app.cursor, Some(Point::new(40.0, 50.0)));
        assert_eq!(ordered_ids(&app), before);

        let _ = app.dispatch(Message::DragOver(third));
        let _ = app.dispatch(Message::Drop);
        assert_eq!(app.cursor, None);
        assert_eq!(ordered_ids(&app), vec![second, third, first]);

        let _ = app.dispatch(Message::DragStart(first));
        let _ = app.dispatch(Message::CursorMoved(Point::new(70.0, 80.0)));
        assert_eq!(app.cursor, Some(Point::new(70.0, 80.0)));
        let _ = app.dispatch(Message::Dismiss);
        assert_eq!(app.dragging, None);
        assert_eq!(app.drag_over, None);
        assert_eq!(app.cursor, None);
    }

    #[test]
    fn missing_drop_target_leaves_order_and_positions_unchanged() {
        let (mut app, first, second, third) = app_with_three_bookmarks();
        let before = ordered_ids(&app);
        let positions: Vec<Pos> = [first, second, third]
            .into_iter()
            .map(|id| app.library.find(id).unwrap().position.clone())
            .collect();

        let _ = app.move_card(first, Uuid::new_v4());

        assert_eq!(ordered_ids(&app), before);
        let after: Vec<Pos> = [first, second, third]
            .into_iter()
            .map(|id| app.library.find(id).unwrap().position.clone())
            .collect();
        assert_eq!(after, positions);
    }

    #[test]
    fn loading_repairs_positions_and_schedules_only_changed_cards_for_save() {
        let (mut app, first, second, third) = app_with_three_bookmarks();
        for id in [first, second, third] {
            app.library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .unwrap()
                .position = Pos::default();
        }
        app.clear_drag();
        let _ = app.repair_loaded_positions();
        assert_strict_positions(&app);
        assert!(!app.save_versions.is_empty());
    }

    fn assert_strict_positions(app: &App) {
        let positions: Vec<Pos> =
            query::select(&app.library.bookmarks, &View::All, "", Sort::Custom)
                .into_iter()
                .map(|bookmark| bookmark.position.clone())
                .collect();
        assert!(positions.windows(2).all(|window| window[0] < window[1]));
    }
}
