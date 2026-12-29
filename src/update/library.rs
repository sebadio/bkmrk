//! Library switching, navigation, and Trash update handling.

use std::path::PathBuf;
use std::time::Instant;

use iced::Task;
use uuid::Uuid;

use crate::core::bookmark::Bookmark;
use crate::core::query::View;
use crate::core::store::Library;
use crate::storage;
use crate::{App, LibrarySwitchAction, Message, Notice};

#[derive(Debug, Clone)]
pub(crate) enum LibrarySwitchMessage {
    OpenExisting,
    MoveHere,
    Cancel,
}

/// Result of a background library switch.
#[derive(Debug, Clone)]
pub(crate) struct SwitchedLibrary {
    pub(crate) paths: storage::Paths,
    pub(crate) settings: storage::Settings,
    pub(crate) library: Library,
    pub(crate) trash: Vec<storage::TrashItem>,
    pub(crate) notes: Vec<String>,
}

impl App {
    pub(crate) fn handle_library_switch(&mut self, message: LibrarySwitchMessage) -> Task<Message> {
        match message {
            LibrarySwitchMessage::OpenExisting => {
                if let Some(target) = self.library_switch.take() {
                    self.switch_library(target, LibrarySwitchAction::OpenExisting)
                } else {
                    Task::none()
                }
            }
            LibrarySwitchMessage::MoveHere => {
                if let Some(target) = self.library_switch.take() {
                    self.switch_library(target, LibrarySwitchAction::MergeHere)
                } else {
                    Task::none()
                }
            }
            LibrarySwitchMessage::Cancel => {
                self.library_switch = None;
                Task::none()
            }
        }
    }

    pub(crate) fn handle_select_view(&mut self, view: View) -> Task<Message> {
        self.clear_drag();
        self.view = view;
        self.trash_open = false;
        self.show_settings = false;
        self.clear_non_sidebar_notice();
        self.clear_hovered_card();
        self.search.clear();
        self.search_open = false;
        self.invalidate_visible();
        Task::none()
    }

    pub(crate) fn handle_open_trash(&mut self) -> Task<Message> {
        self.clear_drag();
        self.trash_open = true;
        self.show_settings = false;
        self.clear_non_sidebar_notice();
        self.clear_hovered_card();
        self.search.clear();
        self.search_open = false;
        self.pending_delete = None;
        self.pending_trash_delete = None;
        self.pending_empty_trash = false;
        self.invalidate_visible();
        Task::none()
    }

    pub(crate) fn handle_restore_from_trash(&mut self, id: Uuid) -> Task<Message> {
        self.pending_trash_delete = None;
        match storage::restore_from_trash(&self.paths.library, id) {
            Ok(Some(bookmark)) => {
                if self
                    .undo_trash
                    .as_ref()
                    .is_some_and(|undo| undo.id == bookmark.id)
                {
                    self.undo_trash = None;
                }
                let restored_id = bookmark.id;
                tracing::info!(bookmark = %restored_id, "bookmark restored from Trash");
                self.upsert_bookmark(bookmark);
                let note = self.refresh_trash();
                self.set_sidebar_notice(note);
                self.queue_bookmark_preview(restored_id)
            }
            Ok(None) => {
                let note = self
                    .refresh_trash()
                    .or_else(|| Some(String::from("That bookmark is no longer in Trash.")));
                self.set_sidebar_notice(note);
                Task::none()
            }
            Err(error) => {
                tracing::warn!(
                    bookmark = %id,
                    error = %error,
                    "couldn't restore bookmark from Trash"
                );
                self.notice = Some(Notice::Sidebar(format!(
                    "Couldn't restore that bookmark: {error}"
                )));
                Task::none()
            }
        }
    }

    pub(crate) fn handle_permanent_delete_from_trash(&mut self, id: Uuid) -> Task<Message> {
        if let Some(item) = self
            .trash
            .iter()
            .find(|item| item.bookmark.id == id && item.bookmark.is_read_only())
        {
            let note = crate::read_only_message(&item.bookmark);
            self.notice = Some(Notice::Sidebar(note));
            return Task::none();
        }
        if self.pending_trash_delete != Some(id) {
            self.pending_trash_delete = Some(id);
            return Task::none();
        }
        self.pending_trash_delete = None;
        match storage::delete_trash_item(&self.paths.library, id) {
            Ok(removed) => {
                if removed {
                    tracing::info!(bookmark = %id, "bookmark permanently deleted");
                }
                self.trash.retain(|item| item.bookmark.id != id);
                if self.undo_trash.as_ref().is_some_and(|undo| undo.id == id) {
                    self.undo_trash = None;
                }
                let note = self.refresh_trash();
                self.set_sidebar_notice(note);
            }
            Err(error) => {
                tracing::warn!(
                    bookmark = %id,
                    error = %error,
                    "couldn't permanently delete bookmark from Trash"
                );
                self.notice = Some(Notice::Sidebar(format!(
                    "Couldn't permanently delete that bookmark: {error}"
                )));
            }
        }
        Task::none()
    }

