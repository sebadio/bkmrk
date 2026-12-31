//! On-disk layout for the sync-friendly bookmark library.
//!
//! Bookmark records live in `<library>/items/<uuid>.json`, removed bookmarks in
//! `<library>/trash/<uuid>.json`, local images in
//! `<library>/media/<sha256>.<ext>`, remote preview images in the cache folder,
//! and preferences / device state in the config folder.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION};
use crate::core::sample;
use crate::core::store::{Library, merge_conflict};
use crate::theme::{self, ThemeId};
use crate::tokens;

const SEED_ART: [(&str, &[u8]); 4] = [
    (
        "kyoto-dusk.png",
        include_bytes!("../assets/seed/kyoto-dusk.png"),
    ),
    (
        "tidal-garden.png",
        include_bytes!("../assets/seed/tidal-garden.png"),
    ),
    (
        "one-piece-cover.png",
        include_bytes!("../assets/seed/one-piece-cover.png"),
    ),
    (
        "tower-of-god-cover.png",
        include_bytes!("../assets/seed/tower-of-god-cover.png"),
    ),
];

/// How long unreferenced media waits before cleanup, to let Syncthing settle.
pub const MEDIA_GRACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Maximum size of a local image accepted from disk.
pub const MAX_LOCAL_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum size of a bkmrk export zip accepted for import.
const MAX_IMPORT_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum number of zip entries accepted in an export archive.
const MAX_IMPORT_ARCHIVE_ENTRIES: usize = 100_000;
/// Maximum combined uncompressed size of entries in an export archive.
const MAX_IMPORT_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 1024 * 1024 * 1024;
/// Maximum size of the `bkmrk.json` archive header.
const MAX_ARCHIVE_HEADER_BYTES: u64 = 64 * 1024;
/// Maximum size of one serialized bookmark record in an export archive.
const MAX_ARCHIVE_ITEM_BYTES: u64 = 4 * 1024 * 1024;

/// Prefix used by rolling diagnostic log files in the cache folder.
pub const LOG_FILE_PREFIX: &str = "bkmrk.log";

/// A bookmark waiting in `trash/` for restore or permanent deletion.
#[derive(Debug, Clone)]
pub struct TrashItem {
    /// The unchanged bookmark record recovered from the trash file.
    pub bookmark: Bookmark,
    /// File modification time used for trash ordering (newest first).
    pub trashed_at: SystemTime,
}

/// Locations used by the app: non-synced config and cache plus the library.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Configuration folder (not synced).
    pub config_dir: PathBuf,
    /// Image cache folder (not synced).
    pub cache_dir: PathBuf,
    /// Active library folder (the unit synced with Syncthing).
    pub library: PathBuf,
    /// Saved preferences file.
    pub settings: PathBuf,
    /// Device state file.
    pub state: PathBuf,
}

impl Paths {
    /// Build a path set from explicit roots.
    pub fn new(config_dir: PathBuf, cache_dir: PathBuf, library: PathBuf) -> Self {
        let settings = config_dir.join("settings.json");
        let state = config_dir.join("state.json");
        Self {
            config_dir,
            cache_dir,
            library,
            settings,
            state,
        }
    }

    /// Return a copy of these paths pointed at another library folder.
    pub fn with_library(&self, library: PathBuf) -> Self {
        Self::new(self.config_dir.clone(), self.cache_dir.clone(), library)
    }

    /// Backup copy of the settings file.
    pub fn settings_backup(&self) -> PathBuf {
        self.settings.with_extension("json.bak")
    }

    /// Lock file preventing two live instances from sharing this config folder.
    pub fn lock_file(&self) -> PathBuf {
        self.config_dir.join("bkmrk.lock")
    }
}

/// How the navigation sidebar sits in the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarStyle {
    /// Flush against the window edges, matching the original layout.
    #[default]
    Attached,
    /// Inset as a raised panel with all borders visible and a shadow.
    Detached,
}

/// Minimum severity written to the daily log file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    /// Levels shown in Settings, ordered from quietest to most verbose.
    pub const ALL: &[Self] = &[
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];

    /// Human-readable name for the settings control.
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warn => "Warn",
            Self::Info => "Info",
            Self::Debug => "Debug",
            Self::Trace => "Trace",
        }
    }

    /// Tracing filter corresponding to this severity threshold.
    pub fn level_filter(self) -> tracing::level_filters::LevelFilter {
        match self {
            Self::Error => tracing::level_filters::LevelFilter::ERROR,
            Self::Warn => tracing::level_filters::LevelFilter::WARN,
            Self::Info => tracing::level_filters::LevelFilter::INFO,
            Self::Debug => tracing::level_filters::LevelFilter::DEBUG,
            Self::Trace => tracing::level_filters::LevelFilter::TRACE,
        }
    }
}

/// How card preview images fit inside their media frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    /// Fill the media frame and crop overflow.
    #[default]
    Cover,
    /// Show the full image inside the media frame.
    Contain,
}

impl ImageFit {
    /// Choices shown in Settings.
    pub const ALL: &[Self] = &[Self::Cover, Self::Contain];

    /// Human-readable name for the settings control.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cover => "Cover",
            Self::Contain => "Contain",
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CornerRadiusValue {
    Radius(u8),
    LegacyRounded(bool),
}

fn deserialize_corner_radius<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<CornerRadiusValue>::deserialize(deserializer)?;
    Ok(match value {
        Some(CornerRadiusValue::Radius(radius)) => radius.min(tokens::MAX_CORNER_RADIUS),
        Some(CornerRadiusValue::LegacyRounded(true)) => tokens::DEFAULT_CORNER_RADIUS,
        Some(CornerRadiusValue::LegacyRounded(false)) => 0,
        None => tokens::DEFAULT_CORNER_RADIUS,
    })
}

/// User preferences that are not part of the bookmark collection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Stable identifier of the selected theme.
    pub theme_id: Option<ThemeId>,
    /// Display name of the selected theme, kept for older versions and as a
    /// fallback for settings files written before stable ids existed.
    pub theme: String,
    /// Whether the sidebar is collapsed to an icon rail.
    pub sidebar_collapsed: bool,
    /// Whether the sidebar is attached to the window edges or detached as a
    /// raised, fully bordered panel.
    #[serde(default)]
    pub sidebar_style: SidebarStyle,
    /// User-selected library folder; `None` means the default data folder.
    pub library_path: Option<PathBuf>,
    /// Whether metadata and remote preview images are fetched automatically.
    #[serde(default = "default_auto_previews")]
    pub auto_previews: bool,
    /// Whether bookmarks tagged `+18` or `18+` are hidden in All bookmarks.
    #[serde(default)]
    pub hide_restricted_in_all: bool,
    /// Selected corner radius from 0 (square) to `tokens::MAX_CORNER_RADIUS`.
    #[serde(
        default = "default_corner_radius",
        alias = "rounded_corners",
        deserialize_with = "deserialize_corner_radius"
    )]
    pub corner_radius: u8,
    /// How card preview images fit inside their media frames.
    #[serde(default)]
    pub image_fit: ImageFit,
    /// Whether bkmrk checks GitHub for app updates.
    #[serde(default = "default_check_for_updates")]
    pub check_for_updates: bool,
    /// Minimum severity written to the daily log file.
    #[serde(default)]
    pub log_level: LogLevel,
    /// Optional total-size cap for the remote preview cache. `None` keeps the
    /// strict remove-unreferenced policy; `Some` retains unreferenced entries
    /// and trims the least-recently-used files once the cap is exceeded.
    #[serde(default)]
    pub cache_max_bytes: Option<u64>,
    /// Optional total-size cap for local media. Referenced files and files
    /// inside the sync grace period are never removed to satisfy this cap.
    #[serde(default)]
    pub media_max_bytes: Option<u64>,
}

fn default_auto_previews() -> bool {
    true
}

fn default_corner_radius() -> u8 {
    tokens::DEFAULT_CORNER_RADIUS
}

fn default_check_for_updates() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_id: None,
            theme: String::from(theme::DEFAULT_NAME),
            sidebar_collapsed: false,
            sidebar_style: SidebarStyle::Attached,
            library_path: None,
            auto_previews: true,
            hide_restricted_in_all: false,
            corner_radius: tokens::DEFAULT_CORNER_RADIUS,
            image_fit: ImageFit::Cover,
            check_for_updates: true,
            log_level: LogLevel::Info,
            cache_max_bytes: None,
            media_max_bytes: None,
        }
    }
}

/// Policy knobs used by startup cleanup. All limits are optional.
#[derive(Debug, Clone, Copy, Default)]
pub struct CleanupPolicy {
    /// Maximum total cache size, applied with LRU eviction of unreferenced files.
    pub cache_max_bytes: Option<u64>,
    /// Maximum total media size, applied only to unreferenced files past grace.
    pub media_max_bytes: Option<u64>,
}

impl CleanupPolicy {
    /// Derive the cleanup policy from saved settings.
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            cache_max_bytes: settings.cache_max_bytes,
            media_max_bytes: settings.media_max_bytes,
        }
    }
}

/// Per-device state kept in the config folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Stable identifier for this device's state file.
    pub device_id: String,
    /// RFC 3339 time of the last cache cleanup.
    pub last_cache_cleanup: Option<String>,
    /// RFC 3339 time of the last media cleanup.
    pub last_media_cleanup: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            device_id: Uuid::new_v4().to_string(),
            last_cache_cleanup: None,
            last_media_cleanup: None,
        }
    }
}

/// Resolve the config, cache, and default library folders using `dirs`.
pub fn default_paths() -> Paths {
    let fallback = PathBuf::from(".bkmrk");
    let config_dir = dirs::config_dir()
        .unwrap_or_else(|| fallback.join("config"))
        .join("bkmrk");
    let cache_dir = dirs::cache_dir()
        .unwrap_or_else(|| fallback.join("cache"))
        .join("bkmrk");
    let library = dirs::data_dir()
        .unwrap_or_else(|| fallback.join("data"))
        .join("bkmrk");
    Paths::new(config_dir, cache_dir, library)
}

fn read_settings_file(path: &Path) -> io::Result<Option<Settings>> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    serde_json::from_str(&contents)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
}

/// Read saved preferences. A missing file means defaults; an unreadable primary
/// file falls back to `settings.json.bak` when available.
#[allow(dead_code)]
pub fn load_settings(paths: &Paths) -> io::Result<Settings> {
    match read_settings_file(&paths.settings) {
        Ok(Some(settings)) => Ok(settings),
        Ok(None) => Ok(Settings::default()),
        Err(primary_error) => {
            tracing::warn!(
                path = %paths.settings.display(),
                error = %primary_error,
                "couldn't read settings; trying backup"
            );
            match read_settings_file(&paths.settings_backup()) {
                Ok(Some(settings)) => Ok(settings),
                _ => Err(primary_error),
            }
        }
    }
}

/// Read only the saved log-level preference, falling back to the default if
/// settings are missing or unreadable. Used before logging is initialized.
pub fn load_log_level(paths: &Paths) -> LogLevel {
    read_settings_file(&paths.settings)
        .ok()
        .flatten()
        .or_else(|| read_settings_file(&paths.settings_backup()).ok().flatten())
        .map(|settings| settings.log_level)
        .unwrap_or_default()
}

/// Load preferences with a user-facing note explaining any backup or default fallback.
pub fn load_settings_with_note(paths: &Paths) -> (Settings, Option<String>) {
    match read_settings_file(&paths.settings) {
        Ok(Some(settings)) => (settings, None),
        Ok(None) => (Settings::default(), None),
        Err(primary_error) => {
            tracing::warn!(
                path = %paths.settings.display(),
                error = %primary_error,
                "couldn't read settings; trying backup"
            );
            match read_settings_file(&paths.settings_backup()) {
                Ok(Some(settings)) => {
                    let note = format!(
                        "Couldn't read settings.json ({primary_error}); restored settings from settings.json.bak."
                    );
                    tracing::warn!(note = %note, "restored settings from backup");
                    (settings, Some(note))
                }
                Ok(None) => {
                    let note =
                        format!("Couldn't read settings.json ({primary_error}); using defaults.");
                    tracing::warn!(note = %note, "settings unreadable; using defaults");
                    (Settings::default(), Some(note))
                }
                Err(backup_error) => {
                    let note = format!(
                        "Couldn't read settings.json ({primary_error}) or settings.json.bak ({backup_error}); using defaults."
                    );
                    tracing::warn!(note = %note, "settings and backup unreadable; using defaults");
                    (Settings::default(), Some(note))
                }
            }
        }
    }
}

