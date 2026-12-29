//! Settings view update handling.

use std::path::PathBuf;
use std::time::Instant;

use iced::Task;
use uuid::Uuid;

use crate::core::query::View;
use crate::storage::{ImageFit, LogLevel, SidebarStyle};
use crate::update::ImportMessage;
use crate::widgets::CollapsibleSection;
use crate::{App, ImageSlot, LibrarySwitchAction, Message, Notice, loader, storage, theme};

#[derive(Debug, Clone)]
pub(crate) enum SettingsMessage {
    Toggle,
    Close,
    ToggleSidebar,
    ToggleAutoPreviews(bool),
    SetCornerRadius(u8),
    SetImageFit(ImageFit),
    SetSidebarStyle(SidebarStyle),
    SetLogLevel(LogLevel),
    OpenLogsFolder,
    LogsFolderOpened(Result<(), String>),
    ToggleHideRestricted(bool),
    ToggleUpdateChecks(bool),
    CheckForUpdates,
    InstallUpdate,
    RestartToApply,
    SetTheme(usize),
    ToggleSection(CollapsibleSection),
    PickLibraryFolder,
    LibraryFolderPicked(Option<PathBuf>),
    OpenLibraryFolder,
    LibraryFolderOpened(Result<(), String>),
    ExportLibrary,
    ExportDestinationPicked(Option<PathBuf>),
    ExportFinished {
        path: PathBuf,
        result: Result<storage::ExportSummary, String>,
    },
    ImportBookmarks,
    ImportArchive,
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
                let now = Instant::now();
                self.animation_now = now;
                self.sidebar_animation
                    .go_mut(if self.sidebar_collapsed { 0.0 } else { 1.0 }, now);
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
            SettingsMessage::SetCornerRadius(radius) => {
                let radius = radius.min(crate::tokens::MAX_CORNER_RADIUS);
                if self.settings.corner_radius != radius {
                    self.settings.corner_radius = radius;
                    crate::style::set_corner_radius(radius);
                    self.persist_settings();
                }
                Task::none()
            }
            SettingsMessage::SetImageFit(fit) => {
                if self.settings.image_fit != fit {
                    self.settings.image_fit = fit;
                    self.persist_settings();
                    self.invalidate_visible();
                }
                Task::none()
            }
            SettingsMessage::SetSidebarStyle(style) => {
                if self.settings.sidebar_style != style {
                    self.settings.sidebar_style = style;
                    self.persist_settings();
                }
                Task::none()
            }
            SettingsMessage::SetLogLevel(level) => {
                if self.settings.log_level != level {
                    self.settings.log_level = level;
                    crate::apply_log_level(level);
                    self.persist_settings();
                }
                Task::none()
            }
            SettingsMessage::OpenLogsFolder => {
                self.clear_settings_notice();
                let cache_dir = self.paths.cache_dir.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || open::that(&cache_dir))
                            .await
                            .map_err(|error| error.to_string())?
                            .map_err(|error| error.to_string())
                    },
                    SettingsMessage::LogsFolderOpened,
                )
                .map(Message::Settings)
            }
            SettingsMessage::LogsFolderOpened(result) => {
                if let Err(error) = result {
                    tracing::warn!(error = %error, "couldn't open logs folder");
                    self.notice = Some(Notice::SettingsError(format!(
                        "Couldn't open the logs folder: {error}"
                    )));
                }
                Task::none()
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
            SettingsMessage::ToggleSection(section) => {
                self.toggle_section(section);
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
            SettingsMessage::PickLibraryFolder => {
                if self.importing || self.import_dialog.is_some() {
                    return Task::none();
                }
                Task::perform(
                    loader::pick_library_folder(),
                    SettingsMessage::LibraryFolderPicked,
                )
                .map(Message::Settings)
            }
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
            SettingsMessage::ExportLibrary => {
                if self.exporting
                    || self.importing
                    || self.library_switching
                    || self.import_dialog.is_some()
                {
                    return Task::none();
                }
                self.exporting = true;
                Task::perform(
                    loader::pick_export_destination(),
                    SettingsMessage::ExportDestinationPicked,
                )
                .map(Message::Settings)
            }
            SettingsMessage::ExportDestinationPicked(Some(path)) => {
                let target = if path.extension().is_none() {
                    path.with_extension("zip")
                } else {
                    path
                };
                self.clear_settings_notice();
                let library = self.paths.library.clone();
                let export_path = target.clone();
                Task::perform(
                    async move {
                        let result = tokio::task::spawn_blocking(move || {
                            storage::export_library(&library, &export_path)
                        })
                        .await
                        .map_err(|error| format!("export task failed: {error}"))?
                        .map_err(|error| error.to_string());
                        Ok::<_, String>((target, result))
                    },
                    |result| match result {
                        Ok((path, result)) => SettingsMessage::ExportFinished { path, result },
                        Err(error) => SettingsMessage::ExportFinished {
                            path: PathBuf::new(),
                            result: Err(error),
                        },
                    },
                )
                .map(Message::Settings)
            }
            SettingsMessage::ExportDestinationPicked(None) => {
                self.exporting = false;
                Task::none()
            }
            SettingsMessage::ExportFinished { path, result } => {
                self.exporting = false;
                match result {
                    Ok(summary) => {
                        tracing::info!(
                            bookmarks = summary.bookmarks,
                            media = summary.media,
                            destination = %path.display(),
                            "library exported"
                        );
                        self.notice = Some(Notice::SettingsSuccess(format!(
                            "Exported {} {} and {} {} to {}.",
                            summary.bookmarks,
                            if summary.bookmarks == 1 {
                                "bookmark"
                            } else {
                                "bookmarks"
                            },
                            summary.media,
                            if summary.media == 1 {
                                "image"
                            } else {
                                "images"
                            },
                            path.display()
                        )));
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "couldn't export library");
                        self.notice = Some(Notice::SettingsError(format!(
                            "Couldn't export the library: {error}"
                        )));
                    }
                }
                Task::none()
            }
            SettingsMessage::ImportBookmarks => self.handle_import(ImportMessage::Open),
            SettingsMessage::ImportArchive => self.handle_import(ImportMessage::OpenArchive),
            SettingsMessage::RemoveStarterBookmarks => self.handle_remove_starter_bookmarks(),
        }
    }

    fn handle_remove_starter_bookmarks(&mut self) -> Task<Message> {
        if self.library.starter_count() == 0 {
            self.notice = Some(Notice::SettingsSuccess(String::from(
                "No sample bookmarks left.",
            )));
            return Task::none();
        }

        let (removed, sidebar_note) = self.trash_starter_bookmarks();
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
            self.remove_image_entry(id);
        }
    }

    pub(crate) fn persist_settings(&mut self) {
        if let Err(error) = storage::save_settings(&self.paths, &self.settings) {
            tracing::warn!(error = %error, "couldn't save settings");
            self.notice = Some(Notice::Sidebar(format!("Couldn't save settings: {error}")));
        }
    }
}