    pub(crate) fn handle_empty_trash(&mut self) -> Task<Message> {
        if self.trash.is_empty() {
            self.pending_empty_trash = false;
            return Task::none();
        }
        if !self.pending_empty_trash {
            self.pending_empty_trash = true;
            return Task::none();
        }
        self.pending_empty_trash = false;
        match storage::empty_trash(&self.paths.library) {
            Ok(removed) => {
                self.undo_trash = None;
                let trash_note = self.refresh_trash();
                let kept = self.trash.len();
                tracing::info!(removed, kept, "trash emptied");
                if let Some(note) = trash_note {
                    self.notice = Some(Notice::Sidebar(note));
                } else if kept > 0 && removed > 0 {
                    let noun = if kept == 1 { "item" } else { "items" };
                    self.notice = Some(Notice::Sidebar(format!(
                        "Emptied {removed} trashed {}; kept {kept} read-only {noun} for a newer bkmrk version.",
                        if removed == 1 {
                            "bookmark"
                        } else {
                            "bookmarks"
                        }
                    )));
                } else if kept > 0 {
                    let noun = if kept == 1 { "item" } else { "items" };
                    self.notice = Some(Notice::Sidebar(format!(
                        "Kept {kept} read-only trash {noun}; update bkmrk to delete them."
                    )));
                } else {
                    self.set_sidebar_notice(None);
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "couldn't empty Trash");
                self.notice = Some(Notice::Sidebar(format!("Couldn't empty Trash: {error}")));
            }
        }
        Task::none()
    }

    pub(crate) fn handle_undo_trash(&mut self) -> Task<Message> {
        let Some(undo) = self.undo_trash.take() else {
            return Task::none();
        };
        match storage::restore_from_trash(&self.paths.library, undo.id) {
            Ok(Some(bookmark)) => {
                let restored_id = bookmark.id;
                tracing::info!(bookmark = %restored_id, "bookmark restored from Trash");
                self.upsert_bookmark(bookmark);
                let note = self.refresh_trash();
                self.set_sidebar_notice(note);
                self.queue_bookmark_preview(restored_id)
            }
            Ok(None) => {
                let note = self
                    .refresh_trash()
                    .or_else(|| Some(String::from("That bookmark is no longer in Trash.")));
                self.set_sidebar_notice(note);
                Task::none()
            }
            Err(error) => {
                tracing::warn!(
                    bookmark = %undo.id,
                    error = %error,
                    "couldn't undo move to Trash"
                );
                self.notice = Some(Notice::Sidebar(format!(
                    "Couldn't restore that bookmark: {error}"
                )));
                Task::none()
            }
        }
    }

    pub(crate) fn handle_undo_expired(&mut self) -> Task<Message> {
        if self
            .undo_trash
            .as_ref()
            .is_some_and(|undo| Instant::now() >= undo.expires_at)
        {
            self.undo_trash = None;
        }
        Task::none()
    }