/// Write saved preferences atomically, keeping the previous valid file as a backup.
pub fn save_settings(paths: &Paths, settings: &Settings) -> io::Result<()> {
    let json =
        serde_json::to_vec_pretty(settings).map_err(|error| io::Error::other(error.to_string()))?;
    let backup = paths.settings_backup();
    match fs::read_to_string(&paths.settings) {
        Ok(contents) => {
            if serde_json::from_str::<Settings>(&contents).is_ok() {
                atomic_write(&backup, contents.as_bytes())?;
            } else {
                tracing::warn!(
                    path = %paths.settings.display(),
                    "existing settings are unreadable; leaving the previous backup untouched"
                );
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    atomic_write(&paths.settings, &json)
}

/// Load device state, creating and saving a fresh state on first launch.
pub fn load_or_create_state(paths: &Paths) -> io::Result<State> {
    if !paths.state.exists() {
        let state = State::default();
        save_state(paths, &state)?;
        return Ok(state);
    }
    let contents = fs::read_to_string(&paths.state)?;
    serde_json::from_str(&contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
}

fn save_state(paths: &Paths, state: &State) -> io::Result<()> {
    let json =
        serde_json::to_vec_pretty(state).map_err(|error| io::Error::other(error.to_string()))?;
    atomic_write(&paths.state, &json)
}

/// Load only bookmarks already present in a library folder, creating the
/// standard folders but never planting the starter shelf. Used by headless CLI
/// commands so a first `bkmrk add` does not add sample bookmarks unexpectedly.
pub fn load_existing(paths: &Paths) -> (Library, Option<String>) {
    let mut notes = Vec::new();
    if let Err(error) = fs::create_dir_all(paths.library.join("items")) {
        notes.push(format!("Couldn't create the library folder: {error}"));
    }
    if let Err(error) = fs::create_dir_all(paths.library.join("media")) {
        notes.push(format!("Couldn't create the media folder: {error}"));
    }
    if let Err(error) = fs::create_dir_all(paths.library.join("trash")) {
        notes.push(format!("Couldn't create the trash folder: {error}"));
    }

    let (bookmarks, load_notes) = load_items(&paths.library);
    notes.extend(load_notes);
    let mut library = Library::new();
    library.bookmarks = bookmarks;
    let note = (!notes.is_empty()).then(|| notes.join(" "));
    (library, note)
}

/// Load the library, resolving Syncthing conflicts and seeding only a brand-new
/// library. Returns a user-facing note when something could not be read.
pub fn load_or_seed(paths: &Paths) -> (Library, Option<String>) {
    let items_dir = paths.library.join("items");
    let brand_new = !items_dir.exists();
    let mut notes = Vec::new();

    if let Err(error) = fs::create_dir_all(&items_dir) {
        notes.push(format!("Couldn't create the library folder: {error}"));
        return (Library::new(), Some(notes.join(" ")));
    }
    if let Err(error) = fs::create_dir_all(paths.library.join("media")) {
        notes.push(format!("Couldn't create the media folder: {error}"));
    }
    if let Err(error) = fs::create_dir_all(paths.library.join("trash")) {
        notes.push(format!("Couldn't create the trash folder: {error}"));
    }

    if brand_new {
        match plant_starter(&paths.library) {
            Ok(library) => {
                if !notes.is_empty() {
                    return (library, Some(notes.join(" ")));
                }
                return (library, None);
            }
            Err(error) => {
                let library = sample::starter(|name| {
                    SEED_ART
                        .iter()
                        .find(|(seed_name, _)| *seed_name == name)
                        .map(|(_, bytes)| seed_media_path(bytes))
                        .unwrap_or_else(|| format!("media/{name}"))
                });
                notes.push(format!("Could not save the starter shelf: {error}"));
                return (library, Some(notes.join(" ")));
            }
        }
    }

    let (bookmarks, load_notes) = load_items(&paths.library);
    notes.extend(load_notes);
    let mut library = Library::new();
    library.bookmarks = bookmarks;
    if library.bookmarks.iter().any(|bookmark| !bookmark.starter) {
        let (_, error) = trash_starters(&paths.library, &mut library);
        if let Some(error) = error {
            notes.push(error);
        }
    }
    let note = (!notes.is_empty()).then(|| notes.join(" "));
    (library, note)
}

/// Save one bookmark atomically to `items/<uuid>.json`.
pub fn save_bookmark(library_root: &Path, bookmark: &Bookmark) -> io::Result<()> {
    save_record_in_dir(&library_root.join("items"), bookmark)
}

/// Save a freshly imported batch of bookmarks. All files are staged first and
/// rolled back if any write or rename fails, so a failed import does not leave
/// new records behind.
pub fn save_imported_bookmarks(library_root: &Path, bookmarks: &[Bookmark]) -> io::Result<()> {
    if bookmarks.is_empty() {
        return Ok(());
    }
    let items_dir = library_root.join("items");
    fs::create_dir_all(&items_dir)?;

    let mut targets = Vec::with_capacity(bookmarks.len());
    for bookmark in bookmarks {
        let target = items_dir.join(format!("{}.json", bookmark.id));
        if target.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("bookmark {} already exists", bookmark.id),
            ));
        }
        targets.push(target);
    }

    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(bookmarks.len());
    let stage_result = (|| -> io::Result<()> {
        for (bookmark, target) in bookmarks.iter().zip(targets.iter()) {
            let json = serde_json::to_vec_pretty(bookmark)
                .map_err(|error| io::Error::other(error.to_string()))?;
            let temp = items_dir.join(format!(".tmp-{}", Uuid::new_v4()));
            let mut file = fs::File::create(&temp)?;
            if let Err(error) = file.write_all(&json).and_then(|()| file.sync_all()) {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
            staged.push((temp, target.clone()));
        }
        Ok(())
    })();
    if let Err(error) = stage_result {
        for (temp, _) in &staged {
            let _ = fs::remove_file(temp);
        }
        return Err(error);
    }

    let mut committed: Vec<&PathBuf> = Vec::with_capacity(staged.len());
    for (temp, target) in &staged {
        if let Err(error) = fs::rename(temp, target) {
            for (temp, _) in &staged {
                let _ = remove_file_if_exists(temp);
            }
            for target in &committed {
                let _ = remove_file_if_exists(target);
            }
            return Err(error);
        }
        committed.push(target);
    }
    // Best effort: persist the directory entries so the import survives a crash.
    let _ = fs::File::open(&items_dir).and_then(|directory| directory.sync_all());
    Ok(())
}

/// Hash the canonical bookmark content used to detect on-disk edits between saves.
pub fn bookmark_hash(bookmark: &Bookmark) -> String {
    sha256_hex(canonical_json(bookmark).as_bytes())
}

/// Result of a conflict-aware save.
#[derive(Debug, Clone)]
pub struct SaveOutcome {
    /// Bookmark content now on disk (possibly merged with another writer).
    pub bookmark: Bookmark,
    /// Whether on-disk changes were merged into the in-memory bookmark.
    pub merged_from_disk: bool,
}

/// Save one bookmark, re-reading the disk first when a baseline hash exists.
///
/// If another process or synced copy changed the item since it was loaded,
/// the disk copy and the in-memory copy are merged with [`merge_conflict`]
/// before writing, and the merged result is returned.
pub fn save_bookmark_checked(
    library_root: &Path,
    bookmark: &Bookmark,
    expected_hash: Option<&str>,
) -> io::Result<SaveOutcome> {
    let path = item_path(library_root, bookmark.id);
    let mut result = bookmark.clone();
    let mut merged_from_disk = false;

    if let Some(expected_hash) = expected_hash {
        match read_bookmark(&path, bookmark.id) {
            Ok(disk) => {
                if bookmark_hash(&disk) != expected_hash {
                    result = merge_conflict(&disk, &result);
                    result.id = bookmark.id;
                    merged_from_disk = true;
                    tracing::warn!(
                        bookmark = %bookmark.id,
                        "on-disk bookmark changed since load; merging before save"
                    );
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }

    save_record_in_dir(&library_root.join("items"), &result)?;
    Ok(SaveOutcome {
        bookmark: result,
        merged_from_disk,
    })
}

fn save_record_in_dir(items_dir: &Path, bookmark: &Bookmark) -> io::Result<()> {
    let path = items_dir.join(format!("{}.json", bookmark.id));
    let json =
        serde_json::to_vec_pretty(bookmark).map_err(|error| io::Error::other(error.to_string()))?;
    atomic_write(&path, &json)
}

/// Move a bookmark from `items/` into `trash/` without rewriting its JSON.
pub fn move_to_trash(library_root: &Path, id: Uuid) -> io::Result<()> {
    let trash_dir = library_root.join("trash");
    fs::create_dir_all(&trash_dir)?;
    let source = item_path(library_root, id);
    if !source.exists() {
        return Ok(());
    }
    let bookmark = read_bookmark(&source, id)?;
    if bookmark.is_read_only() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "that bookmark was written by a newer bkmrk version",
        ));
    }

    let target = trash_dir.join(format!("{id}.json"));
    if target.exists() {
        let existing = read_bookmark(&target, id)?;
        let merged = merge_conflict(&existing, &bookmark);
        save_record_in_dir(&trash_dir, &merged)?;
        remove_file_if_exists(&source)?;
    } else {
        move_file(&source, &target)?;
    }
    // Use the move time for trash ordering without changing the JSON content.
    if let Ok(file) = fs::File::options().write(true).open(&target) {
        let _ = file.set_modified(SystemTime::now());
    }
    Ok(())
}

/// Move every mutable starter-shelf bookmark to Trash and remove it from `library`.
/// Returns the removed bookmarks plus a user-facing error when a move failed.
pub fn trash_starters(
    library_root: &Path,
    library: &mut Library,
) -> (Vec<Bookmark>, Option<String>) {
    trash_starters_except(library_root, library, &HashSet::new())
}

/// Move mutable starter-shelf bookmarks to Trash, keeping the supplied IDs.
pub fn trash_starters_except(
    library_root: &Path,
    library: &mut Library,
    keep: &HashSet<Uuid>,
) -> (Vec<Bookmark>, Option<String>) {
    let starters: Vec<Bookmark> = library
        .bookmarks
        .iter()
        .filter(|bookmark| {
            bookmark.starter && !bookmark.is_read_only() && !keep.contains(&bookmark.id)
        })
        .cloned()
        .collect();
    let mut removed = Vec::new();
    let mut error_note = None;
    for bookmark in starters {
        match move_to_trash(library_root, bookmark.id) {
            Ok(()) => {
                library.remove(bookmark.id);
                removed.push(bookmark);
            }
            Err(error) => {
                tracing::warn!(
                    bookmark = %bookmark.id,
                    error = %error,
                    "couldn't move sample bookmark to Trash"
                );
                error_note = Some(format!("Couldn't move a sample bookmark to Trash: {error}"));
            }
        }
    }
    (removed, error_note)
}

/// Load every record in `trash/`, resolving Syncthing conflicts without dropping entries.
pub fn load_trash(library_root: &Path) -> (Vec<TrashItem>, Option<String>) {
    let (mut records, notes) = load_records_in_dir(library_root, "trash");
    records.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.0.id.cmp(&right.0.id))
    });
    let items = records
        .into_iter()
        .map(|(bookmark, trashed_at)| TrashItem {
            bookmark,
            trashed_at,
        })
        .collect();
    let note = (!notes.is_empty()).then(|| notes.join(" "));
    (items, note)
}

/// Restore a trashed bookmark to `items/`, returning the record now in the library.
pub fn restore_from_trash(library_root: &Path, id: Uuid) -> io::Result<Option<Bookmark>> {
    let items_dir = library_root.join("items");
    let trash_path = trash_dir_path(library_root).join(format!("{id}.json"));
    if !trash_path.exists() {
        return Ok(None);
    }
    fs::create_dir_all(&items_dir)?;
    let trashed = read_bookmark(&trash_path, id)?;
    let target = item_path(library_root, id);
    let restored = if target.exists() {
        let existing = read_bookmark(&target, id)?;
        let merged = merge_conflict(&existing, &trashed);
        save_record_in_dir(&items_dir, &merged)?;
        remove_file_if_exists(&trash_path)?;
        merged
    } else {
        move_file(&trash_path, &target)?;
        trashed
    };
    Ok(Some(restored))
}

/// Permanently delete one item from `trash/`.
pub fn delete_trash_item(library_root: &Path, id: Uuid) -> io::Result<bool> {
    let path = trash_dir_path(library_root).join(format!("{id}.json"));
    if !path.exists() {
        return Ok(false);
    }
    let bookmark = read_bookmark(&path, id)?;
    if bookmark.is_read_only() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "that bookmark was written by a newer bkmrk version",
        ));
    }
    remove_file_if_exists(&path)?;
    Ok(true)
}

/// Permanently delete every writable bookmark in `trash/`, returning how many were removed.
///
/// Newer-schema items are kept untouched so a future bkmrk version can still read them.
pub fn empty_trash(library_root: &Path) -> io::Result<usize> {
    let trash_dir = trash_dir_path(library_root);
    if !trash_dir.exists() {
        return Ok(0);
    }
    let mut removed = 0;
    for entry in fs::read_dir(&trash_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".tmp-") {
            remove_file_if_exists(&entry.path())?;
            continue;
        }
        if !name.ends_with(".json") {
            continue;
        }
        let contents = fs::read_to_string(entry.path())?;
        if let Ok(bookmark) = serde_json::from_str::<Bookmark>(&contents)
            && bookmark.is_read_only()
        {
            continue;
        }
        remove_file_if_exists(&entry.path())?;
        removed += 1;
    }
    Ok(removed)
}

/// Copy a picked image into `media/` as `media/<sha256>.<ext>`.
pub fn import_media(library_root: &Path, source: &Path) -> io::Result<String> {
    let metadata = fs::metadata(source)?;
    if metadata.len() > MAX_LOCAL_IMAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "that image is {} bytes; the maximum local image size is {} MiB",
                metadata.len(),
                MAX_LOCAL_IMAGE_BYTES / (1024 * 1024)
            ),
        ));
    }
    let bytes = fs::read(source)?;
    if bytes.len() as u64 > MAX_LOCAL_IMAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "that image is {} bytes; the maximum local image size is {} MiB",
                bytes.len(),
                MAX_LOCAL_IMAGE_BYTES / (1024 * 1024)
            ),
        ));
    }
    store_media_bytes(library_root, &bytes)
}

/// Store image bytes in `media/`, returning the library-relative path.
pub fn store_media_bytes(library_root: &Path, bytes: &[u8]) -> io::Result<String> {
    let ext = detect_image_ext(bytes)?;
    let hash = sha256_hex(bytes);
    let relative = format!("media/{hash}.{ext}");
    let path = library_root.join(&relative);
    atomic_write(&path, bytes)?;
    Ok(relative)
}

/// Store fetched image bytes in the cache, returning `<sha256>.<ext>`.
pub fn store_cache_image(cache_dir: &Path, bytes: &[u8]) -> io::Result<String> {
    let ext = detect_image_ext(bytes)?;
    let hash = sha256_hex(bytes);
    let name = format!("{hash}.{ext}");
    atomic_write(&cache_dir.join(&name), bytes)?;
    Ok(name)
}

/// Resolve a cache filename safely inside the cache directory.
pub fn resolve_cache_file(cache_dir: &Path, hash_name: &str) -> Option<PathBuf> {
    if hash_name.is_empty() {
        return None;
    }
    let path = Path::new(hash_name);
    if path.components().count() != 1 || path.file_name() != Some(path.as_os_str()) {
        return None;
    }
    Some(cache_dir.join(path))
}

/// Resolve a library-relative media path safely inside the library folder.
pub fn resolve_local_media(library_root: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(first)), Some(Component::Normal(_)))
            if first == "media" && components.next().is_none() =>
        {
            Some(library_root.join(path))
        }
        _ => None,
    }
}

/// Run cleanup on every launch and record the dates in `state.json`.
///
/// If any item JSON cannot be parsed, it is renamed to `<name>.invalid` and
/// cache/media cleanup is skipped for this launch so unsupported or damaged
/// items do not lose media that a newer build or repair tool may still need.
#[cfg(test)]
pub fn run_startup_cleanup(
    paths: &Paths,
    library: &Library,
    trash: &[TrashItem],
) -> Option<String> {
    run_startup_cleanup_with_policy(paths, library, trash, CleanupPolicy::default())
}

/// Run startup cleanup with optional size caps and LRU cache trimming.
pub fn run_startup_cleanup_with_policy(
    paths: &Paths,
    library: &Library,
    trash: &[TrashItem],
    policy: CleanupPolicy,
) -> Option<String> {
    let mut notes = Vec::new();
    let mut state = match load_or_create_state(paths) {
        Ok(state) => state,
        Err(error) => {
            tracing::warn!(error = %error, "couldn't read device state");
            notes.push(format!("Couldn't read device state ({error})."));
            let state = State::default();
            if let Err(error) = save_state(paths, &state) {
                tracing::warn!(error = %error, "couldn't save fresh device state");
                notes.push(format!("Couldn't save device state ({error})."));
            }
            state
        }
    };

    let (skip_cleanup, quarantine_notes) = quarantine_invalid_items(&paths.library);
    notes.extend(quarantine_notes);

    if skip_cleanup {
        if let Err(error) = save_state(paths, &state) {
            tracing::warn!(error = %error, "couldn't save device state");
            notes.push(format!("Couldn't save device state ({error})."));
        }
        return Some(notes.join(" "));
    }

    let now = now_timestamp();
    let mut cache_removed = 0;
    match cleanup_cache_with_limit(paths, library, trash, policy.cache_max_bytes) {
        Ok(removed) => {
            cache_removed = removed;
            state.last_cache_cleanup = Some(now.clone());
        }
        Err(error) => {
            tracing::warn!(error = %error, "cache cleanup failed");
            notes.push(format!("Cache cleanup failed: {error}."));
        }
    }
    let mut media_removed = 0;
    match cleanup_media_with_limit(
        &paths.library,
        library,
        trash,
        MEDIA_GRACE,
        policy.media_max_bytes,
    ) {
        Ok(removed) => {
            media_removed = removed;
            state.last_media_cleanup = Some(now);
        }
        Err(error) => {
            tracing::warn!(error = %error, "media cleanup failed");
            notes.push(format!("Media cleanup failed: {error}."));
        }
    }
    if let Err(error) = save_state(paths, &state) {
        tracing::warn!(error = %error, "couldn't save device state");
        notes.push(format!("Couldn't save device state ({error})."));
    }
    if cache_removed > 0 || media_removed > 0 {
        tracing::info!(
            cache_files_removed = cache_removed,
            media_files_removed = media_removed,
            "startup cleanup finished"
        );
    }

    (!notes.is_empty()).then(|| notes.join(" "))
}

fn quarantine_invalid_items(library_root: &Path) -> (bool, Vec<String>) {
    let mut quarantine = false;
    let mut notes = Vec::new();
    for folder in ["items", "trash"] {
        let directory = library_root.join(folder);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                quarantine = true;
                let note = format!(
                    "Couldn't check the library {folder} for unreadable items ({error}); skipped cleanup this launch."
                );
                tracing::warn!(folder, error = %error, "couldn't scan folder for unreadable items");
                notes.push(note);
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    quarantine = true;
                    let note = format!(
                        "Couldn't read a library {folder} entry ({error}); skipped cleanup this launch."
                    );
                    tracing::warn!(folder, error = %error, "couldn't read library entry");
                    notes.push(note);
                    continue;
                }
            };
            if !matches!(entry.file_type(), Ok(kind) if kind.is_file()) {
                continue;
            }
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            if parse_item_filename(file_name).is_none() {
                continue;
            }
            let path = entry.path();
            let parsed = fs::read_to_string(&path).and_then(|contents| {
                serde_json::from_str::<Bookmark>(&contents)
                    .map(|_| ())
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
            });
            if parsed.is_ok() {
                continue;
            }
            quarantine = true;
            let invalid_name = format!("{file_name}.invalid");
            let invalid_path = directory.join(&invalid_name);
            match fs::rename(&path, &invalid_path) {
                Ok(()) => {
                    let note = format!(
                        "Moved unreadable item {file_name} to {invalid_name}; skipped cache and media cleanup this launch."
                    );
                    tracing::warn!(
                        path = %path.display(),
                        quarantined = %invalid_path.display(),
                        "quarantined unreadable item JSON"
                    );
                    notes.push(note);
                }
                Err(error) => {
                    let note = format!(
                        "Couldn't quarantine unreadable item {file_name} ({error}); skipped cache and media cleanup this launch."
                    );
                    tracing::warn!(
                        path = %path.display(),
                        error = %error,
                        "couldn't quarantine unreadable item JSON"
                    );
                    notes.push(note);
                }
            }
        }
    }
    (quarantine, notes)
}

