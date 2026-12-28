//! Settings view update handling.

use std::path::PathBuf;

use iced::Task;
use uuid::Uuid;

use crate::core::bookmark::Bookmark;
use crate::core::query::View;
use crate::{App, ImageSlot, LibrarySwitchAction, Message, Notice, loader, storage, theme};

#[derive(Debug, Clone)]
pub(crate) enum SettingsMessage {
    Toggle,
    Close,
    ToggleSidebar,
    ToggleAutoPreviews(bool),
    ToggleHideRestricted(bool),
    ToggleUpdateChecks(bool),
    CheckForUpdates,
    InstallUpdate,
    RestartToApply,
    SetTheme(usize),
    PickLibraryFolder,
    LibraryFolderPicked(Option<PathBuf>),
    OpenLibraryFolder,
    LibraryFolderOpened(Result<(), String>),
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
            SettingsMessage::ToggleAutoPreviews(enabled) => {
                if self.settings.auto_previews == enabled {
                    return Task::none();
                }
                self.settings.auto_previews = enabled;
                self.persist_settings();
                if enabled {
                    self.images
                        .retain(|_, slot| !matches!(slot, ImageSlot::Deferred));
                    Task::batch(self.queue_library_loads())
                } else {
                    self.pause_automatic_previews();
                    Task::none()
                }
            }
            SettingsMessage::ToggleHideRestricted(enabled) => {
                if self.settings.hide_restricted_in_all == enabled {
                    return Task::none();
                }
                self.settings.hide_restricted_in_all = enabled;
                self.clear_drag();
                self.persist_settings();
                self.invalidate_visible();
                Task::none()
            }
            SettingsMessage::ToggleUpdateChecks(enabled) => self.set_update_checks_enabled(enabled),
            SettingsMessage::CheckForUpdates => self.start_update_check(),
            SettingsMessage::InstallUpdate => self.install_available_update(),
            SettingsMessage::RestartToApply => self.restart_to_apply(),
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
            SettingsMessage::OpenLibraryFolder => {
                self.clear_settings_notice();
                let library = self.paths.library.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || open::that(&library))
                            .await
                            .map_err(|error| error.to_string())?
                            .map_err(|error| error.to_string())
                    },
                    SettingsMessage::LibraryFolderOpened,
                )
                .map(Message::Settings)
            }
            SettingsMessage::LibraryFolderOpened(result) => {
                if let Err(error) = result {
                    tracing::warn!(error = %error, "couldn't open library folder");
                    self.notice = Some(Notice::SettingsError(format!(
                        "Couldn't open the library folder: {error}"
                    )));
                }
                Task::none()
            }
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

    /// Stop background preview work when automatic previews are turned off.
    /// Local images and existing cache files continue to load normally.
    fn pause_automatic_previews(&mut self) {
        let manual_preview_id = self
            .add_form
            .as_ref()
            .filter(|form| form.refreshing_preview)
            .and_then(|form| form.editing);
        let pending_previews: Vec<Uuid> = self
            .preview_versions
            .keys()
            .copied()
            .chain(self.enriching.iter().copied())
            .collect();
        for id in pending_previews {
            if Some(id) == manual_preview_id {
                continue;
            }
            self.preview_versions.remove(&id);
            self.enriching.remove(&id);
        }

        let pending_images: Vec<Uuid> = self
            .images
            .iter()
            .filter(|(_, slot)| matches!(slot, ImageSlot::Loading))
            .filter_map(|(id, _)| {
                if Some(*id) == manual_preview_id {
                    return None;
                }
                let bookmark = self.library.find(*id)?;
                let cached = bookmark.preview_hash.as_deref().is_some_and(|hash| {
                    storage::resolve_cache_file(&self.paths.cache_dir, hash)
                        .is_some_and(|path| path.exists())
                });
                (bookmark.local_image.is_none() && !cached).then_some(*id)
            })
            .collect();
        for id in pending_images {
            self.image_versions.remove(&id);
            self.images.remove(&id);
        }
    }

    pub(crate) fn persist_settings(&mut self) {
        if let Err(error) = storage::save_settings(&self.paths, &self.settings) {
            tracing::warn!(error = %error, "couldn't save settings");
            self.notice = Some(Notice::Sidebar(format!("Couldn't save settings: {error}")));
        }
    }
}