    pub(crate) fn queue_library_loads(&mut self) -> Vec<Task<Message>> {
        let mut tasks = Vec::new();
        if !self.settings.auto_previews || !self.network_enabled {
            return tasks;
        }
        let ids: Vec<Uuid> = self
            .library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.id)
            .collect();
        for id in ids {
            if self
                .library
                .find(id)
                .is_some_and(|bookmark| bookmark.needs_preview())
            {
                tasks.push(self.queue_preview(id));
            }
        }
        tasks
    }

    pub(crate) fn queue_bookmark_preview(&mut self, id: Uuid) -> Task<Message> {
        let needs_preview = self
            .library
            .find(id)
            .is_some_and(|bookmark| bookmark.needs_preview());
        if needs_preview {
            self.queue_preview(id)
        } else {
            Task::none()
        }
    }

    pub(crate) fn upsert_bookmark(&mut self, bookmark: Bookmark) {
        let id = bookmark.id;
        let hash = storage::bookmark_hash(&bookmark);
        if let Some(existing) = self
            .library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == id)
        {
            *existing = bookmark;
        } else {
            self.library.bookmarks.push(bookmark);
        }
        self.saved_hashes.insert(id, hash);
        self.invalidate_visible();
    }

    /// Move removable starter bookmarks to Trash, clearing their UI state.
    pub(crate) fn trash_starter_bookmarks(&mut self) -> (usize, Option<String>) {
        let (removed, error_note) = storage::trash_starters(&self.paths.library, &mut self.library);
        for bookmark in &removed {
            self.clear_bookmark_state(bookmark.id);
        }
        let mut note = if removed.is_empty() {
            None
        } else {
            self.refresh_trash()
        };
        if let Some(error) = error_note {
            note = Some(error);
        }
        if !removed.is_empty() {
            tracing::info!(count = removed.len(), "sample bookmarks moved to Trash");
            self.pending_delete = None;
        }
        (removed.len(), note)
    }

    pub(crate) fn refresh_trash(&mut self) -> Option<String> {
        let (trash, note) = storage::load_trash(&self.paths.library);
        self.trash = trash;
        note
    }

    pub(crate) fn clear_bookmark_state(&mut self, id: Uuid) {
        self.saved_hashes.remove(&id);
        self.remove_image_entry(id);
        self.enriching.remove(&id);
        self.preview_failed.remove(&id);
        self.preview_versions.remove(&id);
        self.pending_saves.remove(&id);
        if self.add_form.as_ref().and_then(|form| form.editing) == Some(id) {
            self.close_add_modal();
        }
        if self.hovered_card == Some(id) {
            self.clear_hovered_card();
        }
        if self.pending_delete == Some(id) {
            self.pending_delete = None;
        }
        if self.pending_trash_delete == Some(id) {
            self.pending_trash_delete = None;
        }
    }

    pub(crate) fn switch_library(
        &mut self,
        target: PathBuf,
        action: LibrarySwitchAction,
    ) -> Task<Message> {
        self.library_switch = None;
        if self.library_switching {
            return Task::none();
        }
        self.library_switching = true;
        self.notice = Some(Notice::SettingsSuccess(format!(
            "Switching library to {}…",
            target.display()
        )));
        let paths = self.paths.clone();
        let settings = self.settings.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    perform_library_switch(paths, settings, target, action)
                })
                .await
                .map_err(|error| format!("Couldn't switch libraries: {error}"))?
            },
            Message::LibrarySwitched,
        )
    }

    pub(crate) fn handle_library_switched(
        &mut self,
        result: Result<Box<SwitchedLibrary>, String>,
    ) -> Task<Message> {
        self.library_switching = false;
        let switched = match result {
            Ok(switched) => switched,
            Err(error) => {
                tracing::warn!(error = %error, "couldn't switch libraries");
                self.notice = Some(Notice::SettingsError(error));
                return Task::none();
            }
        };

        tracing::info!(
            library = %switched.paths.library.display(),
            bookmarks = switched.library.bookmarks.len(),
            trash = switched.trash.len(),
            notes = switched.notes.len(),
            "library switched"
        );
        self.paths = switched.paths;
        self.settings = switched.settings;
        crate::style::set_rounded_corners(self.settings.rounded_corners);
        self.library = switched.library;
        self.clear_drag();
        self.trash = switched.trash;
        self.saved_hashes = self
            .library
            .bookmarks
            .iter()
            .map(|bookmark| (bookmark.id, storage::bookmark_hash(bookmark)))
            .collect();

        self.images.clear();
        self.offscreen_image_lru.clear();
        self.enriching.clear();
        self.preview_failed.clear();
        self.image_versions.clear();
        self.preview_versions.clear();
        self.save_versions.clear();
        self.pending_saves.clear();
        self.clear_hovered_card();
        self.pending_delete = None;
        self.pending_trash_delete = None;
        self.pending_empty_trash = false;
        self.undo_trash = None;
        self.search.clear();
        self.search_open = false;
        self.add_form = None;
        if let View::Tag(tag) = &self.view
            && !self
                .library
                .bookmarks
                .iter()
                .any(|bookmark| bookmark.tags.iter().any(|candidate| candidate == tag))
        {
            self.view = View::All;
        }

        let load_notice = (!switched.notes.is_empty()).then(|| switched.notes.join(" "));
        self.notice = Some(match load_notice {
            Some(note) => Notice::Sidebar(note),
            None => {
                Notice::SettingsSuccess(format!("Library is now {}.", self.paths.library.display()))
            }
        });
        let repair = self.repair_loaded_positions();
        self.invalidate_visible();
        Task::batch([repair, Task::batch(self.queue_library_loads())])
    }
}

fn perform_library_switch(
    paths: storage::Paths,
    mut settings: storage::Settings,
    target: PathBuf,
    action: LibrarySwitchAction,
) -> Result<Box<SwitchedLibrary>, String> {
    let result = match action {
        LibrarySwitchAction::OpenExisting => Ok(()),
        LibrarySwitchAction::MoveToEmpty => storage::copy_library_into(&paths.library, &target),
        LibrarySwitchAction::MergeHere => storage::merge_library_into(&paths.library, &target),
    };
    result.map_err(|error| format!("Couldn't switch libraries: {error}"))?;

    let new_paths = paths.with_library(target.clone());
    settings.library_path = Some(target);
    storage::save_settings(&new_paths, &settings)
        .map_err(|error| format!("Couldn't save the new library location: {error}"))?;

    let (library, load_note) = storage::load_or_seed(&new_paths);
    let (trash, trash_note) = storage::load_trash(&new_paths.library);
    let notes = [load_note, trash_note].into_iter().flatten().collect();
    Ok(Box::new(SwitchedLibrary {
        paths: new_paths,
        settings,
        library,
        trash,
        notes,
    }))
}