fn all_bookmarks<'a>(
    library: &'a Library,
    trash: &'a [TrashItem],
) -> impl Iterator<Item = &'a Bookmark> {
    library
        .bookmarks
        .iter()
        .chain(trash.iter().map(|item| &item.bookmark))
}

/// Remove unreferenced cache files and leftover temporary files, or trim the
/// cache to `max_bytes` with LRU eviction of unreferenced files.
fn cleanup_cache_with_limit(
    paths: &Paths,
    library: &Library,
    trash: &[TrashItem],
    max_bytes: Option<u64>,
) -> io::Result<usize> {
    let referenced: HashSet<&str> = all_bookmarks(library, trash)
        .filter_map(|bookmark| bookmark.preview_hash.as_deref())
        .collect();
    let cache_dir = &paths.cache_dir;
    if !cache_dir.exists() {
        fs::create_dir_all(cache_dir)?;
        return Ok(0);
    }

    struct CacheEntry {
        path: PathBuf,
        modified: SystemTime,
        len: u64,
        referenced: bool,
    }

    let mut entries = Vec::new();
    let mut total = 0u64;
    let mut removed = 0usize;
    for entry in fs::read_dir(cache_dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(LOG_FILE_PREFIX) {
            continue;
        }
        if name.starts_with(".tmp-") {
            remove_file_if_exists(&entry.path())?;
            removed += 1;
            continue;
        }
        let is_referenced = referenced.contains(name.as_ref());
        if max_bytes.is_none() && !is_referenced {
            remove_file_if_exists(&entry.path())?;
            removed += 1;
            continue;
        }
        let metadata = entry.metadata()?;
        let len = metadata.len();
        let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        entries.push(CacheEntry {
            path: entry.path(),
            modified,
            len,
            referenced: is_referenced,
        });
    }

    if let Some(max_bytes) = max_bytes
        && total > max_bytes
    {
        let mut evictable: Vec<&CacheEntry> =
            entries.iter().filter(|entry| !entry.referenced).collect();
        evictable.sort_by(|left, right| {
            left.modified
                .cmp(&right.modified)
                .then_with(|| left.path.cmp(&right.path))
        });
        for entry in evictable {
            if total <= max_bytes {
                break;
            }
            remove_file_if_exists(&entry.path)?;
            removed += 1;
            total = total.saturating_sub(entry.len);
        }
    }
    Ok(removed)
}

/// Remove unreferenced media older than `grace` and leftover temporary files.
/// Referenced files and files younger than `grace` are kept. With a size cap,
/// older unreferenced files are retained until the total exceeds the cap, then
/// evicted least-recently-modified first.
fn cleanup_media_with_limit(
    library_root: &Path,
    library: &Library,
    trash: &[TrashItem],
    grace: Duration,
    max_bytes: Option<u64>,
) -> io::Result<usize> {
    let referenced: HashSet<&str> = all_bookmarks(library, trash)
        .flat_map(|bookmark| {
            bookmark
                .local_image
                .iter()
                .chain(std::iter::once(&bookmark.url))
                .map(String::as_str)
        })
        .filter(|path| path.starts_with("media/"))
        .collect();
    let media_dir = library_root.join("media");
    if !media_dir.exists() {
        return Ok(0);
    }
    let now = SystemTime::now();

    struct MediaEntry {
        path: PathBuf,
        modified: SystemTime,
        len: u64,
        evictable: bool,
    }

    let mut entries = Vec::new();
    let mut total = 0u64;
    let mut removed = 0usize;
    for entry in fs::read_dir(&media_dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".tmp-") {
            remove_file_if_exists(&entry.path())?;
            removed += 1;
            continue;
        }
        let relative = format!("media/{name}");
        let is_referenced = referenced.contains(relative.as_str());
        let metadata = entry.metadata()?;
        let modified = metadata.modified()?;
        let old_enough = now.duration_since(modified).is_ok_and(|age| age >= grace);
        if max_bytes.is_none() && !is_referenced && old_enough {
            remove_file_if_exists(&entry.path())?;
            continue;
        }
        let len = metadata.len();
        total = total.saturating_add(len);
        entries.push(MediaEntry {
            path: entry.path(),
            modified,
            len,
            evictable: !is_referenced && old_enough,
        });
    }

    if let Some(max_bytes) = max_bytes
        && total > max_bytes
    {
        let mut evictable: Vec<&MediaEntry> =
            entries.iter().filter(|entry| entry.evictable).collect();
        evictable.sort_by(|left, right| {
            left.modified
                .cmp(&right.modified)
                .then_with(|| left.path.cmp(&right.path))
        });
        for entry in evictable {
            if total <= max_bytes {
                break;
            }
            remove_file_if_exists(&entry.path)?;
            removed += 1;
            total = total.saturating_sub(entry.len);
        }
    }
    Ok(removed)
}

/// Whether a folder already holds any bookmark records (or conflict copies).
pub fn target_has_library(target: &Path) -> io::Result<bool> {
    for folder in ["items", "trash"] {
        let directory = target.join(folder);
        if !directory.exists() {
            continue;
        }
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name();
            if name.to_string_lossy().ends_with(".json") {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Result of writing a portable library archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    /// Number of canonical bookmark records included.
    pub bookmarks: usize,
    /// Number of referenced local image files included.
    pub media: usize,
}

#[derive(Serialize)]
struct ExportHeader<'a> {
    format: &'static str,
    version: u32,
    app_version: &'a str,
    schema_version: u32,
    exported_at: String,
    bookmarks: usize,
    media: usize,
}

/// Write all active bookmark records and their referenced local images into a
/// zip archive with a `bkmrk.json` header.
///
/// Canonical items are copied as-is so unknown fields and newer-schema records
/// survive. Trash, conflict copies, and unreferenced media are not included.
pub fn export_library(library_root: &Path, destination: &Path) -> io::Result<ExportSummary> {
    let items_dir = library_root.join("items");
    let mut records = Vec::new();
    if items_dir.exists() {
        for entry in fs::read_dir(&items_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // Only canonical `<uuid>.json` records belong in a portable export.
            let Some((_, false)) = parse_item_filename(&name) else {
                continue;
            };
            let bytes = fs::read(entry.path())?;
            records.push((name.into_owned(), bytes));
        }
    }
    records.sort_by(|left, right| left.0.cmp(&right.0));

    let mut media = BTreeMap::new();
    for (name, bytes) in &records {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("couldn't read bookmark {name}: {error}"),
            )
        })?;
        let Some(relative) = value.get("local_image").and_then(|value| value.as_str()) else {
            continue;
        };
        let path = resolve_local_media(library_root, relative).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bookmark {name} references an invalid media path: {relative}"),
            )
        })?;
        if !path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("bookmark {name} references a missing image: {relative}"),
            ));
        }
        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bookmark {name} references an invalid media path: {relative}"),
            )
        })?;
        media.insert(format!("media/{}", file_name.to_string_lossy()), path);
    }

    let summary = ExportSummary {
        bookmarks: records.len(),
        media: media.len(),
    };
    let header = ExportHeader {
        format: "bkmrk-export",
        version: 1,
        app_version: env!("CARGO_PKG_VERSION"),
        schema_version: CURRENT_SCHEMA_VERSION,
        exported_at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        bookmarks: summary.bookmarks,
        media: summary.media,
    };
    let header = serde_json::to_vec_pretty(&header)
        .map_err(|error| io::Error::other(format!("couldn't serialize export header: {error}")))?;

    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = destination.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "export path has no file name")
    })?;
    let temp_path = parent.join(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        Uuid::new_v4()
    ));

    let write_result = (|| -> io::Result<()> {
        let file = fs::File::create(&temp_path)?;
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);
        archive
            .start_file("bkmrk.json", options)
            .map_err(io::Error::other)?;
        archive.write_all(&header)?;
        for (name, bytes) in &records {
            archive
                .start_file(format!("items/{name}"), options)
                .map_err(io::Error::other)?;
            archive.write_all(bytes)?;
        }
        for (archive_path, source_path) in &media {
            archive
                .start_file(archive_path.as_str(), options)
                .map_err(io::Error::other)?;
            let mut image = fs::File::open(source_path)?;
            io::copy(&mut image, &mut archive)?;
        }
        let file = archive.finish().map_err(io::Error::other)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, destination) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    Ok(summary)
}

/// Result of merging a bkmrk export zip into the active library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchiveImportSummary {
    /// New bookmark records added to the library.
    pub imported: usize,
    /// Existing writable records merged with archive records.
    pub updated: usize,
    /// Records already present with no change.
    pub unchanged: usize,
    /// Colliding newer-schema or read-only records left untouched.
    pub skipped_read_only: usize,
    /// Referenced local images copied into the library.
    pub media_imported: usize,
    /// Referenced local images already present with matching contents.
    pub media_existing: usize,
}

#[derive(Deserialize)]
struct ExportHeaderRead {
    #[serde(rename = "format")]
    archive_format: String,
    version: u32,
    bookmarks: usize,
    media: usize,
}

#[derive(Default)]
struct TempFileGuard {
    paths: Vec<PathBuf>,
}

impl TempFileGuard {
    fn track(&mut self, path: PathBuf) {
        self.paths.push(path);
    }

    fn cleanup(&mut self) {
        for path in self.paths.drain(..) {
            let _ = fs::remove_file(path);
        }
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        self.cleanup();
    }
}

struct StagedMediaFile {
    target: PathBuf,
    temp: PathBuf,
}

struct RecordWrite {
    target: PathBuf,
    bytes: Vec<u8>,
    backup: Option<Vec<u8>>,
}

