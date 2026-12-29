//! Non-blocking startup loading.

use std::time::Instant;

use iced::Task;

use crate::core::store::Library;
use crate::storage::{self, Paths, Settings, TrashItem};
use crate::{App, Message, Notice, loader, theme};

/// Everything the background startup task brings back to the UI thread.
#[derive(Debug, Clone)]
pub(crate) struct StartupData {
    pub(crate) paths: Paths,
    pub(crate) settings: Settings,
    pub(crate) library: Library,
    pub(crate) trash: Vec<TrashItem>,
    pub(crate) network_enabled: bool,
    pub(crate) notes: Vec<String>,
    pub(crate) startup_ms: u64,
}

/// Load settings, the library, Trash, cleanup, and network status off the UI
/// thread. The seed-vs-empty decision happens inside the library loader.
pub(crate) async fn load_startup(paths: Paths) -> Result<StartupData, String> {
    tokio::task::spawn_blocking(move || load_startup_blocking(paths))
        .await
        .map_err(|error| format!("Couldn't finish loading the library: {error}"))
}

fn load_startup_blocking(mut paths: Paths) -> StartupData {
    let started = Instant::now();
    let mut notes = Vec::new();
    let (settings, settings_note) = storage::load_settings_with_note(&paths);
    if let Some(note) = settings_note {
        notes.push(note);
    }
    if let Some(library_path) = &settings.library_path {
        paths = paths.with_library(library_path.clone());
    }
    let (library, load_note) = storage::load_or_seed(&paths);
    if let Some(note) = load_note {
        notes.push(note);
    }
    let (trash, trash_note) = storage::load_trash(&paths.library);
    if let Some(note) = trash_note {
        notes.push(note);
    }
    if let Some(note) = storage::run_startup_cleanup_with_policy(
        &paths,
        &library,
        &trash,
        storage::CleanupPolicy::from_settings(&settings),
    ) {
        notes.push(note);
    }
    let network_enabled = match loader::network_status() {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(error = %error, "HTTP client unavailable; enrichment disabled");
            notes.push(format!("Network previews are disabled: {error}"));
            false
        }
    };

    let startup_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    StartupData {
        paths,
        settings,
        library,
        trash,
        network_enabled,
        notes,
        startup_ms,
    }
}

impl App {
    pub(crate) fn handle_library_loaded(
        &mut self,
        result: Result<StartupData, String>,
    ) -> Task<Message> {
        self.loading = false;
        self.clear_drag();
        match result {
            Ok(data) => {
                tracing::info!(
                    pid = std::process::id(),
                    config = %data.paths.config_dir.display(),
                    cache = %data.paths.cache_dir.display(),
                    library = %data.paths.library.display(),
                    bookmarks = data.library.bookmarks.len(),
                    trash = data.trash.len(),
                    network_enabled = data.network_enabled,
                    notes = data.notes.len(),
                    startup_ms = data.startup_ms,
                    "bkmrk opened"
                );
                self.paths = data.paths;
                self.settings = data.settings;
                self.library = data.library;
                self.trash = data.trash;
                self.network_enabled = data.network_enabled;
                self.saved_hashes = self
                    .library
                    .bookmarks
                    .iter()
                    .map(|bookmark| (bookmark.id, storage::bookmark_hash(bookmark)))
                    .collect();
                self.theme_index =
                    theme::resolve_index(self.settings.theme_id, &self.settings.theme);
                self.sidebar_collapsed = self.settings.sidebar_collapsed;
                self.sidebar_animation = crate::sidebar_animation(self.sidebar_collapsed);
                self.animation_now = iced::time::Instant::now();
                crate::style::set_rounded_corners(self.settings.rounded_corners);
                self.notice =
                    (!data.notes.is_empty()).then(|| Notice::Sidebar(data.notes.join(" ")));
                let repair = self.repair_loaded_positions();
                self.invalidate_visible();
                let update_check = self.maybe_start_update_check();
                Task::batch([
                    repair,
                    Task::batch(self.queue_library_loads()),
                    update_check,
                ])
            }
            Err(error) => {
                tracing::warn!(error = %error, "startup library load failed");
                tracing::info!(pid = std::process::id(), "bkmrk opened with startup errors");
                self.notice = Some(Notice::Sidebar(error));
                self.invalidate_visible();
                Task::none()
            }
        }
    }
}
