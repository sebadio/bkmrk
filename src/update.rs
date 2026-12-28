//! Per-concern update handlers. The top-level dispatcher stays small and maps
//! grouped sub-messages back into the parent `Message` type.

mod add;
mod cards;
mod drag;
mod import;
mod library;
mod search;
mod settings;
mod startup;
mod updater;

pub(crate) use add::AddFormMessage;
pub(crate) use import::ImportMessage;
pub(crate) use library::{LibrarySwitchMessage, SwitchedLibrary};
pub(crate) use search::SearchMessage;
pub(crate) use settings::SettingsMessage;
pub(crate) use startup::{StartupData, load_startup};
pub(crate) use updater::{UpdateMessage, UpdateState, UpdateSupport, current_install_support};

use iced::Task;

use crate::{App, Message};

impl App {
    pub(crate) fn dispatch(&mut self, message: Message) -> Task<Message> {
        let background_message = matches!(
            &message,
            Message::UndoExpired
                | Message::AnimationFrame(_)
                | Message::FontLoaded(_)
                | Message::ImageLoaded { .. }
                | Message::PreviewFetched { .. }
                | Message::BookmarkSaved { .. }
                | Message::FeedScrolled { .. }
                | Message::FeedResized { .. }
                | Message::Update(_)
        );
        if !background_message {
            if !matches!(&message, Message::Delete(_)) {
                self.pending_delete = None;
            }
            if !matches!(&message, Message::PermanentDeleteFromTrash(_)) {
                self.pending_trash_delete = None;
            }
            if !matches!(&message, Message::EmptyTrash) {
                self.pending_empty_trash = false;
            }
        }

        let task = match message {
            Message::LibraryLoaded(result) => self.handle_library_loaded(result),
            Message::AddForm(message) => self.handle_add_form(message),
            Message::Search(message) => self.handle_search(message),
            Message::Settings(message) => self.handle_settings(message),
            Message::Import(message) => self.handle_import(message),
            Message::ToggleSection(section) => {
                self.toggle_section(section);
                Task::none()
            }
            Message::Update(message) => self.handle_update(message),
            Message::LibrarySwitch(message) => self.handle_library_switch(message),
            Message::LibrarySwitched(result) => self.handle_library_switched(result),
            Message::SelectView(view) => self.handle_select_view(view),
            Message::OpenTrash => self.handle_open_trash(),
            Message::RestoreFromTrash(id) => self.handle_restore_from_trash(id),
            Message::PermanentDeleteFromTrash(id) => self.handle_permanent_delete_from_trash(id),
            Message::EmptyTrash => self.handle_empty_trash(),
            Message::UndoTrash => self.handle_undo_trash(),
            Message::UndoExpired => self.handle_undo_expired(),
            Message::CycleSort => self.handle_cycle_sort(),
            Message::ToggleFavorite(id) => self.handle_toggle_favorite(id),
            Message::DragStart(id) => self.handle_drag_start(id),
            Message::DragOver(id) => self.handle_drag_over(id),
            Message::DragLeave(id) => self.handle_drag_leave(id),
            Message::CursorMoved(position) => self.handle_cursor_moved(position),
            Message::Drop => self.handle_drop(),
            Message::Delete(id) => self.handle_delete(id),
            Message::Open(id) => self.handle_open(id),
            Message::OpenFinished { id, result } => self.handle_open_finished(id, result),
            Message::CardHovered(id) => self.handle_card_hovered(id),
            Message::CardUnhovered(id) => self.handle_card_unhovered(id),
            Message::PreviewFetched {
                id,
                version,
                result,
                manual,
            } => self.handle_preview_fetched(id, version, result, manual),
            Message::ImageLoaded {
                id,
                version,
                result,
                manual,
            } => self.handle_image_loaded(id, version, result, manual),
            Message::RetryImage(id) => self.handle_retry_image(id),
            Message::FeedScrolled {
                offset_y,
                width,
                height,
            } => self.handle_feed_scrolled(offset_y, width, height),
            Message::FeedResized { width, height } => self.handle_feed_resized(width, height),
            Message::BookmarkSaved {
                id,
                version,
                result,
            } => self.handle_bookmark_saved(id, version, result),
            Message::AnimationFrame(now) => {
                self.animation_now = now;
                Task::none()
            }
            Message::Dismiss => self.handle_dismiss(),
            Message::FontLoaded(result) => self.handle_font_loaded(result),
        };
        self.sync_visible();
        let visible_task = self.schedule_visible_images();
        Task::batch([task, visible_task])
    }

    fn handle_dismiss(&mut self) -> Task<Message> {
        if self.dragging.is_some() {
            self.clear_drag();
            return Task::none();
        }
        if let Some(dialog) = &self.import_dialog {
            if dialog.is_running() {
                return Task::none();
            }
            self.import_dialog = None;
            return Task::none();
        }
        if self.library_switch.is_some() {
            self.library_switch = None;
        } else if self.add_form.is_some() {
            self.close_add_modal();
        } else if self.search_open {
            self.search_open = false;
        } else if self.show_settings {
            self.show_settings = false;
        } else {
            self.clear_notice_for_add_form();
            self.pending_delete = None;
            if !self.search.is_empty() {
                self.search.clear();
                self.invalidate_visible();
            }
        }
        Task::none()
    }
}