fn invalid_archive(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn parse_archive_item_name(name: &str) -> Option<Uuid> {
    let rest = name.strip_prefix("items/")?;
    if rest.contains('/') || rest.contains('\\') {
        return None;
    }
    let (uuid, conflict) = parse_item_filename(rest)?;
    (!conflict).then_some(uuid)
}

fn parse_archive_media_name(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("media/")?;
    if rest.is_empty()
        || rest == "."
        || rest == ".."
        || rest.contains('/')
        || rest.contains('\\')
        || rest.contains('\0')
    {
        return None;
    }
    Some(rest)
}

fn read_archive_entry_limited<R: Read>(reader: R, limit: u64, label: &str) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid_archive(format!("{label} is too large.")));
    }
    Ok(bytes)
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Merge a bkmrk export zip into the library without replacing existing items.
///
/// New UUIDs are copied from the archive unchanged, colliding writable records
/// use the same deterministic conflict merge as Syncthing conflicts, and
/// read-only/newer-schema collisions are left untouched. Referenced local images
/// are copied only when missing. All reads and validation finish before files
/// are committed; a failure rolls back newly written records and media.
pub fn import_library_zip(
    library_root: &Path,
    archive_path: &Path,
) -> io::Result<(ArchiveImportSummary, Vec<Bookmark>)> {
    let metadata = fs::metadata(archive_path)?;
    if metadata.len() > MAX_IMPORT_ARCHIVE_BYTES {
        return Err(invalid_archive(format!(
            "That bkmrk archive is larger than {} MiB.",
            MAX_IMPORT_ARCHIVE_BYTES / (1024 * 1024)
        )));
    }
    let file = fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| invalid_archive(format!("Couldn't open that zip archive: {error}")))?;
    if archive.len() > MAX_IMPORT_ARCHIVE_ENTRIES {
        return Err(invalid_archive(format!(
            "That bkmrk archive contains more than {} entries.",
            MAX_IMPORT_ARCHIVE_ENTRIES
        )));
    }

    let media_dir = library_root.join("media");
    let mut temp_files = TempFileGuard::default();
    let mut header: Option<ExportHeaderRead> = None;
    let mut items: Vec<(Uuid, Vec<u8>, Bookmark)> = Vec::new();
    let mut item_ids = HashSet::new();
    let mut media_names = HashSet::new();
    let mut staged_media = Vec::new();
    let mut media_existing = 0usize;
    let mut archive_media_count = 0usize;
    let mut total_uncompressed = 0u64;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| invalid_archive(format!("Couldn't read bkmrk archive: {error}")))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|error| invalid_archive(format!("Couldn't read archive entry name: {error}")))?
            .into_owned();
        let declared = entry.size();
        if total_uncompressed.saturating_add(declared) > MAX_IMPORT_ARCHIVE_UNCOMPRESSED_BYTES {
            return Err(invalid_archive(
                "That bkmrk archive expands beyond the size limit.",
            ));
        }

        if name == "bkmrk.json" {
            if header.is_some() {
                return Err(invalid_archive("That bkmrk archive has duplicate headers."));
            }
            if declared > MAX_ARCHIVE_HEADER_BYTES {
                return Err(invalid_archive("The bkmrk.json header is too large."));
            }
            let bytes =
                read_archive_entry_limited(&mut entry, MAX_ARCHIVE_HEADER_BYTES, "bkmrk.json")?;
            total_uncompressed = total_uncompressed.saturating_add(bytes.len() as u64);
            if total_uncompressed > MAX_IMPORT_ARCHIVE_UNCOMPRESSED_BYTES {
                return Err(invalid_archive(
                    "That bkmrk archive expands beyond the size limit.",
                ));
            }
            header = Some(
                serde_json::from_slice::<ExportHeaderRead>(&bytes).map_err(|error| {
                    invalid_archive(format!("Couldn't read bkmrk.json: {error}"))
                })?,
            );
        } else if let Some(uuid) = parse_archive_item_name(&name) {
            if !item_ids.insert(uuid) {
                return Err(invalid_archive(format!(
                    "That bkmrk archive contains duplicate bookmark {uuid}."
                )));
            }
            if declared > MAX_ARCHIVE_ITEM_BYTES {
                return Err(invalid_archive(format!(
                    "Bookmark record {name} is too large."
                )));
            }
            let bytes = read_archive_entry_limited(
                &mut entry,
                MAX_ARCHIVE_ITEM_BYTES,
                &format!("bookmark record {name}"),
            )?;
            total_uncompressed = total_uncompressed.saturating_add(bytes.len() as u64);
            if total_uncompressed > MAX_IMPORT_ARCHIVE_UNCOMPRESSED_BYTES {
                return Err(invalid_archive(
                    "That bkmrk archive expands beyond the size limit.",
                ));
            }
            let mut bookmark: Bookmark = serde_json::from_slice(&bytes).map_err(|error| {
                invalid_archive(format!("Couldn't read bookmark record {name}: {error}"))
            })?;
            if bookmark.id != uuid {
                return Err(invalid_archive(format!(
                    "Bookmark record {name} doesn't match its file name."
                )));
            }
            if bookmark.updated_at.is_empty() {
                bookmark.updated_at = bookmark.created_at.clone();
            }
            if bookmark.position_updated_at.is_empty() {
                bookmark.position_updated_at = bookmark.updated_at.clone();
            }
            items.push((uuid, bytes, bookmark));
        } else if let Some(media_name) = parse_archive_media_name(&name) {
            let media_name = media_name.to_string();
            if !media_names.insert(media_name.clone()) {
                return Err(invalid_archive(format!(
                    "That bkmrk archive contains duplicate image {media_name}."
                )));
            }
            if declared > MAX_LOCAL_IMAGE_BYTES {
                return Err(invalid_archive(format!(
                    "Archive image {media_name} is larger than {} MiB.",
                    MAX_LOCAL_IMAGE_BYTES / (1024 * 1024)
                )));
            }
            archive_media_count += 1;
            fs::create_dir_all(&media_dir)?;
            let temp_path = media_dir.join(format!(".tmp-{}", Uuid::new_v4()));
            let mut output = fs::File::create(&temp_path)?;
            temp_files.track(temp_path.clone());
            let mut hasher = Sha256::new();
            let mut prefix = Vec::with_capacity(512);
            let mut buffer = [0u8; 64 * 1024];
            let mut byte_count = 0u64;
            loop {
                let read = entry.read(&mut buffer).map_err(|error| {
                    invalid_archive(format!("Couldn't read archive image {media_name}: {error}"))
                })?;
                if read == 0 {
                    break;
                }
                byte_count += read as u64;
                if byte_count > MAX_LOCAL_IMAGE_BYTES
                    || total_uncompressed.saturating_add(byte_count)
                        > MAX_IMPORT_ARCHIVE_UNCOMPRESSED_BYTES
                {
                    return Err(invalid_archive(
                        "That bkmrk archive expands beyond the size limit.",
                    ));
                }
                hasher.update(&buffer[..read]);
                if prefix.len() < 512 {
                    let take = (512 - prefix.len()).min(read);
                    prefix.extend_from_slice(&buffer[..take]);
                }
                output.write_all(&buffer[..read])?;
            }
            output.sync_all()?;
            total_uncompressed += byte_count;
            let ext = detect_image_ext(&prefix).map_err(|_| {
                invalid_archive(format!(
                    "Archive image {media_name} isn't a supported image."
                ))
            })?;
            let hash = hex::encode(hasher.finalize());
            if media_name != format!("{hash}.{ext}") {
                return Err(invalid_archive(format!(
                    "Archive image {media_name} doesn't match its contents."
                )));
            }
            let target = media_dir.join(&media_name);
            if target.exists() {
                let existing_len = fs::metadata(&target)?.len();
                let existing_hash = sha256_file(&target)?;
                if existing_len != byte_count || existing_hash != hash {
                    return Err(invalid_archive(format!(
                        "Archive image {media_name} conflicts with an existing library image."
                    )));
                }
                media_existing += 1;
                let _ = fs::remove_file(&temp_path);
            } else {
                staged_media.push(StagedMediaFile {
                    target,
                    temp: temp_path,
                });
            }
        } else {
            return Err(invalid_archive(format!(
                "Unexpected file {name} in bkmrk archive."
            )));
        }
    }

    let header = header
        .ok_or_else(|| invalid_archive("That zip doesn't contain a bkmrk.json export header."))?;
    if header.archive_format != "bkmrk-export" {
        return Err(invalid_archive("That zip isn't a bkmrk export archive."));
    }
    if header.version != 1 {
        return Err(invalid_archive(format!(
            "That bkmrk archive uses unsupported format version {}.",
            header.version
        )));
    }
    if header.bookmarks != items.len() {
        return Err(invalid_archive(
            "The bkmrk archive bookmark count doesn't match its header.",
        ));
    }
    if header.media != archive_media_count {
        return Err(invalid_archive(
            "The bkmrk archive image count doesn't match its header.",
        ));
    }

    let mut referenced_media = HashSet::new();
    for (_, _, bookmark) in &items {
        let Some(relative) = bookmark.local_image.as_deref() else {
            continue;
        };
        let path = resolve_local_media(library_root, relative).ok_or_else(|| {
            invalid_archive(format!(
                "Bookmark {} references an invalid image path.",
                bookmark.id
            ))
        })?;
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            return Err(invalid_archive(format!(
                "Bookmark {} references an invalid image path.",
                bookmark.id
            )));
        };
        if !media_names.contains(file_name) {
            return Err(invalid_archive(format!(
                "Archive is missing image {relative} referenced by bookmark {}.",
                bookmark.id
            )));
        }
        referenced_media.insert(file_name.to_string());
    }
    if let Some(extra) = media_names
        .iter()
        .find(|name| !referenced_media.contains(*name))
    {
        return Err(invalid_archive(format!(
            "Archive contains unreferenced image {extra}."
        )));
    }

    let items_dir = library_root.join("items");
    let mut summary = ArchiveImportSummary {
        media_existing,
        ..ArchiveImportSummary::default()
    };
    let mut record_writes = Vec::new();
    let mut changed = Vec::new();
    for (uuid, raw, parsed) in items {
        let target = items_dir.join(format!("{uuid}.json"));
        if target.exists() {
            let existing = read_bookmark(&target, uuid)?;
            if existing.is_read_only() || parsed.is_read_only() {
                if existing == parsed {
                    summary.unchanged += 1;
                } else {
                    summary.skipped_read_only += 1;
                }
                continue;
            }
            let merged = merge_conflict(&existing, &parsed);
            if merged == existing {
                summary.unchanged += 1;
            } else {
                let bytes = serde_json::to_vec_pretty(&merged)
                    .map_err(|error| io::Error::other(error.to_string()))?;
                let backup = fs::read(&target)?;
                record_writes.push(RecordWrite {
                    target,
                    bytes,
                    backup: Some(backup),
                });
                changed.push(merged);
                summary.updated += 1;
            }
        } else {
            record_writes.push(RecordWrite {
                target,
                bytes: raw,
                backup: None,
            });
            changed.push(parsed);
            summary.imported += 1;
        }
    }

    if !record_writes.is_empty() {
        fs::create_dir_all(&items_dir)?;
    }
    let mut staged_records: Vec<(PathBuf, &RecordWrite)> = Vec::with_capacity(record_writes.len());
    for write in &record_writes {
        let temp = items_dir.join(format!(".tmp-{}", Uuid::new_v4()));
        let mut file = fs::File::create(&temp)?;
        temp_files.track(temp.clone());
        file.write_all(&write.bytes)?;
        file.sync_all()?;
        staged_records.push((temp, write));
    }

    let mut committed_media = Vec::new();
    for (index, media) in staged_media.iter().enumerate() {
        if let Err(error) = fs::rename(&media.temp, &media.target) {
            rollback_archive_import(
                &staged_media,
                &committed_media,
                &record_writes,
                &[],
                &mut temp_files,
            );
            return Err(error);
        }
        committed_media.push(index);
    }
    let mut committed_records = Vec::new();
    for (index, (temp, write)) in staged_records.iter().enumerate() {
        if let Err(error) = fs::rename(temp, &write.target) {
            rollback_archive_import(
                &staged_media,
                &committed_media,
                &record_writes,
                &committed_records,
                &mut temp_files,
            );
            return Err(error);
        }
        committed_records.push(index);
    }
    let _ = fs::File::open(&items_dir).and_then(|directory| directory.sync_all());
    if let Some(media) = staged_media.first()
        && let Some(parent) = media.target.parent()
    {
        let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
    }
    summary.media_imported = staged_media.len();
    temp_files.cleanup();
    Ok((summary, changed))
}

fn rollback_archive_import(
    staged_media: &[StagedMediaFile],
    committed_media: &[usize],
    record_writes: &[RecordWrite],
    committed_records: &[usize],
    temp_files: &mut TempFileGuard,
) {
    for index in committed_media {
        let _ = fs::remove_file(&staged_media[*index].target);
    }
    for index in committed_records {
        let write = &record_writes[*index];
        if let Some(backup) = &write.backup {
            let _ = atomic_write(&write.target, backup);
        } else {
            let _ = fs::remove_file(&write.target);
        }
    }
    temp_files.cleanup();
}

/// Reject the same, nested, or overlapping library folders.
pub fn validate_library_target(current: &Path, target: &Path) -> Result<(), String> {
    let current = fs::canonicalize(current)
        .map_err(|error| format!("Couldn't resolve the current library path: {error}"))?;
    let target = if target.exists() {
        fs::canonicalize(target)
            .map_err(|error| format!("Couldn't resolve that folder: {error}"))?
    } else {
        let parent = target
            .parent()
            .ok_or_else(|| String::from("That folder path has no parent."))?;
        let parent = fs::canonicalize(parent)
            .map_err(|error| format!("Couldn't resolve that folder: {error}"))?;
        match target.file_name() {
            Some(name) => parent.join(name),
            None => parent,
        }
    };
    if target == current {
        return Err(String::from("That is already the current library folder."));
    }
    if target.starts_with(&current) || current.starts_with(&target) {
        return Err(String::from(
            "The new library folder cannot be inside or contain the current library folder.",
        ));
    }
    Ok(())
}

/// Move (copy) the current library into a target folder with no bookmark items.
pub fn copy_library_into(current: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target.join("items"))?;
    fs::create_dir_all(target.join("trash"))?;
    fs::create_dir_all(target.join("media"))?;
    copy_missing_json_files(&current.join("items"), &target.join("items"))?;
    copy_missing_json_files(&current.join("trash"), &target.join("trash"))?;
    copy_missing_files(&current.join("media"), &target.join("media"))?;
    Ok(())
}

/// Merge the current library into an existing target without replacing its
/// items: colliding UUIDs merge deterministically, and only missing media is
/// copied. The current library is left untouched.
pub fn merge_library_into(current: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target.join("items"))?;
    fs::create_dir_all(target.join("trash"))?;
    fs::create_dir_all(target.join("media"))?;
    copy_missing_files(&current.join("media"), &target.join("media"))?;
    merge_record_dir_into(&current.join("items"), &target.join("items"))?;
    merge_record_dir_into(&current.join("trash"), &target.join("trash"))?;
    Ok(())
}

fn merge_record_dir_into(current: &Path, target: &Path) -> io::Result<()> {
    if !current.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with(".tmp-") {
            continue;
        }
        let source_path = entry.path();
        let target_path = target.join(&name);
        match parse_item_filename(&name_str) {
            Some((uuid, false)) => {
                let source = read_bookmark(&source_path, uuid)?;
                if target_path.exists() {
                    let existing = read_bookmark(&target_path, uuid)?;
                    let merged = merge_conflict(&existing, &source);
                    if merged != existing {
                        save_record_in_dir(target, &merged)?;
                    }
                } else {
                    copy_file_if_missing(&source_path, &target_path)?;
                }
            }
            _ => {
                if !target_path.exists() {
                    copy_file_if_missing(&source_path, &target_path)?;
                }
            }
        }
    }
    Ok(())
}

fn plant_starter(library_root: &Path) -> io::Result<Library> {
    let mut media_paths = std::collections::HashMap::new();
    for (name, bytes) in SEED_ART {
        let relative = store_media_bytes(library_root, bytes)?;
        media_paths.insert(String::from(name), relative);
    }
    let library = sample::starter(|name| media_paths.get(name).cloned().unwrap_or_default());
    for bookmark in &library.bookmarks {
        save_bookmark(library_root, bookmark)?;
    }
    Ok(library)
}

fn load_items(library_root: &Path) -> (Vec<Bookmark>, Vec<String>) {
    let (records, notes) = load_records_in_dir(library_root, "items");
    let mut bookmarks: Vec<Bookmark> = records.into_iter().map(|(bookmark, _)| bookmark).collect();
    bookmarks.sort_by(|left, right| {
        left.position
            .cmp(&right.position)
            .then_with(|| left.id.cmp(&right.id))
    });
    (bookmarks, notes)
}

fn load_records_in_dir(
    library_root: &Path,
    folder: &str,
) -> (Vec<(Bookmark, SystemTime)>, Vec<String>) {
    let records_dir = library_root.join(folder);
    let mut notes = Vec::new();
    let mut groups: BTreeMap<Uuid, ItemGroup> = BTreeMap::new();

    let entries = match fs::read_dir(&records_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return (Vec::new(), notes);
        }
        Err(error) => {
            tracing::warn!(folder, error = %error, "couldn't read library folder");
            notes.push(format!("Couldn't read the library {folder} ({error})."));
            return (Vec::new(), notes);
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(folder, error = %error, "couldn't read library entry");
                notes.push(format!("Couldn't read a library entry ({error})."));
                continue;
            }
        };
        if !matches!(entry.file_type(), Ok(kind) if kind.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some((uuid, conflict)) = parse_item_filename(name) else {
            continue;
        };
        let path = entry.path();
        let parsed = read_bookmark(&path, uuid)
            .map_err(|error| format!("Couldn't read {} ({error}).", path.display()));
        let group = groups.entry(uuid).or_default();
        if conflict {
            group.conflicts.push((path, parsed));
        } else {
            group.canonical = Some((path, parsed));
        }
    }

    let mut records = Vec::new();
    for (uuid, group) in groups {
        if let Some((_, Err(error))) = &group.canonical {
            tracing::warn!(bookmark = %uuid, error = %error, "couldn't load bookmark");
            notes.push(error.clone());
            continue;
        }
        if let Some((_, Err(error))) = group.conflicts.iter().find(|(_, result)| result.is_err()) {
            tracing::warn!(bookmark = %uuid, error = %error, "couldn't load conflict copy");
            notes.push(error.clone());
            continue;
        }
        let canonical = group
            .canonical
            .as_ref()
            .map(|(_, result)| result.as_ref().expect("checked for errors above").clone());
        let mut conflicts: Vec<(PathBuf, Bookmark)> = group
            .conflicts
            .into_iter()
            .map(|(path, result)| (path, result.expect("checked for errors above")))
            .collect();

        if conflicts.is_empty() {
            if let Some(bookmark) = canonical {
                let trashed_at = file_modified(&records_dir.join(format!("{uuid}.json")));
                records.push((bookmark, trashed_at));
            }
            continue;
        }

        conflicts.sort_by_key(|(_, copy)| canonical_json(copy));
        let mut merged;
        let mut copies = Vec::new();
        let mut conflict_paths = Vec::new();
        if let Some(bookmark) = canonical {
            merged = bookmark;
            for (path, copy) in conflicts {
                conflict_paths.push(path);
                copies.push(copy);
            }
        } else {
            let mut iter = conflicts.into_iter();
            let (first_path, first) = iter.next().expect("conflicts are non-empty here");
            conflict_paths.push(first_path);
            merged = first;
            for (path, copy) in iter {
                conflict_paths.push(path);
                copies.push(copy);
            }
        }
        for copy in copies {
            merged = merge_conflict(&merged, &copy);
        }
        merged.id = uuid;

        if let Err(error) = save_record_in_dir(&records_dir, &merged) {
            tracing::warn!(
                bookmark = %uuid,
                error = %error,
                "couldn't save merged bookmark; conflict copies left in place"
            );
            notes.push(format!(
                "Couldn't save merged bookmark {} ({error}); conflict copies were left in place.",
                uuid
            ));
            let trashed_at = file_modified(&records_dir.join(format!("{uuid}.json")));
            records.push((merged, trashed_at));
            continue;
        }
        for path in conflict_paths {
            if let Err(error) = remove_file_if_exists(&path) {
                tracing::warn!(
                    bookmark = %uuid,
                    path = %path.display(),
                    error = %error,
                    "merged bookmark but couldn't remove conflict copy"
                );
                notes.push(format!(
                    "Merged bookmark {} but couldn't remove {} ({error}).",
                    uuid,
                    path.display()
                ));
            }
        }
        let trashed_at = file_modified(&records_dir.join(format!("{uuid}.json")));
        records.push((merged, trashed_at));
    }

    (records, notes)
}

#[derive(Default)]
struct ItemGroup {
    canonical: Option<(PathBuf, Result<Bookmark, String>)>,
    conflicts: Vec<(PathBuf, Result<Bookmark, String>)>,
}

fn read_bookmark(path: &Path, uuid: Uuid) -> io::Result<Bookmark> {
    let contents = fs::read_to_string(path)?;
    let mut bookmark: Bookmark = serde_json::from_str(&contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    bookmark.id = uuid;
    if bookmark.updated_at.is_empty() {
        bookmark.updated_at = bookmark.created_at.clone();
    }
    if bookmark.position_updated_at.is_empty() {
        bookmark.position_updated_at = bookmark.updated_at.clone();
    }
    Ok(bookmark)
}

fn parse_item_filename(name: &str) -> Option<(Uuid, bool)> {
    if !name.ends_with(".json") {
        return None;
    }
    if let Some(index) = name.find(".sync-conflict-") {
        let base = &name[..index];
        let base = base.strip_suffix(".json").unwrap_or(base);
        return Uuid::parse_str(base).ok().map(|uuid| (uuid, true));
    }
    let stem = name.strip_suffix(".json")?;
    Uuid::parse_str(stem).ok().map(|uuid| (uuid, false))
}

fn copy_missing_json_files(from: &Path, to: &Path) -> io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".json") || name.starts_with(".tmp-") {
            continue;
        }
        copy_file_if_missing(&entry.path(), &to.join(name.as_ref()))?;
    }
    Ok(())
}

