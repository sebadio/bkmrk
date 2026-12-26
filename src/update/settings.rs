//! Settings view update handling.

use std::path::PathBuf;

use iced::Task;

use crate::core::bookmark::Bookmark;
use crate::core::query::View;
use crate::{App, LibrarySwitchAction, Message, Notice, loader, storage, theme};

#[derive(Debug, Clone)]
pub(crate) enum SettingsMessage {
    Toggle,
    Close,
    ToggleSidebar,
    SetTheme(usize),
    PickLibraryFolder,
    LibraryFolderPicked(Option<PathBuf>),
    RemoveStarterBookmarks,
}

impl App {
    pub(crate) fn handle_settings(&mut self, message: SettingsMessage) -> Task<Message> {
        match message {
            SettingsMessage::Toggle => {
                self.show_settings = !self.show_settings;
                self.search_open = false;
                self.clear_settings_notice();
                self.library_switch = None;
                self.pending_delete = None;
                Task::none()
            }
            SettingsMessage::Close => {
                self.show_settings = false;
                Task::none()
            }
            SettingsMessage::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                self.settings.sidebar_collapsed = self.sidebar_collapsed;
                self.persist_settings();
                Task::none()
            }
            SettingsMessage::SetTheme(index) => {
                if index < self.themes.len() {
                    self.theme_index = index;
                    let id = theme::ThemeId::from_index(index).unwrap_or_default();
                    self.settings.theme_id = Some(id);
                    self.settings.theme = theme::name(&self.themes[index]);
                    self.persist_settings();
                }
                Task::none()
            }
            SettingsMessage::PickLibraryFolder => Task::perform(
                loader::pick_library_folder(),
                SettingsMessage::LibraryFolderPicked,
            )
            .map(Message::Settings),
            SettingsMessage::LibraryFolderPicked(Some(target)) => {
                if self.library_switching {
                    return Task::none();
                }
                self.clear_settings_notice();
                if let Err(error) = storage::validate_library_target(&self.paths.library, &target) {
                    self.notice = Some(Notice::SettingsError(error));
                    return Task::none();
                }
                match storage::target_has_library(&target) {
                    Ok(true) => {
                        self.library_switch = Some(target);
                        Task::none()
                    }
                    Ok(false) => self.switch_library(target, LibrarySwitchAction::MoveToEmpty),
                    Err(error) => {
                        tracing::warn!(error = %error, "couldn't inspect library target");
                        self.notice = Some(Notice::SettingsError(format!(
                            "Couldn't inspect that folder: {error}"
                        )));
                        Task::none()
                    }
                }
            }
            SettingsMessage::LibraryFolderPicked(None) => Task::none(),
            SettingsMessage::RemoveStarterBookmarks => self.handle_remove_starter_bookmarks(),
        }
    }

    fn handle_remove_starter_bookmarks(&mut self) -> Task<Message> {
        let starters: Vec<Bookmark> = self
            .library
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.starter && !bookmark.is_read_only())
            .cloned()
            .collect();
        if starters.is_empty() {
            self.notice = Some(Notice::SettingsSuccess(String::from(
                "No sample bookmarks left.",
            )));
            return Task::none();
        }

        let mut removed = 0;
        let mut delete_error = None;
        for bookmark in starters {
            match storage::move_to_trash(&self.paths.library, bookmark.id) {
                Ok(()) => {
                    self.library.remove(bookmark.id);
                    self.clear_bookmark_state(bookmark.id);
                    removed += 1;
                }
                Err(error) => {
                    tracing::warn!(
                        bookmark = %bookmark.id,
                        error = %error,
                        "couldn't move sample bookmark to Trash"
                    );
                    delete_error = Some(error);
                }
            }
        }
        let mut sidebar_note = None;
        if removed > 0 {
            sidebar_note = self.refresh_trash();
        }
        self.pending_delete = None;
        if let Some(error) = delete_error {
            sidebar_note = Some(format!("Couldn't move a sample bookmark to Trash: {error}"));
        }
        let stale_tag = match &self.view {
            View::Tag(tag) => !self
                .library
                .bookmarks
                .iter()
                .any(|bookmark| bookmark.tags.iter().any(|candidate| candidate == tag)),
            _ => false,
        };
        if stale_tag {
            self.view = View::All;
        }
        self.invalidate_visible();
        if let Some(note) = sidebar_note {
            self.notice = Some(Notice::Sidebar(note));
        } else if removed == 0 {
            self.notice = Some(Notice::SettingsSuccess(String::from(
                "No sample bookmarks could be moved to Trash.",
            )));
        } else {
            let noun = if removed == 1 {
                "bookmark"
            } else {
                "bookmarks"
            };
            self.notice = Some(Notice::SettingsSuccess(format!(
                "Moved {removed} sample {noun} to Trash. Restore them from Trash or empty Trash to delete them permanently."
            )));
        }
        Task::none()
    }

    pub(crate) fn persist_settings(&mut self) {
        if let Err(error) = storage::save_settings(&self.paths, &self.settings) {
            tracing::warn!(error = %error, "couldn't save settings");
            self.notice = Some(Notice::Sidebar(format!("Couldn't save settings: {error}")));
        }
    }
}