fn copy_missing_files(from: &Path, to: &Path) -> io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".tmp-") {
            continue;
        }
        copy_file_if_missing(&entry.path(), &to.join(name.as_ref()))?;
    }
    Ok(())
}

fn copy_file_if_missing(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Ok(());
    }
    let bytes = fs::read(from)?;
    atomic_write(to, &bytes)
}

fn item_path(library_root: &Path, id: Uuid) -> PathBuf {
    library_root.join("items").join(format!("{id}.json"))
}

fn trash_dir_path(library_root: &Path) -> PathBuf {
    library_root.join("trash")
}

fn move_file(source: &Path, target: &Path) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(_) => {
            let bytes = fs::read(source)?;
            atomic_write(target, &bytes)?;
            remove_file_if_exists(source)
        }
    }
}

fn file_modified(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or_else(|_| SystemTime::now())
}

fn detect_image_ext(bytes: &[u8]) -> io::Result<&'static str> {
    let format = image::guess_format(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a supported image"))?;
    Ok(match format {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Gif => "gif",
        image::ImageFormat::WebP => "webp",
        image::ImageFormat::Bmp => "bmp",
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported image format",
            ));
        }
    })
}

fn seed_media_path(bytes: &[u8]) -> String {
    let ext = detect_image_ext(bytes).unwrap_or("png");
    format!("media/{}.{ext}", sha256_hex(bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn canonical_json(bookmark: &Bookmark) -> String {
    serde_json::to_string(bookmark).unwrap_or_default()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let temp = parent.join(format!(".tmp-{}", Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        // Best effort: persist the directory entry so the rename survives a crash.
        let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn remove_file_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Guard returned while this process owns the single-instance lock.
///
/// The OS releases the exclusive file lock automatically when the handle is
/// closed, including when the process crashes or is killed.
#[derive(Debug)]
pub struct InstanceLock {
    _file: fs::File,
}

/// Acquire the per-config-folder OS-level lock. The PID written to the lock
/// file is informational only; ownership is determined by the exclusive lock.
pub fn acquire_instance_lock(paths: &Paths) -> Result<InstanceLock, String> {
    fs::create_dir_all(&paths.config_dir).map_err(|error| {
        format!(
            "Couldn't create the config folder {}: {error}",
            paths.config_dir.display()
        )
    })?;
    let lock_path = paths.lock_file();
    let pid = std::process::id();
    let existed = lock_path.exists();
    let previous_pid = existed
        .then(|| fs::read_to_string(&lock_path).ok())
        .flatten()
        .and_then(|contents| contents.trim().parse::<u32>().ok());
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|error| {
            format!(
                "Couldn't open the instance lock {}: {error}",
                lock_path.display()
            )
        })?;

    match file.try_lock() {
        Ok(()) => {
            if existed {
                tracing::info!(
                    pid,
                    lock = %lock_path.display(),
                    previous_pid = ?previous_pid,
                    "found existing unlocked instance lock file; reclaiming it"
                );
            } else {
                tracing::info!(
                    pid,
                    lock = %lock_path.display(),
                    "created instance lock file"
                );
            }
        }
        Err(fs::TryLockError::WouldBlock) => {
            let existing = fs::read_to_string(&lock_path).unwrap_or_default();
            let message = match existing.trim().parse::<u32>().ok() {
                Some(existing_pid) => format!(
                    "Another bkmrk window is already running (PID {existing_pid}). Close it first."
                ),
                None => String::from("Another bkmrk window is already running. Close it first."),
            };
            return Err(message);
        }
        Err(fs::TryLockError::Error(error)) => {
            return Err(format!(
                "Couldn't acquire the instance lock {}: {error}",
                lock_path.display()
            ));
        }
    }

    let write_result = (|| -> io::Result<()> {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(format!("{pid}\n").as_bytes())?;
        file.sync_all()
    })();
    if let Err(error) = write_result {
        return Err(format!(
            "Couldn't write the instance lock {}: {error}",
            lock_path.display()
        ));
    }
    Ok(InstanceLock { _file: file })
}

fn now_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::bookmark::{CURRENT_SCHEMA_VERSION, Kind};
    use crate::core::sample;

    fn temp_paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let paths = Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        (dir, paths)
    }

    fn tiny_png() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([240, 180, 40, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn older_settings_files_default_the_sidebar_and_library_path() {
        let settings: Settings = serde_json::from_str(r#"{"theme":"Light"}"#).unwrap();
        assert_eq!(settings.theme, "Light");
        assert_eq!(settings.theme_id, None);
        assert_eq!(
            theme::resolve_index(settings.theme_id, &settings.theme),
            ThemeId::Light.index()
        );
        assert!(!settings.sidebar_collapsed);
        assert_eq!(settings.sidebar_style, SidebarStyle::Attached);
        assert_eq!(settings.library_path, None);
        assert!(settings.auto_previews);
        assert!(!settings.hide_restricted_in_all);
        assert_eq!(settings.corner_radius, tokens::DEFAULT_CORNER_RADIUS);
        assert_eq!(settings.image_fit, ImageFit::Cover);
        assert!(settings.check_for_updates);
        assert_eq!(settings.cache_max_bytes, None);
        assert_eq!(settings.media_max_bytes, None);
        let policy = CleanupPolicy::from_settings(&settings);
        assert_eq!(policy.cache_max_bytes, None);
        assert_eq!(policy.media_max_bytes, None);
        let capped: Settings = serde_json::from_str(
            r#"{"theme":"Light","auto_previews":false,"hide_restricted_in_all":true,"cache_max_bytes":2048,"media_max_bytes":4096}"#,
        )
        .unwrap();
        assert!(!capped.auto_previews);
        assert!(capped.hide_restricted_in_all);
        let policy = CleanupPolicy::from_settings(&capped);
        assert_eq!(policy.cache_max_bytes, Some(2048));
        assert_eq!(policy.media_max_bytes, Some(4096));
    }

    #[test]
    fn log_level_defaults_info_and_persists_choices() {
        let old_settings: Settings = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert_eq!(old_settings.log_level, LogLevel::Info);
        assert_eq!(Settings::default().log_level, LogLevel::Info);

        let debug: Settings =
            serde_json::from_str(r#"{"theme":"Dark","log_level":"debug"}"#).unwrap();
        assert_eq!(debug.log_level, LogLevel::Debug);
        assert_eq!(
            LogLevel::Debug.level_filter(),
            tracing::level_filters::LevelFilter::DEBUG
        );
        assert_eq!(
            LogLevel::Error.level_filter(),
            tracing::level_filters::LevelFilter::ERROR
        );

        let (_dir, paths) = temp_paths();
        assert_eq!(load_log_level(&paths), LogLevel::Info);
        save_settings(&paths, &debug).unwrap();
        assert_eq!(load_settings(&paths).unwrap().log_level, LogLevel::Debug);
        assert_eq!(load_log_level(&paths), LogLevel::Debug);
    }

    #[test]
    fn sidebar_style_defaults_attached_and_persists_detached() {
        let old_settings: Settings = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert_eq!(old_settings.sidebar_style, SidebarStyle::Attached);

        let detached: Settings =
            serde_json::from_str(r#"{"theme":"Dark","sidebar_style":"detached"}"#).unwrap();
        assert_eq!(detached.sidebar_style, SidebarStyle::Detached);
        assert_eq!(Settings::default().sidebar_style, SidebarStyle::Attached);

        let (_dir, paths) = temp_paths();
        save_settings(&paths, &detached).unwrap();
        assert_eq!(
            load_settings(&paths).unwrap().sidebar_style,
            SidebarStyle::Detached
        );
    }

    #[test]
    fn corner_radius_defaults_scales_and_migrates_legacy_bool() {
        let old_settings: Settings = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert_eq!(old_settings.corner_radius, tokens::DEFAULT_CORNER_RADIUS);
        assert_eq!(
            Settings::default().corner_radius,
            tokens::DEFAULT_CORNER_RADIUS
        );

        let square: Settings =
            serde_json::from_str(r#"{"theme":"Dark","rounded_corners":false}"#).unwrap();
        assert_eq!(square.corner_radius, 0);
        let legacy_rounded: Settings =
            serde_json::from_str(r#"{"theme":"Dark","rounded_corners":true}"#).unwrap();
        assert_eq!(legacy_rounded.corner_radius, tokens::DEFAULT_CORNER_RADIUS);

        let partial: Settings =
            serde_json::from_str(r#"{"theme":"Dark","corner_radius":9}"#).unwrap();
        assert_eq!(partial.corner_radius, 9);
        let clamped: Settings =
            serde_json::from_str(r#"{"theme":"Dark","corner_radius":250}"#).unwrap();
        assert_eq!(clamped.corner_radius, tokens::MAX_CORNER_RADIUS);

        let serialized = serde_json::to_value(&partial).unwrap();
        assert_eq!(serialized["corner_radius"], 9);
        assert!(serialized.get("rounded_corners").is_none());

        let (_dir, paths) = temp_paths();
        save_settings(&paths, &partial).unwrap();
        assert_eq!(load_settings(&paths).unwrap().corner_radius, 9);
        save_settings(&paths, &square).unwrap();
        assert_eq!(load_settings(&paths).unwrap().corner_radius, 0);
    }

    #[test]
    fn image_fit_defaults_cover_and_persists_contain() {
        let old_settings: Settings = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert_eq!(old_settings.image_fit, ImageFit::Cover);
        assert_eq!(Settings::default().image_fit, ImageFit::Cover);

        let contained: Settings =
            serde_json::from_str(r#"{"theme":"Dark","image_fit":"contain"}"#).unwrap();
        assert_eq!(contained.image_fit, ImageFit::Contain);
        assert_eq!(ImageFit::Contain.label(), "Contain");

        let (_dir, paths) = temp_paths();
        save_settings(&paths, &contained).unwrap();
        assert_eq!(load_settings(&paths).unwrap().image_fit, ImageFit::Contain);
    }

    #[test]
    fn update_checks_default_on_and_can_be_disabled() {
        let old_settings: Settings = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert!(old_settings.check_for_updates);

        let disabled: Settings =
            serde_json::from_str(r#"{"theme":"Dark","check_for_updates":false}"#).unwrap();
        assert!(!disabled.check_for_updates);
        assert!(Settings::default().check_for_updates);

        let (_dir, paths) = temp_paths();
        save_settings(&paths, &disabled).unwrap();
        assert!(!load_settings(&paths).unwrap().check_for_updates);
    }

    #[test]
    fn settings_and_state_use_the_config_folder() {
        let (_dir, paths) = temp_paths();
        let settings = Settings {
            theme_id: Some(ThemeId::Light),
            theme: String::from("Light"),
            sidebar_collapsed: true,
            library_path: Some(paths.library.clone()),
            ..Settings::default()
        };
        save_settings(&paths, &settings).unwrap();
        assert!(paths.config_dir.join("settings.json").exists());
        assert_eq!(
            load_settings(&paths).unwrap().library_path,
            Some(paths.library.clone())
        );
        let saved = Settings {
            hide_restricted_in_all: true,
            ..Settings::default()
        };
        save_settings(&paths, &saved).unwrap();
        assert!(load_settings(&paths).unwrap().hide_restricted_in_all);

        let state = load_or_create_state(&paths).unwrap();
        assert!(!state.device_id.is_empty());
        assert!(paths.config_dir.join("state.json").exists());
        assert!(load_or_create_state(&paths).unwrap().device_id == state.device_id);
    }

    #[test]
    fn brand_new_libraries_seed_once_and_empty_libraries_stay_empty() {
        let (_dir, paths) = temp_paths();
        let (library, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(library.bookmarks.len(), 8);
        let item_files = fs::read_dir(paths.library.join("items")).unwrap().count();
        assert_eq!(item_files, 8);
        let seed_names: Vec<String> = fs::read_dir(paths.library.join("media"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(seed_names.len(), 4);
        assert!(
            seed_names
                .iter()
                .all(|name| name.ends_with(".png") && name.len() == 68)
        );
        for bookmark in &library.bookmarks {
            if let Some(local) = &bookmark.local_image {
                assert!(paths.library.join(local).exists());
            }
        }

        for bookmark in &library.bookmarks {
            fs::remove_file(item_path(&paths.library, bookmark.id)).unwrap();
        }
        let (reloaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert!(reloaded.bookmarks.is_empty());
    }

    #[test]
    fn loading_a_library_with_a_user_bookmark_trashes_starters() {
        let (_dir, paths) = temp_paths();
        let (mut library, note) = load_or_seed(&paths);
        assert!(note.is_none());
        let saved = library.add_url("https://example.com/mine").unwrap();
        save_bookmark(&paths.library, &saved).unwrap();

        let (loaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(loaded.bookmarks.len(), 1);
        assert_eq!(loaded.bookmarks[0].id, saved.id);
        assert_eq!(loaded.starter_count(), 0);
        assert_eq!(
            fs::read_dir(paths.library.join("items")).unwrap().count(),
            1
        );
        let (trash, note) = load_trash(&paths.library);
        assert!(note.is_none());
        assert_eq!(trash.len(), 8);
    }

    #[test]
    fn saving_and_trashing_touch_one_item_file() {
        let (_dir, paths) = temp_paths();
        let mut library = sample::starter(|name| format!("media/{name}"));
        let bookmark = library.add_url("https://example.com/one").unwrap();
        save_bookmark(&paths.library, &bookmark).unwrap();
        let other = library.add_url("https://example.com/two").unwrap();
        save_bookmark(&paths.library, &other).unwrap();
        assert!(item_path(&paths.library, bookmark.id).exists());

        move_to_trash(&paths.library, bookmark.id).unwrap();
        assert!(!item_path(&paths.library, bookmark.id).exists());
        assert!(item_path(&paths.library, other.id).exists());

        let (loaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(loaded.bookmarks.len(), 1);
        assert_eq!(loaded.bookmarks[0].id, other.id);
    }

    #[test]
    fn old_items_default_schema_and_preserve_unknown_fields_through_edits() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(paths.library.join("items")).unwrap();
        let id = Uuid::new_v4();
        let path = item_path(&paths.library, id);
        let future = serde_json::json!({"nested": [1, 2, 3], "flag": true});
        let raw = serde_json::json!({
            "id": id,
            "url": "https://example.com/notes",
            "kind": "link",
            "title": "Old bookmark",
            "description": "Old description",
            "site": "Example",
            "created_at": "2026-01-01T00:00:00.000Z",
            "future_object": future,
            "future_flag": true
        });
        fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();

        let (mut library, note) = load_or_seed(&paths);
        assert!(note.is_none());
        let bookmark = &library.bookmarks[0];
        assert_eq!(bookmark.schema_version, 1);
        assert!(!bookmark.is_read_only());
        assert_eq!(
            bookmark.position,
            fractional_index::FractionalIndex::default()
        );
        assert_eq!(bookmark.position_updated_at, "2026-01-01T00:00:00.000Z");
        assert_eq!(bookmark.extra.get("future_object"), Some(&future));
        assert_eq!(
            bookmark.extra.get("future_flag"),
            Some(&serde_json::json!(true))
        );

        assert!(library.set_favorite(id, true));
        let updated = library.find(id).unwrap().clone();
        save_bookmark(&paths.library, &updated).unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["schema_version"], 1);
        assert_eq!(saved["favorite"], true);
        assert_eq!(saved["position"], "80");
        assert_eq!(saved["position_updated_at"], "2026-01-01T00:00:00.000Z");
        assert_eq!(saved["future_object"], future);
        assert_eq!(saved["future_flag"], true);

        let (reloaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(
            reloaded.find(id).unwrap().extra.get("future_object"),
            Some(&future)
        );
    }

    #[test]
    fn conflicts_keep_the_winning_schema_and_unknown_fields() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let base = library.add_url("https://example.com/notes").unwrap();

        let mut older = base.clone();
        older.title = String::from("Older");
        older.updated_at = String::from("2026-01-01T00:00:00.000Z");
        older
            .extra
            .insert(String::from("old_only"), serde_json::json!("left"));
        save_bookmark(&paths.library, &older).unwrap();

        let mut newer = base.clone();
        newer.title = String::from("Newer");
        newer.updated_at = String::from("2026-02-01T00:00:00.000Z");
        newer.schema_version = CURRENT_SCHEMA_VERSION + 1;
        newer.extra.insert(
            String::from("future"),
            serde_json::json!({"nested": [1, 2, 3]}),
        );
        let conflict_name = format!("{}.sync-conflict-20260202-120000-ABCDEF.json", base.id);
        fs::write(
            paths.library.join("items").join(&conflict_name),
            serde_json::to_vec(&newer).unwrap(),
        )
        .unwrap();

        let (loaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(loaded.bookmarks.len(), 1);
        let merged = &loaded.bookmarks[0];
        assert_eq!(merged.title, "Newer");
        assert_eq!(merged.schema_version, CURRENT_SCHEMA_VERSION + 1);
        assert!(merged.is_read_only());
        assert_eq!(
            merged.extra.get("future"),
            Some(&serde_json::json!({"nested": [1, 2, 3]}))
        );
        assert!(!merged.extra.contains_key("old_only"));

        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(item_path(&paths.library, base.id)).unwrap())
                .unwrap();
        assert_eq!(saved["schema_version"], CURRENT_SCHEMA_VERSION + 1);
        assert_eq!(saved["future"], serde_json::json!({"nested": [1, 2, 3]}));
        assert!(saved.get("old_only").is_none());
    }

    #[test]
    fn local_media_is_content_addressed_and_deduplicated() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(&paths.library).unwrap();
        let png = tiny_png();
        let first = store_media_bytes(&paths.library, &png).unwrap();
        let second = store_media_bytes(&paths.library, &png).unwrap();
        assert_eq!(first, second);
        assert!(first.starts_with("media/"));
        assert!(first.ends_with(".png"));
        assert!(paths.library.join(&first).exists());

        let source_dir = _dir.path().join("source");
        fs::create_dir_all(&source_dir).unwrap();
        let source = source_dir.join("photo.png");
        fs::write(&source, &png).unwrap();
        assert_eq!(import_media(&paths.library, &source).unwrap(), first);
    }

    #[test]
    fn conflicts_merge_newer_fields_tags_and_missing_canonical() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(paths.library.join("items")).unwrap();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();

        let mut older = bookmark.clone();
        older.title = String::from("Older");
        older.tags = vec![String::from("zeta"), String::from("alpha")];
        older.updated_at = String::from("2026-01-01T00:00:00.000Z");
        save_bookmark(&paths.library, &older).unwrap();

        let mut newer = bookmark.clone();
        newer.title = String::from("Newer");
        newer.tags = vec![String::from("beta"), String::from("alpha")];
        newer.updated_at = String::from("2026-02-01T00:00:00.000Z");
        let conflict_name = format!("{}.sync-conflict-20260202-120000-ABCDEF.json", bookmark.id);
        fs::write(
            paths.library.join("items").join(&conflict_name),
            serde_json::to_vec(&newer).unwrap(),
        )
        .unwrap();

        let (loaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(loaded.bookmarks.len(), 1);
        assert_eq!(loaded.bookmarks[0].title, "Newer");
        assert_eq!(
            loaded.bookmarks[0].tags,
            vec![
                String::from("alpha"),
                String::from("beta"),
                String::from("zeta")
            ]
        );
        assert!(!paths.library.join("items").join(conflict_name).exists());
        let canonical =
            read_bookmark(&item_path(&paths.library, bookmark.id), bookmark.id).unwrap();
        assert_eq!(canonical.title, "Newer");
    }

    #[test]
    fn conflict_without_canonical_is_promoted_and_malformed_items_are_isolated() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(paths.library.join("items")).unwrap();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        let conflict_name = format!("{}.json.sync-conflict-20260202-120000.json", bookmark.id);
        fs::write(
            paths.library.join("items").join(&conflict_name),
            serde_json::to_vec(&bookmark).unwrap(),
        )
        .unwrap();
        let broken = paths
            .library
            .join("items")
            .join(format!("{}.json", Uuid::new_v4()));
        fs::write(&broken, b"{not json").unwrap();

        let (loaded, note) = load_or_seed(&paths);
        assert!(note.is_some());
        assert_eq!(loaded.bookmarks.len(), 1);
        assert!(item_path(&paths.library, bookmark.id).exists());
        assert!(!paths.library.join("items").join(conflict_name).exists());
        assert!(broken.exists());
    }

    #[test]
    fn trash_moves_json_unchanged_and_restores_it() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        let id = bookmark.id;
        save_bookmark(&paths.library, &bookmark).unwrap();
        let original_bytes = fs::read(item_path(&paths.library, id)).unwrap();

        move_to_trash(&paths.library, id).unwrap();
        assert!(!item_path(&paths.library, id).exists());
        let trashed_path = paths.library.join("trash").join(format!("{id}.json"));
        assert_eq!(fs::read(&trashed_path).unwrap(), original_bytes);

        let (trash, note) = load_trash(&paths.library);
        assert!(note.is_none());
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0].bookmark.id, id);
        assert_eq!(trash[0].bookmark.title, bookmark.title);

        let restored = restore_from_trash(&paths.library, id).unwrap().unwrap();
        assert_eq!(restored.id, id);
        assert!(item_path(&paths.library, id).exists());
        assert!(!trashed_path.exists());
        let (trash, _) = load_trash(&paths.library);
        assert!(trash.is_empty());
    }

    #[test]
    fn trash_resolves_conflicts_without_dropping_entries() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        let id = bookmark.id;
        fs::create_dir_all(paths.library.join("trash")).unwrap();

        let mut older = bookmark.clone();
        older.title = String::from("Older");
        older.tags = vec![String::from("zeta")];
        older.updated_at = String::from("2026-01-01T00:00:00.000Z");
        fs::write(
            paths.library.join("trash").join(format!("{id}.json")),
            serde_json::to_vec(&older).unwrap(),
        )
        .unwrap();

        let mut newer = bookmark.clone();
        newer.title = String::from("Newer");
        newer.tags = vec![String::from("alpha")];
        newer.updated_at = String::from("2026-02-01T00:00:00.000Z");
        newer
            .extra
            .insert(String::from("future"), serde_json::json!({"kept": true}));
        let conflict_name = format!("{id}.sync-conflict-20260202-120000-ABCDEF.json");
        fs::write(
            paths.library.join("trash").join(&conflict_name),
            serde_json::to_vec(&newer).unwrap(),
        )
        .unwrap();

        let other = library.add_url("https://example.com/other").unwrap();
        fs::write(
            paths
                .library
                .join("trash")
                .join(format!("{}.json", other.id)),
            serde_json::to_vec(&other).unwrap(),
        )
        .unwrap();

        let (trash, note) = load_trash(&paths.library);
        assert!(note.is_none());
        assert_eq!(trash.len(), 2);
        let merged = trash
            .iter()
            .find(|item| item.bookmark.id == id)
            .expect("merged trash entry should remain");
        assert_eq!(merged.bookmark.title, "Newer");
        assert_eq!(
            merged.bookmark.tags,
            vec![String::from("alpha"), String::from("zeta")]
        );
        assert_eq!(
            merged.bookmark.extra.get("future"),
            Some(&serde_json::json!({"kept": true}))
        );
        assert!(!paths.library.join("trash").join(conflict_name).exists());
        assert!(trash.iter().any(|item| item.bookmark.id == other.id));
    }

    #[test]
    fn trash_conflict_without_canonical_is_promoted() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        fs::create_dir_all(paths.library.join("trash")).unwrap();
        let conflict_name = format!(
            "{}.json.sync-conflict-20260202-120000-ABCDEF.json",
            bookmark.id
        );
        fs::write(
            paths.library.join("trash").join(&conflict_name),
            serde_json::to_vec(&bookmark).unwrap(),
        )
        .unwrap();

        let (trash, note) = load_trash(&paths.library);
        assert!(note.is_none());
        assert_eq!(trash.len(), 1);
        assert!(
            paths
                .library
                .join("trash")
                .join(format!("{}.json", bookmark.id))
                .exists()
        );
        assert!(!paths.library.join("trash").join(conflict_name).exists());
    }

    #[test]
    fn empty_trash_keeps_read_only_newer_schema_items() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let writable = library.add_url("https://example.com/writable").unwrap();
        let mut future = library.add_url("https://example.com/future").unwrap();
        future.schema_version = CURRENT_SCHEMA_VERSION + 1;
        save_bookmark(&paths.library, &writable).unwrap();
        save_bookmark(&paths.library, &future).unwrap();
        move_to_trash(&paths.library, writable.id).unwrap();

        fs::create_dir_all(paths.library.join("trash")).unwrap();
        fs::write(
            paths
                .library
                .join("trash")
                .join(format!("{}.json", future.id)),
            serde_json::to_vec(&future).unwrap(),
        )
        .unwrap();
        assert!(delete_trash_item(&paths.library, future.id).is_err());
        assert!(move_to_trash(&paths.library, future.id).is_err());

        let removed = empty_trash(&paths.library).unwrap();
        assert_eq!(removed, 1);
        let (trash, note) = load_trash(&paths.library);
        assert!(note.is_none());
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0].bookmark.id, future.id);
        assert!(!delete_trash_item(&paths.library, writable.id).unwrap());
    }

    #[test]
    fn trash_references_protect_media_until_permanent_deletion() {
        let (_dir, paths) = temp_paths();
        let png = tiny_png();
        let media = store_media_bytes(&paths.library, &png).unwrap();
        let mut library = Library::new();
        let bookmark = library.add_local_image(&media, "photo.png");
        save_bookmark(&paths.library, &bookmark).unwrap();
        move_to_trash(&paths.library, bookmark.id).unwrap();

        let media_path = paths.library.join(&media);
        let old_time = SystemTime::now() - Duration::from_secs(10 * 24 * 60 * 60);
        fs::File::options()
            .write(true)
            .open(&media_path)
            .unwrap()
            .set_modified(old_time)
            .unwrap();

        let (trash, note) = load_trash(&paths.library);
        assert!(note.is_none());
        let mut library = Library::new();
        assert!(run_startup_cleanup(&paths, &library, &trash).is_none());
        assert!(media_path.exists());

        assert!(delete_trash_item(&paths.library, bookmark.id).unwrap());
        library.bookmarks.clear();

        // Once the trash reference is gone, the normal 7-day grace period applies:
        // young media stays, and old media is removed by cleanup.
        fs::File::options()
            .write(true)
            .open(&media_path)
            .unwrap()
            .set_modified(SystemTime::now())
            .unwrap();
        assert!(run_startup_cleanup(&paths, &library, &[]).is_none());
        assert!(media_path.exists());
        fs::File::options()
            .write(true)
            .open(&media_path)
            .unwrap()
            .set_modified(old_time)
            .unwrap();
        assert!(run_startup_cleanup(&paths, &library, &[]).is_none());
        assert!(!media_path.exists());
    }

    #[test]
    fn cleanup_keeps_referenced_and_young_files_and_removes_old_orphans() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(paths.library.join("media")).unwrap();
        fs::create_dir_all(&paths.cache_dir).unwrap();
        let png = tiny_png();
        let referenced = store_media_bytes(&paths.library, &png).unwrap();
        let old_orphan = paths.library.join("media").join("old-orphan.png");
        let young_orphan = paths.library.join("media").join("young-orphan.png");
        fs::write(&old_orphan, &png).unwrap();
        fs::write(&young_orphan, &png).unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(10 * 24 * 60 * 60);
        fs::File::options()
            .write(true)
            .open(&old_orphan)
            .unwrap()
            .set_modified(old_time)
            .unwrap();

        let mut library = Library::new();
        library.bookmarks.push(Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: Uuid::new_v4(),
            url: referenced.clone(),
            kind: Kind::Image,
            title: String::from("Photo"),
            description: String::new(),
            notes: String::new(),
            site: String::from("Local file"),
            author: None,
            handle: None,
            image_url: None,
            local_image: Some(referenced.clone()),
            preview_hash: Some(String::from("kept.png")),
            tags: Vec::new(),
            favorite: false,
            position: fractional_index::FractionalIndex::default(),
            created_at: String::from("2026-01-01T00:00:00.000Z"),
            updated_at: String::from("2026-01-01T00:00:00.000Z"),
            position_updated_at: String::from("2026-01-01T00:00:00.000Z"),
            published_at: None,
            meta: None,
            stats: None,
            enriched: true,
            enrich_status: Some(crate::core::bookmark::EnrichStatus::Done),
            title_is_custom: false,
            starter: false,
            extra: BTreeMap::new(),
        });
        fs::write(paths.cache_dir.join("kept.png"), &png).unwrap();
        fs::write(paths.cache_dir.join("orphan.png"), &png).unwrap();
        fs::write(paths.cache_dir.join(".tmp-stale"), &png).unwrap();
        fs::write(paths.cache_dir.join("bkmrk.log.2026-12-25"), b"log").unwrap();

        assert!(run_startup_cleanup(&paths, &library, &[]).is_none());
        assert!(paths.library.join(&referenced).exists());
        assert!(!old_orphan.exists());
        assert!(young_orphan.exists());
        assert!(paths.cache_dir.join("kept.png").exists());
        assert!(!paths.cache_dir.join("orphan.png").exists());
        assert!(!paths.cache_dir.join(".tmp-stale").exists());
        assert!(paths.cache_dir.join("bkmrk.log.2026-12-25").exists());

        let state = load_or_create_state(&paths).unwrap();
        assert!(state.last_cache_cleanup.is_some());
        assert!(state.last_media_cleanup.is_some());
    }

    #[test]
    fn cache_cap_keeps_referenced_files_and_trims_lru_orphans() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(&paths.cache_dir).unwrap();
        let mut library = Library::new();
        library.bookmarks.push(Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: Uuid::new_v4(),
            url: String::from("https://example.com/photo"),
            kind: Kind::Link,
            title: String::from("Photo"),
            description: String::new(),
            notes: String::new(),
            site: String::from("Example"),
            author: None,
            handle: None,
            image_url: None,
            local_image: None,
            preview_hash: Some(String::from("kept.png")),
            tags: Vec::new(),
            favorite: false,
            position: fractional_index::FractionalIndex::default(),
            created_at: String::from("2026-01-01T00:00:00.000Z"),
            updated_at: String::from("2026-01-01T00:00:00.000Z"),
            position_updated_at: String::from("2026-01-01T00:00:00.000Z"),
            published_at: None,
            meta: None,
            stats: None,
            enriched: true,
            enrich_status: Some(crate::core::bookmark::EnrichStatus::Done),
            title_is_custom: false,
            starter: false,
            extra: BTreeMap::new(),
        });
        let kept = paths.cache_dir.join("kept.png");
        let old_orphan = paths.cache_dir.join("old-orphan.png");
        let young_orphan = paths.cache_dir.join("young-orphan.png");
        fs::write(&kept, vec![b'k'; 100]).unwrap();
        fs::write(&old_orphan, vec![b'o'; 100]).unwrap();
        fs::write(&young_orphan, vec![b'y'; 100]).unwrap();
        fs::write(paths.cache_dir.join(".tmp-stale"), vec![b't'; 100]).unwrap();
        fs::write(
            paths.cache_dir.join("bkmrk.log.2026-12-25"),
            vec![b'l'; 400],
        )
        .unwrap();
        let now = SystemTime::now();
        for (path, age_days) in [(&kept, 10), (&old_orphan, 9), (&young_orphan, 1)] {
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(now - Duration::from_secs(age_days * 24 * 60 * 60))
                .unwrap();
        }

        let removed = cleanup_cache_with_limit(&paths, &library, &[], Some(200)).unwrap();
        assert_eq!(removed, 2, "stale temp file and oldest orphan");
        assert!(kept.exists(), "referenced cache files are never evicted");
        assert!(
            !old_orphan.exists(),
            "oldest orphan should be evicted first"
        );
        assert!(young_orphan.exists(), "newer orphan fits under the cap");
        assert!(!paths.cache_dir.join(".tmp-stale").exists());
        assert!(paths.cache_dir.join("bkmrk.log.2026-12-25").exists());
    }

    #[test]
    fn media_cap_respects_grace_and_referenced_files() {
        let (_dir, paths) = temp_paths();
        let media_dir = paths.library.join("media");
        fs::create_dir_all(&media_dir).unwrap();
        let mut library = Library::new();
        library.bookmarks.push(Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: Uuid::new_v4(),
            url: String::from("media/kept.png"),
            kind: Kind::Image,
            title: String::from("Photo"),
            description: String::new(),
            notes: String::new(),
            site: String::from("Local file"),
            author: None,
            handle: None,
            image_url: None,
            local_image: Some(String::from("media/kept.png")),
            preview_hash: None,
            tags: Vec::new(),
            favorite: false,
            position: fractional_index::FractionalIndex::default(),
            created_at: String::from("2026-01-01T00:00:00.000Z"),
            updated_at: String::from("2026-01-01T00:00:00.000Z"),
            position_updated_at: String::from("2026-01-01T00:00:00.000Z"),
            published_at: None,
            meta: None,
            stats: None,
            enriched: true,
            enrich_status: None,
            title_is_custom: false,
            starter: false,
            extra: BTreeMap::new(),
        });
        let kept = media_dir.join("kept.png");
        let old_a = media_dir.join("old-a.png");
        let old_b = media_dir.join("old-b.png");
        let young = media_dir.join("young.png");
        for path in [&kept, &old_a, &old_b, &young] {
            fs::write(path, vec![b'm'; 100]).unwrap();
        }
        fs::write(media_dir.join(".tmp-stale"), vec![b't'; 100]).unwrap();
        let now = SystemTime::now();
        for (path, age_days) in [(&kept, 10), (&old_a, 9), (&old_b, 8)] {
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(now - Duration::from_secs(age_days * 24 * 60 * 60))
                .unwrap();
        }

        let removed =
            cleanup_media_with_limit(&paths.library, &library, &[], MEDIA_GRACE, Some(300))
                .unwrap();
        assert_eq!(removed, 2, "stale temp file and oldest old orphan");
        assert!(kept.exists(), "referenced media is never evicted");
        assert!(!old_a.exists(), "oldest evictable orphan should go first");
        assert!(old_b.exists(), "newer old orphan fits once under the cap");
        assert!(
            young.exists(),
            "media inside the grace period is never evicted"
        );
        assert!(!media_dir.join(".tmp-stale").exists());

        let removed =
            cleanup_media_with_limit(&paths.library, &library, &[], MEDIA_GRACE, Some(200))
                .unwrap();
        assert_eq!(removed, 1);
        assert!(kept.exists());
        assert!(
            !old_b.exists(),
            "the cap still applies to the remaining old orphan"
        );
        assert!(young.exists());
    }

    #[test]
    fn settings_backup_is_written_and_used_when_primary_is_corrupt() {
        let (_dir, paths) = temp_paths();
        let first = Settings {
            theme_id: Some(ThemeId::Light),
            theme: String::from("Light"),
            sidebar_collapsed: true,
            library_path: Some(paths.library.clone()),
            ..Settings::default()
        };
        save_settings(&paths, &first).unwrap();
        let second = Settings {
            theme_id: Some(ThemeId::Dark),
            theme: String::from("Dark"),
            sidebar_collapsed: false,
            library_path: None,
            ..Settings::default()
        };
        save_settings(&paths, &second).unwrap();
        assert!(paths.settings_backup().exists());
        let backup: Settings =
            serde_json::from_str(&fs::read_to_string(paths.settings_backup()).unwrap()).unwrap();
        assert_eq!(backup.theme, "Light");
        assert_eq!(backup.theme_id, Some(ThemeId::Light));
        assert_eq!(backup.library_path, first.library_path);

        fs::write(&paths.settings, b"{broken").unwrap();
        let (loaded, note) = load_settings_with_note(&paths);
        assert_eq!(loaded.theme, "Light");
        assert_eq!(loaded.library_path, first.library_path);
        assert!(note.unwrap().contains("settings.json.bak"));
        assert_eq!(load_settings(&paths).unwrap().theme, "Light");

        fs::write(paths.settings_backup(), b"{also broken").unwrap();
        let (loaded, note) = load_settings_with_note(&paths);
        assert_eq!(loaded.theme, Settings::default().theme);
        assert!(note.unwrap().contains("defaults"));
    }

    #[test]
    fn malformed_items_are_quarantined_and_cleanup_is_skipped() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let valid = library.add_url("https://example.com/valid").unwrap();
        save_bookmark(&paths.library, &valid).unwrap();
        let broken_id = Uuid::new_v4();
        let broken_path = item_path(&paths.library, broken_id);
        fs::write(&broken_path, b"{not json").unwrap();

        fs::create_dir_all(paths.library.join("media")).unwrap();
        fs::create_dir_all(&paths.cache_dir).unwrap();
        let png = tiny_png();
        let media_orphan = paths.library.join("media").join("old-orphan.png");
        let cache_orphan = paths.cache_dir.join("orphan.png");
        fs::write(&media_orphan, &png).unwrap();
        fs::write(&cache_orphan, &png).unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(10 * 24 * 60 * 60);
        fs::File::options()
            .write(true)
            .open(&media_orphan)
            .unwrap()
            .set_modified(old_time)
            .unwrap();

        let (loaded, load_note) = load_or_seed(&paths);
        assert!(load_note.is_some());
        let (trash, _) = load_trash(&paths.library);
        let cleanup_note =
            run_startup_cleanup(&paths, &loaded, &trash).expect("quarantine should be noted");
        assert!(cleanup_note.contains("invalid"));
        assert!(!broken_path.exists());
        let invalid_path = paths
            .library
            .join("items")
            .join(format!("{broken_id}.json.invalid"));
        assert!(invalid_path.exists());
        assert!(media_orphan.exists());
        assert!(cache_orphan.exists());
        let state = load_or_create_state(&paths).unwrap();
        assert!(state.last_cache_cleanup.is_none());
        assert!(state.last_media_cleanup.is_none());

        assert!(run_startup_cleanup(&paths, &loaded, &trash).is_none());
        assert!(!media_orphan.exists());
        assert!(!cache_orphan.exists());
    }

    #[test]
    fn save_time_conflicts_merge_disk_and_memory() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        save_bookmark(&paths.library, &bookmark).unwrap();
        let (loaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        let mut memory = loaded.find(bookmark.id).unwrap().clone();
        let baseline = bookmark_hash(&memory);

        let mut disk = memory.clone();
        disk.title = String::from("Disk title");
        disk.tags = vec![String::from("disk")];
        disk.updated_at = String::from("2026-02-01T00:00:00.000Z");
        save_bookmark(&paths.library, &disk).unwrap();

        memory.title = String::from("Local title");
        memory.tags = vec![String::from("local")];
        memory.favorite = true;
        memory.updated_at = String::from("2026-03-01T00:00:00.000Z");
        let outcome = save_bookmark_checked(&paths.library, &memory, Some(&baseline)).unwrap();
        assert!(outcome.merged_from_disk);
        assert_eq!(outcome.bookmark.title, "Local title");
        assert!(outcome.bookmark.favorite);
        assert_eq!(outcome.bookmark.tags, vec!["disk", "local"]);
        let on_disk = read_bookmark(&item_path(&paths.library, bookmark.id), bookmark.id).unwrap();
        assert_eq!(on_disk, outcome.bookmark);

        let mut clean = outcome.bookmark.clone();
        clean.favorite = false;
        clean.updated_at = String::from("2026-04-01T00:00:00.000Z");
        let next =
            save_bookmark_checked(&paths.library, &clean, Some(&bookmark_hash(&on_disk))).unwrap();
        assert!(!next.merged_from_disk);
        assert!(!next.bookmark.favorite);

        let baseline = bookmark_hash(&next.bookmark);
        let mut local = next.bookmark.clone();
        local.title = String::from("Stale local");
        local.tags = vec![String::from("zeta")];
        local.updated_at = String::from("2026-01-01T00:00:00.000Z");
        let mut newer_disk = next.bookmark.clone();
        newer_disk.title = String::from("Disk newer");
        newer_disk.tags = vec![String::from("alpha")];
        newer_disk.updated_at = String::from("2026-05-01T00:00:00.000Z");
        save_bookmark(&paths.library, &newer_disk).unwrap();

        let merged = save_bookmark_checked(&paths.library, &local, Some(&baseline)).unwrap();
        assert!(merged.merged_from_disk);
        assert_eq!(merged.bookmark.title, "Disk newer");
        assert_eq!(merged.bookmark.tags, vec!["alpha", "zeta"]);
    }

    #[test]
    fn save_time_conflicts_merge_position_changes_separately_from_content() {
        use fractional_index::FractionalIndex as Pos;

        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        save_bookmark(&paths.library, &bookmark).unwrap();
        let baseline = bookmark_hash(&bookmark);

        let mut disk = bookmark.clone();
        disk.title = String::from("Disk title");
        disk.updated_at = String::from("2026-01-01T00:00:00.000Z");
        disk.position = Pos::from_string("8180").unwrap();
        disk.position_updated_at = String::from("2026-04-01T00:00:00.000Z");
        save_bookmark(&paths.library, &disk).unwrap();

        let mut memory = bookmark;
        memory.title = String::from("Local title");
        memory.updated_at = String::from("2026-03-01T00:00:00.000Z");
        memory.position = Pos::from_string("7f80").unwrap();
        memory.position_updated_at = String::from("2026-02-01T00:00:00.000Z");

        let outcome = save_bookmark_checked(&paths.library, &memory, Some(&baseline)).unwrap();
        assert!(outcome.merged_from_disk);
        assert_eq!(outcome.bookmark.title, "Local title");
        assert_eq!(outcome.bookmark.position, Pos::from_string("8180").unwrap());
        assert_eq!(
            outcome.bookmark.position_updated_at,
            "2026-04-01T00:00:00.000Z"
        );
        assert_eq!(outcome.bookmark.updated_at, "2026-03-01T00:00:00.000Z");
    }

    #[test]
    fn import_media_rejects_files_over_64_mib_before_reading() {
        let (_dir, paths) = temp_paths();
        let source = _dir.path().join("huge.png");
        let file = fs::File::create(&source).unwrap();
        file.set_len(MAX_LOCAL_IMAGE_BYTES + 1).unwrap();
        let error = import_media(&paths.library, &source).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("maximum local image size"));
    }

    #[test]
    fn instance_lock_blocks_live_process_and_reclaims_stale_pid() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(&paths.config_dir).unwrap();
        let lock_path = paths.lock_file();
        fs::write(&lock_path, "4294967295\n").unwrap();

        let lock = acquire_instance_lock(&paths).expect("stale PID should be reclaimed");
        assert_eq!(
            fs::read_to_string(&lock_path)
                .unwrap()
                .trim()
                .parse::<u32>()
                .unwrap(),
            std::process::id()
        );
        let error = acquire_instance_lock(&paths).unwrap_err();
        assert!(error.contains("already running"));
        drop(lock);
        assert!(lock_path.exists());

        let lock = acquire_instance_lock(&paths).expect("released lock should be reclaimable");
        let current_pid = fs::read_to_string(&lock_path)
            .unwrap()
            .trim()
            .parse::<u32>()
            .unwrap();
        assert_eq!(current_pid, std::process::id());
        assert!(acquire_instance_lock(&paths).is_err());
        drop(lock);
    }

    #[test]
    fn instance_lock_reclaims_stale_or_corrupt_lock_file() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(&paths.config_dir).unwrap();
        let lock_path = paths.lock_file();

        for contents in ["999999999\n", "", "not-a-pid"] {
            fs::write(&lock_path, contents).unwrap();
            let lock = acquire_instance_lock(&paths).expect("unlocked file should be reclaimed");
            assert_eq!(
                fs::read_to_string(&lock_path)
                    .unwrap()
                    .trim()
                    .parse::<u32>()
                    .unwrap(),
                std::process::id()
            );
            drop(lock);
        }
    }

    #[test]
    fn folder_validation_rejects_same_and_nested_paths() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(&paths.library).unwrap();
        assert!(validate_library_target(&paths.library, &paths.library).is_err());
        let nested = paths.library.join("nested");
        fs::create_dir_all(&nested).unwrap();
        assert!(validate_library_target(&paths.library, &nested).is_err());
        let outer = _dir.path().to_path_buf();
        assert!(validate_library_target(&paths.library, &outer).is_err());
        let sibling = _dir.path().join("other-library");
        fs::create_dir_all(&sibling).unwrap();
        assert!(validate_library_target(&paths.library, &sibling).is_ok());
    }

    #[test]
    fn folder_copy_and_merge_leave_sources_and_existing_targets_intact() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        save_bookmark(&paths.library, &bookmark).unwrap();
        let trashed = library.add_url("https://example.com/trashed").unwrap();
        save_bookmark(&paths.library, &trashed).unwrap();
        move_to_trash(&paths.library, trashed.id).unwrap();
        let png = tiny_png();
        let media = store_media_bytes(&paths.library, &png).unwrap();

        let empty_target = _dir.path().join("empty-target");
        fs::create_dir_all(&empty_target).unwrap();
        assert!(!target_has_library(&empty_target).unwrap());
        copy_library_into(&paths.library, &empty_target).unwrap();
        assert!(
            empty_target
                .join("items")
                .join(format!("{}.json", bookmark.id))
                .exists()
        );
        assert!(
            empty_target
                .join("trash")
                .join(format!("{}.json", trashed.id))
                .exists()
        );
        assert!(empty_target.join(&media).exists());
        assert!(paths.library.join(&media).exists());

        let existing_target = _dir.path().join("existing-target");
        fs::create_dir_all(&existing_target).unwrap();
        let mut other = bookmark.clone();
        other.id = Uuid::new_v4();
        other.title = String::from("Other");
        save_bookmark(&existing_target, &other).unwrap();
        let mut colliding = bookmark.clone();
        colliding.title = String::from("Target older");
        colliding.tags = vec![String::from("target")];
        colliding.updated_at = String::from("2026-01-01T00:00:00.000Z");
        save_bookmark(&existing_target, &colliding).unwrap();
        let mut source_newer = bookmark.clone();
        source_newer.title = String::from("Source newer");
        source_newer.tags = vec![String::from("source")];
        source_newer.updated_at = String::from("2026-02-01T00:00:00.000Z");
        save_bookmark(&paths.library, &source_newer).unwrap();
        assert!(target_has_library(&existing_target).unwrap());

        merge_library_into(&paths.library, &existing_target).unwrap();
        let merged = read_bookmark(&item_path(&existing_target, bookmark.id), bookmark.id).unwrap();
        assert_eq!(merged.title, "Source newer");
        assert_eq!(
            merged.tags,
            vec![String::from("source"), String::from("target")]
        );
        assert!(
            existing_target
                .join("items")
                .join(format!("{}.json", other.id))
                .exists()
        );
        assert!(
            existing_target
                .join("trash")
                .join(format!("{}.json", trashed.id))
                .exists()
        );
        assert!(existing_target.join(&media).exists());
        assert!(paths.library.join(&media).exists());
    }

    fn read_archive_entry(archive: &mut zip::ZipArchive<fs::File>, name: &str) -> Vec<u8> {
        use std::io::Read;
        let mut entry = archive.by_name(name).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        bytes
    }

    fn write_test_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = fs::File::create(path).unwrap();
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            archive.start_file(*name, options).unwrap();
            archive.write_all(bytes).unwrap();
        }
        archive.finish().unwrap();
    }

    #[test]
    fn export_library_writes_header_records_and_referenced_media() {
        let (_dir, paths) = temp_paths();
        let png = tiny_png();
        let media = store_media_bytes(&paths.library, &png).unwrap();
        let mut library = Library::new();
        let mut image = library.add_local_image(&media, "photo.png");
        image.schema_version = CURRENT_SCHEMA_VERSION + 1;
        image.title = String::from("Archived photo");
        image.tags = vec![String::from("keep")];
        image.extra.insert(
            String::from("future_field"),
            serde_json::json!({"nested": true}),
        );
        save_bookmark(&paths.library, &image).unwrap();
        let link = library.add_url("https://example.com/read-later").unwrap();
        save_bookmark(&paths.library, &link).unwrap();
        let trashed = library.add_url("https://example.com/trash").unwrap();
        save_bookmark(&paths.library, &trashed).unwrap();
        move_to_trash(&paths.library, trashed.id).unwrap();

        let conflict = paths.library.join("items").join(format!(
            "{}.sync-conflict-20260101-000000-ABCDEFG.json",
            link.id
        ));
        fs::write(
            &conflict,
            fs::read(item_path(&paths.library, link.id)).unwrap(),
        )
        .unwrap();
        fs::write(paths.library.join("media/orphan.png"), b"orphan").unwrap();

        let destination = _dir.path().join("backup.zip");
        fs::write(&destination, b"old backup").unwrap();
        let summary = export_library(&paths.library, &destination).unwrap();
        assert_eq!(
            summary,
            ExportSummary {
                bookmarks: 2,
                media: 1,
            }
        );

        let file = fs::File::open(&destination).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|index| {
                archive
                    .by_index(index)
                    .unwrap()
                    .name()
                    .unwrap()
                    .into_owned()
            })
            .collect();
        assert_eq!(names.len(), 4);
        assert_eq!(names[0], "bkmrk.json");
        assert!(names.contains(&format!("items/{}.json", image.id)));
        assert!(names.contains(&format!("items/{}.json", link.id)));
        assert!(names.contains(&media));
        assert!(!names.iter().any(|name| name.contains("trash")));
        assert!(!names.iter().any(|name| name.contains("sync-conflict")));
        assert!(!names.iter().any(|name| name.contains("orphan")));

        let header: serde_json::Value =
            serde_json::from_slice(&read_archive_entry(&mut archive, "bkmrk.json")).unwrap();
        assert_eq!(header["format"], "bkmrk-export");
        assert_eq!(header["version"], 1);
        assert_eq!(header["schema_version"], CURRENT_SCHEMA_VERSION);
        assert_eq!(header["app_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(header["bookmarks"], 2);
        assert_eq!(header["media"], 1);
        assert!(
            header["exported_at"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );

        let image_name = format!("items/{}.json", image.id);
        let exported_image = read_archive_entry(&mut archive, &image_name);
        assert_eq!(
            exported_image,
            fs::read(item_path(&paths.library, image.id)).unwrap()
        );
        let parsed: serde_json::Value = serde_json::from_slice(&exported_image).unwrap();
        assert_eq!(parsed["schema_version"], CURRENT_SCHEMA_VERSION + 1);
        assert_eq!(parsed["future_field"], serde_json::json!({"nested": true}));

        let link_name = format!("items/{}.json", link.id);
        assert_eq!(
            read_archive_entry(&mut archive, &link_name),
            fs::read(item_path(&paths.library, link.id)).unwrap()
        );
        assert_eq!(read_archive_entry(&mut archive, &media), png);
    }

    #[test]
    fn export_library_fails_on_missing_media_and_keeps_existing_destination() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_local_image("media/missing.png", "missing.png");
        save_bookmark(&paths.library, &bookmark).unwrap();
        let destination = _dir.path().join("backup.zip");
        fs::write(&destination, b"existing backup").unwrap();

        let error = export_library(&paths.library, &destination).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("missing image"));
        assert_eq!(fs::read(&destination).unwrap(), b"existing backup");
        let leftovers: Vec<_> = fs::read_dir(_dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with(".backup.zip."))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn export_library_rejects_malformed_items() {
        let (_dir, paths) = temp_paths();
        let id = Uuid::new_v4();
        let items = paths.library.join("items");
        fs::create_dir_all(&items).unwrap();
        fs::write(items.join(format!("{id}.json")), b"{not json").unwrap();
        let destination = _dir.path().join("backup.zip");

        let error = export_library(&paths.library, &destination).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("couldn't read bookmark"));
        assert!(!destination.exists());
    }

    #[test]
    fn export_library_writes_an_empty_archive_for_an_empty_library() {
        let (_dir, paths) = temp_paths();
        let destination = _dir.path().join("empty.zip");
        let summary = export_library(&paths.library, &destination).unwrap();
        assert_eq!(
            summary,
            ExportSummary {
                bookmarks: 0,
                media: 0,
            }
        );
        let file = fs::File::open(&destination).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert_eq!(archive.len(), 1);
        let header: serde_json::Value =
            serde_json::from_slice(&read_archive_entry(&mut archive, "bkmrk.json")).unwrap();
        assert_eq!(header["bookmarks"], 0);
        assert_eq!(header["media"], 0);
    }
    #[test]
    fn import_library_zip_restores_records_media_and_preserves_newer_schema_bytes() {
        let (_source_dir, source) = temp_paths();
        let (_target_dir, target) = temp_paths();
        let png = tiny_png();
        let media = store_media_bytes(&source.library, &png).unwrap();
        let mut library = Library::new();
        let mut image = library.add_local_image(&media, "photo.png");
        image.schema_version = CURRENT_SCHEMA_VERSION + 1;
        image.title = String::from("Archived photo");
        image.extra.insert(
            String::from("future_field"),
            serde_json::json!({"nested": true}),
        );
        save_bookmark(&source.library, &image).unwrap();
        let link = library.add_url("https://example.com/read-later").unwrap();
        save_bookmark(&source.library, &link).unwrap();
        let archive = _source_dir.path().join("backup.zip");
        export_library(&source.library, &archive).unwrap();
        let raw_image = fs::read(item_path(&source.library, image.id)).unwrap();

        let (summary, changed) = import_library_zip(&target.library, &archive).unwrap();
        assert_eq!(
            summary,
            ArchiveImportSummary {
                imported: 2,
                media_imported: 1,
                ..ArchiveImportSummary::default()
            }
        );
        assert_eq!(changed.len(), 2);
        assert_eq!(
            fs::read(item_path(&target.library, image.id)).unwrap(),
            raw_image
        );
        assert_eq!(fs::read(target.library.join(&media)).unwrap(), png);
        let restored = read_bookmark(&item_path(&target.library, image.id), image.id).unwrap();
        assert_eq!(restored.schema_version, CURRENT_SCHEMA_VERSION + 1);
        assert_eq!(
            restored.extra.get("future_field"),
            Some(&serde_json::json!({"nested": true}))
        );
        assert!(read_bookmark(&item_path(&target.library, link.id), link.id).is_ok());

        let leftovers: Vec<_> = fs::read_dir(target.library.join("media"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn import_library_zip_merges_collisions_and_is_idempotent() {
        let (_source_dir, source) = temp_paths();
        let (_target_dir, target) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        let mut source_bookmark = bookmark.clone();
        source_bookmark.title = String::from("Source newer");
        source_bookmark.tags = vec![String::from("source")];
        source_bookmark.updated_at = String::from("2026-02-01T00:00:00.000Z");
        save_bookmark(&source.library, &source_bookmark).unwrap();
        let archive = _source_dir.path().join("backup.zip");
        export_library(&source.library, &archive).unwrap();

        let mut target_bookmark = bookmark.clone();
        target_bookmark.title = String::from("Target older");
        target_bookmark.tags = vec![String::from("target")];
        target_bookmark.updated_at = String::from("2026-01-01T00:00:00.000Z");
        save_bookmark(&target.library, &target_bookmark).unwrap();

        let (summary, changed) = import_library_zip(&target.library, &archive).unwrap();
        assert_eq!(
            summary,
            ArchiveImportSummary {
                updated: 1,
                ..ArchiveImportSummary::default()
            }
        );
        assert_eq!(changed.len(), 1);
        let merged = read_bookmark(&item_path(&target.library, bookmark.id), bookmark.id).unwrap();
        assert_eq!(merged.title, "Source newer");
        assert_eq!(
            merged.tags,
            vec![String::from("source"), String::from("target")]
        );

        let (second, changed) = import_library_zip(&target.library, &archive).unwrap();
        assert_eq!(
            second,
            ArchiveImportSummary {
                unchanged: 1,
                ..ArchiveImportSummary::default()
            }
        );
        assert!(changed.is_empty());
    }

    #[test]
    fn import_library_zip_skips_read_only_collisions_without_touching_them() {
        let (_source_dir, source) = temp_paths();
        let (_target_dir, target) = temp_paths();
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/future").unwrap();
        save_bookmark(&source.library, &bookmark).unwrap();
        let archive = _source_dir.path().join("backup.zip");
        export_library(&source.library, &archive).unwrap();

        let mut future = bookmark.clone();
        future.schema_version = CURRENT_SCHEMA_VERSION + 1;
        future.title = String::from("Future title");
        future
            .extra
            .insert(String::from("future_field"), serde_json::json!("keep"));
        save_bookmark(&target.library, &future).unwrap();
        let before = fs::read(item_path(&target.library, bookmark.id)).unwrap();

        let (summary, changed) = import_library_zip(&target.library, &archive).unwrap();
        assert_eq!(
            summary,
            ArchiveImportSummary {
                skipped_read_only: 1,
                ..ArchiveImportSummary::default()
            }
        );
        assert!(changed.is_empty());
        assert_eq!(
            fs::read(item_path(&target.library, bookmark.id)).unwrap(),
            before
        );
    }

    #[test]
    fn import_library_zip_rejects_invalid_archives_without_writing() {
        let (dir, paths) = temp_paths();

        let wrong_format = dir.path().join("wrong.zip");
        let header = br#"{"format":"other","version":1,"bookmarks":0,"media":0}"#;
        write_test_zip(&wrong_format, &[("bkmrk.json", header)]);
        let error = import_library_zip(&paths.library, &wrong_format).unwrap_err();
        assert!(error.to_string().contains("isn't a bkmrk export"));
        assert!(!paths.library.join("items").exists());

        let traversal = dir.path().join("traversal.zip");
        let header = br#"{"format":"bkmrk-export","version":1,"bookmarks":0,"media":1}"#;
        let png = tiny_png();
        write_test_zip(
            &traversal,
            &[
                ("bkmrk.json", header),
                ("media/../escape.png", png.as_slice()),
            ],
        );
        let error = import_library_zip(&paths.library, &traversal).unwrap_err();
        assert!(error.to_string().contains("Unexpected file"));
        assert!(!paths.library.join("escape.png").exists());

        let missing_image = dir.path().join("missing-image.zip");
        let bookmark = Library::new().add_local_image("media/missing.png", "missing.png");
        let bookmark_bytes = serde_json::to_vec(&bookmark).unwrap();
        let header = br#"{"format":"bkmrk-export","version":1,"bookmarks":1,"media":0}"#;
        let item_name = format!("items/{}.json", bookmark.id);
        write_test_zip(
            &missing_image,
            &[
                ("bkmrk.json", header),
                (item_name.as_str(), &bookmark_bytes),
            ],
        );
        let error = import_library_zip(&paths.library, &missing_image).unwrap_err();
        assert!(error.to_string().contains("missing image"));
        assert!(!item_path(&paths.library, bookmark.id).exists());
    }

    #[test]
    fn import_library_zip_rejects_conflicting_existing_media_without_writing_records() {
        let (_source_dir, source) = temp_paths();
        let (_target_dir, target) = temp_paths();
        let png = tiny_png();
        let media = store_media_bytes(&source.library, &png).unwrap();
        let mut library = Library::new();
        let bookmark = library.add_local_image(&media, "photo.png");
        save_bookmark(&source.library, &bookmark).unwrap();
        let archive = _source_dir.path().join("backup.zip");
        export_library(&source.library, &archive).unwrap();

        let conflicting = target.library.join(&media);
        fs::create_dir_all(conflicting.parent().unwrap()).unwrap();
        fs::write(&conflicting, b"different bytes").unwrap();
        let error = import_library_zip(&target.library, &archive).unwrap_err();
        assert!(error.to_string().contains("conflicts with an existing"));
        assert!(!item_path(&target.library, bookmark.id).exists());
    }

    #[test]
    fn import_library_zip_rolls_back_committed_records_and_media_on_commit_failure() {
        let (_source_dir, source) = temp_paths();
        let (_target_dir, target) = temp_paths();
        let png = tiny_png();
        let media = store_media_bytes(&source.library, &png).unwrap();
        let mut library = Library::new();
        let image = library.add_local_image(&media, "photo.png");
        save_bookmark(&source.library, &image).unwrap();
        let link = library.add_url("https://example.com/rollback").unwrap();
        save_bookmark(&source.library, &link).unwrap();
        let archive = _source_dir.path().join("backup.zip");
        export_library(&source.library, &archive).unwrap();

        let mut ordered = [image.id, link.id];
        ordered.sort_by_key(|id| format!("{id}.json"));
        let first = ordered[0];
        let blocked = ordered[1];
        let blocked_path = item_path(&target.library, blocked);
        fs::create_dir_all(&blocked_path).unwrap();

        assert!(import_library_zip(&target.library, &archive).is_err());
        assert!(!item_path(&target.library, first).exists());
        assert!(blocked_path.is_dir());
        assert!(!target.library.join(&media).exists());
        for directory in [target.library.join("items"), target.library.join("media")] {
            let leftovers: Vec<_> = fs::read_dir(&directory)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".tmp-"))
                .collect();
            assert!(leftovers.is_empty(), "leftover temp files in {directory:?}");
        }
    }

    #[test]
    fn save_imported_bookmarks_writes_all_records_and_refuses_existing_ids() {
        let (_dir, paths) = temp_paths();
        let mut library = Library::new();
        let first = library.add_url("https://example.com/one").unwrap();
        let second = library.add_url("https://example.com/two").unwrap();
        save_imported_bookmarks(&paths.library, &[first.clone(), second.clone()]).unwrap();

        let loaded_first: Bookmark =
            serde_json::from_slice(&fs::read(item_path(&paths.library, first.id)).unwrap())
                .unwrap();
        let loaded_second: Bookmark =
            serde_json::from_slice(&fs::read(item_path(&paths.library, second.id)).unwrap())
                .unwrap();
        assert_eq!(loaded_first.url, first.url);
        assert_eq!(loaded_second.url, second.url);

        let third = library.add_url("https://example.com/three").unwrap();
        let error = save_imported_bookmarks(&paths.library, &[third.clone(), first]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(!item_path(&paths.library, third.id).exists());
    }

    #[test]
    fn notes_round_trip_and_older_records_default_to_empty() {
        let (_dir, paths) = temp_paths();
        fs::create_dir_all(paths.library.join("items")).unwrap();
        let legacy_id = Uuid::new_v4();
        let legacy = serde_json::json!({
            "schema_version": 2,
            "id": legacy_id,
            "url": "https://example.com/legacy",
            "kind": "link",
            "title": "Legacy",
            "description": "Old description",
            "site": "Example",
            "created_at": "2026-01-01T00:00:00.000Z"
        });
        fs::write(
            item_path(&paths.library, legacy_id),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();

        let (mut library, note) = load_or_seed(&paths);
        assert!(note.is_none());
        let loaded = library.find(legacy_id).unwrap().clone();
        assert_eq!(loaded.schema_version, 2);
        assert_eq!(loaded.notes, "");
        assert!(!loaded.is_read_only());

        let notes = "First line\nSecond line with details";
        assert!(library.set_notes(legacy_id, notes));
        let saved = library.find(legacy_id).unwrap().clone();
        save_bookmark(&paths.library, &saved).unwrap();

        let raw: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(item_path(&paths.library, legacy_id)).unwrap(),
        )
        .unwrap();
        assert_eq!(raw["notes"], notes);

        let (reloaded, note) = load_or_seed(&paths);
        assert!(note.is_none());
        assert_eq!(reloaded.find(legacy_id).unwrap().notes, notes);

        let read_only_id = library.add_url("https://example.com/future").unwrap().id;
        library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == read_only_id)
            .unwrap()
            .schema_version = CURRENT_SCHEMA_VERSION + 1;
        library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == read_only_id)
            .unwrap()
            .notes = String::from("Keep this note");
        assert!(!library.set_notes(read_only_id, "Changed"));
        assert_eq!(library.find(read_only_id).unwrap().notes, "Keep this note");
    }
}
