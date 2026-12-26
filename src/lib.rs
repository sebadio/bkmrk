//! bkmrk — a bookmarks shelf that unpacks links into the right shape.
//!
//! The app is one iced TEA screen: a sidebar for views, a link composer, and a
//! two-column feed of kind-aware cards (tweet embeds, photo tiles, manga
//! entries, video previews, and reading links).

pub use bkmrk_core as core;

mod loader;
mod storage;
mod style;
mod theme;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration as StdDuration, Instant};

use iced::advanced::widget::{self, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, layout, mouse, overlay, renderer};
use iced::font::{self, Font};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::image::Handle;
use iced::widget::text::{Ellipsis, LineHeight, Wrapping};
use iced::widget::tooltip::Position as TooltipPosition;
use iced::widget::{
    Id, button, checkbox, column, container, image, mouse_area, opaque, operation, row, scrollable,
    space, stack, text, text_input, tooltip,
};
use iced::{
    Border, Center, Color, ContentFit, Element, Event, Length, Padding, Pixels, Rectangle, Size,
    Subscription, Task, Theme, Vector, Widget, time, window,
};
use iced_fonts::{LUCIDE_FONT_BYTES, lucide};
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, Kind, PreviewData};
use crate::core::query::{self, Sort, View, tag_counts};
use crate::core::store::Library;
use crate::storage::Settings;

const CARD_HEIGHT: f32 = 396.0;
const IMAGE_PREVIEW_HEIGHT: f32 = 170.0;
const VIDEO_PREVIEW_HEIGHT: f32 = 152.0;
const URL_INPUT_ID: &str = "bkmrk-url-input";
const SEARCH_INPUT_ID: &str = "bkmrk-search-input";
const CONTROL_HEIGHT: f32 = 44.0;
const FIELD_LINE_HEIGHT: f32 = 20.0;
const FIELD_PADDING_Y: f32 = 12.0;
const FIELD_TEXT_SIZE: f32 = 14.0;
const TOOLBAR_TOP: f32 = 36.0;
const MODAL_WIDTH: f32 = 520.0;
const DROPDOWN_WIDTH: f32 = 640.0;
const DROPDOWN_OFFSET: f32 = CONTROL_HEIGHT + 8.0;

const SEARCH_SUGGESTIONS: [(&str, &str); 5] = [
    ("tag:design", "Filter by tag"),
    ("site:x.com", "Filter by website"),
    ("type:manga", "Filter by kind"),
    ("is:favorite", "Only favorites"),
    ("\"exact phrase\"", "Match words in order"),
];

/// Start the desktop application.
pub fn run() -> iced::Result {
    let paths = storage::default_paths();
    let _instance_lock = match storage::acquire_instance_lock(&paths) {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!("bkmrk: {error}");
            std::process::exit(1);
        }
    };
    let _log_guard = init_logging(&paths);
    install_panic_hook();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting bkmrk");

    iced::application(App::new, App::update, App::view)
        .title("bkmrk — bookmarks, unpacked")
        .theme(theme)
        .window(window::Settings {
            size: Size::new(1340.0, 880.0),
            min_size: Some(Size::new(1040.0, 700.0)),
            ..window::Settings::default()
        })
        .antialiasing(true)
        .subscription(App::subscription)
        .run()
}

fn init_logging(paths: &storage::Paths) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    if let Err(error) = std::fs::create_dir_all(&paths.cache_dir) {
        eprintln!(
            "bkmrk: couldn't create the cache/log folder {}: {error}",
            paths.cache_dir.display()
        );
        return None;
    }
    let appender = match tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(storage::LOG_FILE_PREFIX)
        .max_log_files(7)
        .build(&paths.cache_dir)
    {
        Ok(appender) => appender,
        Err(error) => {
            eprintln!(
                "bkmrk: couldn't open the log file in {}: {error}",
                paths.cache_dir.display()
            );
            return None;
        }
    };
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let _ = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .try_init();
    Some(guard)
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "application panicked");
        default_hook(info);
    }));
}

fn theme(state: &App) -> Theme {
    state.theme.clone()
}

enum ImageSlot {
    Loading,
    Ready {
        handle: Handle,
        blurred: Handle,
        width: u32,
        height: u32,
    },
    Failed,
}

#[derive(Debug, Clone, Copy)]
enum LibrarySwitchAction {
    OpenExisting,
    MoveToEmpty,
    MergeHere,
}

#[derive(Debug, Clone)]
enum Message {
    UrlChanged(String),
    TitleChanged(String),
    TagsChanged(String),
    SearchChanged(String),
    SearchFocused,
    CloseSearch,
    ApplySearchSuggestion(&'static str),
    SubmitUrl,
    ClearSearch,
    OpenAddModal,
    OpenEditModal(Uuid),
    CloseAddModal,
    ToggleAddFavorite(bool),
    PickImageFile,
    ImageFilePicked(Option<PathBuf>),
    PickLibraryFolder,
    LibraryFolderPicked(Option<PathBuf>),
    OpenExistingLibrary,
    MoveLibraryHere,
    CancelLibrarySwitch,
    SelectView(View),
    OpenTrash,
    RestoreFromTrash(Uuid),
    PermanentDeleteFromTrash(Uuid),
    EmptyTrash,
    UndoTrash,
    UndoExpired,
    CycleSort,
    ToggleFavorite(Uuid),
    Delete(Uuid),
    Open(Uuid),
    CardHovered(Uuid),
    CardUnhovered(Uuid),
    PreviewFetched {
        id: Uuid,
        version: u64,
        result: Result<PreviewData, String>,
    },
    ImageLoaded {
        id: Uuid,
        version: u64,
        result: Result<loader::LoadedBookmarkImage, String>,
    },
    FocusSearch,
    Dismiss,
    ToggleSettings,
    CloseSettings,
    ToggleSidebar,
    SetTheme(usize),
    RemoveStarterBookmarks,
    SpinnerTick,
    FontLoaded(Result<(), font::Error>),
}

struct UndoTrash {
    id: Uuid,
    title: String,
    expires_at: Instant,
}

struct App {
    library: Library,
    saved_hashes: HashMap<Uuid, String>,
    network_enabled: bool,
    paths: storage::Paths,
    view: View,
    sort: Sort,
    search: String,
    search_open: bool,
    url_input: String,
    title_input: String,
    tags_input: String,
    add_favorite: bool,
    modal_image: Option<PathBuf>,
    editing: Option<Uuid>,
    show_add_modal: bool,
    add_error: Option<String>,
    storage_note: Option<String>,
    images: HashMap<Uuid, ImageSlot>,
    enriching: HashSet<Uuid>,
    preview_failed: HashSet<Uuid>,
    request_seq: u64,
    image_versions: HashMap<Uuid, u64>,
    preview_versions: HashMap<Uuid, u64>,
    spinner_phase: usize,
    hovered_card: Option<Uuid>,
    pending_delete: Option<Uuid>,
    trash: Vec<storage::TrashItem>,
    trash_open: bool,
    undo_trash: Option<UndoTrash>,
    pending_trash_delete: Option<Uuid>,
    pending_empty_trash: bool,
    themes: Vec<Theme>,
    theme_index: usize,
    theme: Theme,
    tones: style::Tones,
    settings: Settings,
    show_settings: bool,
    sidebar_collapsed: bool,
    settings_notice: Option<String>,
    settings_error: Option<String>,
    library_switch: Option<PathBuf>,
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let mut paths = storage::default_paths();
        let mut startup_notes = Vec::new();
        let (settings, settings_note) = storage::load_settings_with_note(&paths);
        if let Some(note) = settings_note {
            startup_notes.push(note);
        }
        if let Some(library_path) = &settings.library_path {
            paths = paths.with_library(library_path.clone());
        }
        let (library, load_note) = storage::load_or_seed(&paths);
        if let Some(note) = load_note {
            startup_notes.push(note);
        }
        let (trash, trash_note) = storage::load_trash(&paths.library);
        if let Some(note) = trash_note {
            startup_notes.push(note);
        }
        if let Some(note) = storage::run_startup_cleanup(&paths, &library, &trash) {
            startup_notes.push(note);
        }
        let network_enabled = match loader::network_status() {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(error = %error, "HTTP client unavailable; enrichment disabled");
                startup_notes.push(format!("Network previews are disabled: {error}"));
                false
            }
        };
        let storage_note = (!startup_notes.is_empty()).then(|| startup_notes.join(" "));
        let saved_hashes = library
            .bookmarks
            .iter()
            .map(|bookmark| (bookmark.id, storage::bookmark_hash(bookmark)))
            .collect();
        let themes = theme::catalog();
        let theme_index = themes
            .iter()
            .position(|candidate| theme::name(candidate) == settings.theme)
            .unwrap_or(0);
        let theme = themes[theme_index].clone();
        let tones = style::Tones::from_theme(&theme);
        let sidebar_collapsed = settings.sidebar_collapsed;

        let mut app = Self {
            library,
            saved_hashes,
            network_enabled,
            paths,
            view: View::All,
            sort: Sort::Newest,
            search: String::new(),
            search_open: false,
            url_input: String::new(),
            title_input: String::new(),
            tags_input: String::new(),
            add_favorite: false,
            modal_image: None,
            editing: None,
            show_add_modal: false,
            add_error: None,
            storage_note,
            images: HashMap::new(),
            enriching: HashSet::new(),
            preview_failed: HashSet::new(),
            request_seq: 0,
            image_versions: HashMap::new(),
            preview_versions: HashMap::new(),
            spinner_phase: 0,
            hovered_card: None,
            pending_delete: None,
            trash,
            trash_open: false,
            undo_trash: None,
            pending_trash_delete: None,
            pending_empty_trash: false,
            themes,
            theme_index,
            theme,
            tones,
            settings,
            show_settings: false,
            sidebar_collapsed,
            settings_notice: None,
            settings_error: None,
            library_switch: None,
        };

        let mut start_tasks: Vec<Task<Message>> =
            vec![font::load(LUCIDE_FONT_BYTES).map(Message::FontLoaded)];
        start_tasks.extend(app.queue_library_loads());

        (app, Task::batch(start_tasks))
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if !matches!(&message, Message::UndoExpired) {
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

        match message {
            Message::UrlChanged(value) => {
                if !value.trim().is_empty() {
                    self.modal_image = None;
                }
                self.url_input = value;
                self.add_error = None;
                Task::none()
            }
            Message::TitleChanged(value) => {
                self.title_input = value;
                self.add_error = None;
                Task::none()
            }
            Message::TagsChanged(value) => {
                self.tags_input = value;
                self.add_error = None;
                Task::none()
            }
            Message::SearchChanged(value) => {
                self.search = value;
                self.search_open = !self.show_add_modal;
                Task::none()
            }
            Message::SearchFocused => {
                if self.show_add_modal {
                    Task::none()
                } else {
                    self.search_open = true;
                    operation::focus(Id::new(SEARCH_INPUT_ID))
                }
            }
            Message::CloseSearch => {
                self.search_open = false;
                Task::none()
            }
            Message::ApplySearchSuggestion(suggestion) => {
                self.search = suggestion.to_string();
                self.search_open = false;
                self.add_error = None;
                operation::focus(Id::new(SEARCH_INPUT_ID))
            }
            Message::ClearSearch => {
                self.search.clear();
                self.search_open = false;
                Task::none()
            }
            Message::SelectView(view) => {
                self.view = view;
                self.trash_open = false;
                self.show_settings = false;
                self.settings_notice = None;
                self.hovered_card = None;
                self.search.clear();
                self.search_open = false;
                self.add_error = None;
                Task::none()
            }
            Message::OpenTrash => {
                self.trash_open = true;
                self.show_settings = false;
                self.settings_notice = None;
                self.hovered_card = None;
                self.search.clear();
                self.search_open = false;
                self.add_error = None;
                self.pending_delete = None;
                self.pending_trash_delete = None;
                self.pending_empty_trash = false;
                Task::none()
            }
            Message::ToggleSettings => {
                self.show_settings = !self.show_settings;
                self.search_open = false;
                self.settings_notice = None;
                self.settings_error = None;
                self.library_switch = None;
                self.pending_delete = None;
                Task::none()
            }
            Message::CloseSettings => {
                self.show_settings = false;
                Task::none()
            }
            Message::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                self.settings.sidebar_collapsed = self.sidebar_collapsed;
                self.persist_settings();
                Task::none()
            }
            Message::SpinnerTick => {
                self.spinner_phase = self.spinner_phase.wrapping_add(1);
                Task::none()
            }
            Message::FontLoaded(_) => Task::none(),
            Message::SetTheme(index) => {
                if let Some(theme) = self.themes.get(index).cloned() {
                    self.theme_index = index;
                    self.tones = style::Tones::from_theme(&theme);
                    self.settings.theme = theme::name(&theme);
                    self.theme = theme;
                    self.persist_settings();
                }
                Task::none()
            }
            Message::RemoveStarterBookmarks => {
                let starters: Vec<Bookmark> = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.starter && !bookmark.is_read_only())
                    .cloned()
                    .collect();
                if starters.is_empty() {
                    self.settings_notice = Some(String::from("No sample bookmarks left."));
                } else {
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
                    if removed > 0 {
                        if let Some(note) = self.refresh_trash() {
                            self.storage_note = Some(note);
                        } else {
                            self.storage_note = None;
                        }
                    }
                    self.pending_delete = None;
                    if let Some(error) = delete_error {
                        self.storage_note =
                            Some(format!("Couldn't move a sample bookmark to Trash: {error}"));
                    }
                    let stale_tag =
                        match &self.view {
                            View::Tag(tag) => !self.library.bookmarks.iter().any(|bookmark| {
                                bookmark.tags.iter().any(|candidate| candidate == tag)
                            }),
                            _ => false,
                        };
                    if stale_tag {
                        self.view = View::All;
                    }
                    if removed == 0 {
                        self.settings_notice =
                            Some(String::from("No sample bookmarks could be moved to Trash."));
                    } else {
                        let noun = if removed == 1 {
                            "bookmark"
                        } else {
                            "bookmarks"
                        };
                        self.settings_notice = Some(format!(
                            "Moved {removed} sample {noun} to Trash. Restore them from Trash or empty Trash to delete them permanently."
                        ));
                    }
                }
                Task::none()
            }
            Message::CycleSort => {
                self.sort = self.sort.next();
                Task::none()
            }
            Message::SubmitUrl => self.submit_modal(),
            Message::OpenAddModal => {
                if !self.show_add_modal {
                    self.reset_add_form();
                    self.show_add_modal = true;
                    self.search_open = false;
                    self.hovered_card = None;
                }
                operation::focus(Id::new(URL_INPUT_ID))
            }
            Message::OpenEditModal(id) => {
                if let Some(note) = self.read_only_error(id) {
                    self.pending_delete = None;
                    self.storage_note = Some(note);
                    Task::none()
                } else if self.show_add_modal {
                    Task::none()
                } else if let Some(bookmark) = self.library.find(id).cloned() {
                    self.reset_add_form();
                    self.editing = Some(id);
                    self.modal_image = bookmark.local_image.as_deref().and_then(|relative| {
                        storage::resolve_local_media(&self.paths.library, relative)
                    });
                    self.url_input = if bookmark.local_image.is_some() {
                        String::new()
                    } else {
                        bookmark.url.clone()
                    };
                    self.title_input = bookmark.title.clone();
                    self.tags_input = bookmark.tags.join(", ");
                    self.add_favorite = bookmark.favorite;
                    self.show_add_modal = true;
                    self.search_open = false;
                    self.hovered_card = None;
                    operation::focus(Id::new(URL_INPUT_ID))
                } else {
                    Task::none()
                }
            }
            Message::CloseAddModal => {
                self.close_add_modal();
                Task::none()
            }
            Message::ToggleAddFavorite(checked) => {
                self.add_favorite = checked;
                Task::none()
            }
            Message::PickImageFile => {
                Task::perform(loader::pick_image_file(), Message::ImageFilePicked)
            }
            Message::ImageFilePicked(Some(path)) => {
                if self.show_add_modal {
                    self.modal_image = Some(path);
                    self.url_input.clear();
                    self.add_error = None;
                }
                Task::none()
            }
            Message::ImageFilePicked(None) => Task::none(),
            Message::PickLibraryFolder => {
                Task::perform(loader::pick_library_folder(), Message::LibraryFolderPicked)
            }
            Message::LibraryFolderPicked(Some(target)) => {
                self.settings_notice = None;
                self.settings_error = None;
                if let Err(error) = storage::validate_library_target(&self.paths.library, &target) {
                    self.settings_error = Some(error);
                    return Task::none();
                }
                match storage::target_has_library(&target) {
                    Ok(true) => self.library_switch = Some(target),
                    Ok(false) => {
                        return self.switch_library(target, LibrarySwitchAction::MoveToEmpty);
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "couldn't inspect library target");
                        self.settings_error =
                            Some(format!("Couldn't inspect that folder: {error}"));
                    }
                }
                Task::none()
            }
            Message::LibraryFolderPicked(None) => Task::none(),
            Message::OpenExistingLibrary => {
                if let Some(target) = self.library_switch.take() {
                    self.switch_library(target, LibrarySwitchAction::OpenExisting)
                } else {
                    Task::none()
                }
            }
            Message::MoveLibraryHere => {
                if let Some(target) = self.library_switch.take() {
                    self.switch_library(target, LibrarySwitchAction::MergeHere)
                } else {
                    Task::none()
                }
            }
            Message::CancelLibrarySwitch => {
                self.library_switch = None;
                Task::none()
            }
            Message::ToggleFavorite(id) => {
                if let Some(note) = self.read_only_error(id) {
                    self.storage_note = Some(note);
                } else if self.library.toggle_favorite(id).is_some() {
                    self.persist_bookmark(id);
                }
                Task::none()
            }
            Message::CardHovered(id) => {
                self.hovered_card = Some(id);
                Task::none()
            }
            Message::CardUnhovered(id) => {
                if self.hovered_card == Some(id) {
                    self.hovered_card = None;
                }
                Task::none()
            }
            Message::Delete(id) => {
                if let Some(note) = self.read_only_error(id) {
                    self.pending_delete = None;
                    self.storage_note = Some(note);
                    return Task::none();
                }
                if self.pending_delete == Some(id) {
                    self.pending_delete = None;
                    let title = self
                        .library
                        .find(id)
                        .map(|bookmark| bookmark.title.clone())
                        .unwrap_or_default();
                    match storage::move_to_trash(&self.paths.library, id) {
                        Ok(()) => {
                            self.library.remove(id);
                            self.clear_bookmark_state(id);
                            if let Some(note) = self.refresh_trash() {
                                self.storage_note = Some(note);
                            } else {
                                self.storage_note = None;
                            }
                            self.undo_trash = Some(UndoTrash {
                                id,
                                title,
                                expires_at: Instant::now() + StdDuration::from_secs(6),
                            });
                        }
                        Err(error) => {
                            tracing::warn!(
                                bookmark = %id,
                                error = %error,
                                "couldn't move bookmark to Trash"
                            );
                            self.storage_note =
                                Some(format!("Couldn't move that bookmark to Trash: {error}"));
                        }
                    }
                } else {
                    self.pending_delete = Some(id);
                }
                Task::none()
            }
            Message::RestoreFromTrash(id) => {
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
                        self.upsert_bookmark(bookmark);
                        if let Some(note) = self.refresh_trash() {
                            self.storage_note = Some(note);
                        } else {
                            self.storage_note = None;
                        }
                        Task::batch(self.queue_bookmark_loads(restored_id))
                    }
                    Ok(None) => {
                        if let Some(note) = self.refresh_trash() {
                            self.storage_note = Some(note);
                        } else {
                            self.storage_note =
                                Some(String::from("That bookmark is no longer in Trash."));
                        }
                        Task::none()
                    }
                    Err(error) => {
                        tracing::warn!(
                            bookmark = %id,
                            error = %error,
                            "couldn't restore bookmark from Trash"
                        );
                        self.storage_note =
                            Some(format!("Couldn't restore that bookmark: {error}"));
                        Task::none()
                    }
                }
            }
            Message::PermanentDeleteFromTrash(id) => {
                if let Some(item) = self
                    .trash
                    .iter()
                    .find(|item| item.bookmark.id == id && item.bookmark.is_read_only())
                {
                    let note = read_only_message(&item.bookmark);
                    self.storage_note = Some(note);
                    return Task::none();
                }
                if self.pending_trash_delete != Some(id) {
                    self.pending_trash_delete = Some(id);
                    return Task::none();
                }
                self.pending_trash_delete = None;
                match storage::delete_trash_item(&self.paths.library, id) {
                    Ok(_) => {
                        self.trash.retain(|item| item.bookmark.id != id);
                        if self.undo_trash.as_ref().is_some_and(|undo| undo.id == id) {
                            self.undo_trash = None;
                        }
                        if let Some(note) = self.refresh_trash() {
                            self.storage_note = Some(note);
                        } else {
                            self.storage_note = None;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            bookmark = %id,
                            error = %error,
                            "couldn't permanently delete bookmark from Trash"
                        );
                        self.storage_note = Some(format!(
                            "Couldn't permanently delete that bookmark: {error}"
                        ));
                    }
                }
                Task::none()
            }
            Message::EmptyTrash => {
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
                        if let Some(note) = trash_note {
                            self.storage_note = Some(note);
                        } else if kept > 0 && removed > 0 {
                            let noun = if kept == 1 { "item" } else { "items" };
                            self.storage_note = Some(format!(
                                "Emptied {removed} trashed {}; kept {kept} read-only {noun} for a newer bkmrk version.",
                                if removed == 1 {
                                    "bookmark"
                                } else {
                                    "bookmarks"
                                }
                            ));
                        } else if kept > 0 {
                            let noun = if kept == 1 { "item" } else { "items" };
                            self.storage_note = Some(format!(
                                "Kept {kept} read-only trash {noun}; update bkmrk to delete them."
                            ));
                        } else {
                            self.storage_note = None;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "couldn't empty Trash");
                        self.storage_note = Some(format!("Couldn't empty Trash: {error}"));
                    }
                }
                Task::none()
            }
            Message::UndoTrash => {
                let Some(undo) = self.undo_trash.take() else {
                    return Task::none();
                };
                match storage::restore_from_trash(&self.paths.library, undo.id) {
                    Ok(Some(bookmark)) => {
                        let restored_id = bookmark.id;
                        self.upsert_bookmark(bookmark);
                        if let Some(note) = self.refresh_trash() {
                            self.storage_note = Some(note);
                        } else {
                            self.storage_note = None;
                        }
                        Task::batch(self.queue_bookmark_loads(restored_id))
                    }
                    Ok(None) => {
                        if let Some(note) = self.refresh_trash() {
                            self.storage_note = Some(note);
                        } else {
                            self.storage_note =
                                Some(String::from("That bookmark is no longer in Trash."));
                        }
                        Task::none()
                    }
                    Err(error) => {
                        tracing::warn!(
                            bookmark = %undo.id,
                            error = %error,
                            "couldn't undo move to Trash"
                        );
                        self.storage_note =
                            Some(format!("Couldn't restore that bookmark: {error}"));
                        Task::none()
                    }
                }
            }
            Message::UndoExpired => {
                if self
                    .undo_trash
                    .as_ref()
                    .is_some_and(|undo| Instant::now() >= undo.expires_at)
                {
                    self.undo_trash = None;
                }
                Task::none()
            }
            Message::Open(id) => {
                if let Some(bookmark) = self.library.find(id).cloned() {
                    let target = match &bookmark.local_image {
                        Some(relative) => {
                            match storage::resolve_local_media(&self.paths.library, relative) {
                                Some(path) => path,
                                None => {
                                    self.add_error = Some(String::from(
                                        "That local image path isn't inside the library media folder.",
                                    ));
                                    return Task::none();
                                }
                            }
                        }
                        None => {
                            if let Err(error) =
                                crate::core::classify::validate_web_url(&bookmark.url)
                            {
                                let message = error.to_string();
                                self.storage_note = Some(message.clone());
                                self.add_error = Some(message);
                                return Task::none();
                            }
                            PathBuf::from(bookmark.url)
                        }
                    };
                    if let Err(error) = open::that(&target) {
                        tracing::warn!(
                            bookmark = %id,
                            error = %error,
                            "couldn't open bookmark target"
                        );
                        self.add_error = Some(format!("Couldn't open that bookmark: {error}"));
                    }
                }
                Task::none()
            }
            Message::PreviewFetched {
                id,
                version,
                result,
            } => {
                if self.preview_versions.get(&id) != Some(&version) {
                    return Task::none();
                }
                self.preview_versions.remove(&id);
                self.enriching.remove(&id);
                if self
                    .library
                    .find(id)
                    .is_some_and(|bookmark| bookmark.is_read_only())
                {
                    return Task::none();
                }
                match result {
                    Ok(preview) => {
                        self.library.apply_preview(id, preview);
                        self.preview_failed.remove(&id);
                        self.persist_bookmark(id);
                        self.queue_image_load(id)
                    }
                    Err(_) => {
                        self.library.mark_previewed(id);
                        self.preview_failed.insert(id);
                        self.persist_bookmark(id);
                        self.queue_image_load(id)
                    }
                }
            }
            Message::ImageLoaded {
                id,
                version,
                result,
            } => {
                if self.image_versions.get(&id) != Some(&version) {
                    return Task::none();
                }
                match result {
                    Ok(outcome) => {
                        let image = outcome.image;
                        let dimensions = format!("{} × {}", image.width, image.height);
                        self.images.insert(
                            id,
                            ImageSlot::Ready {
                                handle: image.handle,
                                blurred: image.blurred,
                                width: image.width,
                                height: image.height,
                            },
                        );
                        let mut changed = false;
                        if self
                            .library
                            .find(id)
                            .is_some_and(|bookmark| bookmark.kind == Kind::Image)
                            && self.library.set_meta_if_missing(id, &dimensions)
                        {
                            changed = true;
                        }
                        if let Some(hash_name) = outcome.preview_hash.as_deref()
                            && self.library.set_preview_hash(id, hash_name)
                        {
                            changed = true;
                        }
                        if changed {
                            self.persist_bookmark(id);
                        }
                    }
                    Err(_) => {
                        self.images.insert(id, ImageSlot::Failed);
                    }
                }
                Task::none()
            }
            Message::FocusSearch => {
                if self.show_add_modal {
                    Task::none()
                } else {
                    self.search_open = true;
                    operation::focus(Id::new(SEARCH_INPUT_ID))
                }
            }
            Message::Dismiss => {
                if self.library_switch.is_some() {
                    self.library_switch = None;
                } else if self.show_add_modal {
                    self.close_add_modal();
                } else if self.search_open {
                    self.search_open = false;
                } else if self.show_settings {
                    self.show_settings = false;
                } else {
                    self.add_error = None;
                    self.pending_delete = None;
                    self.search.clear();
                }
                Task::none()
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen()
            .with((self.show_add_modal, self.show_settings, self.trash_open))
            .filter_map(
                |((modal_open, settings_open, trash_open), event)| match event {
                    keyboard::Event::KeyPressed { key, modifiers, .. } => {
                        let search_enabled = !modal_open && !settings_open && !trash_open;

                        match key {
                            Key::Character(character)
                                if search_enabled
                                    && modifiers.command()
                                    && character.as_str().eq_ignore_ascii_case("f") =>
                            {
                                Some(Message::FocusSearch)
                            }
                            Key::Character(character)
                                if modifiers.command()
                                    && character.as_str().eq_ignore_ascii_case("l") =>
                            {
                                Some(Message::OpenAddModal)
                            }
                            Key::Character(character)
                                if search_enabled
                                    && !modifiers.command()
                                    && !modifiers.alt()
                                    && character.as_str() == "/" =>
                            {
                                Some(Message::FocusSearch)
                            }
                            Key::Named(Named::Escape) => Some(Message::Dismiss),
                            _ => None,
                        }
                    }
                    _ => None,
                },
            );

        let loading = !self.enriching.is_empty()
            || self
                .images
                .values()
                .any(|slot| matches!(slot, ImageSlot::Loading));
        let mut subscriptions = vec![keys];
        if loading {
            subscriptions.push(time::every(time::milliseconds(90)).map(|_| Message::SpinnerTick));
        }
        if self.undo_trash.is_some() {
            subscriptions
                .push(time::every(StdDuration::from_millis(500)).map(|_| Message::UndoExpired));
        }
        Subscription::batch(subscriptions)
    }

    fn reset_add_form(&mut self) {
        self.url_input.clear();
        self.title_input.clear();
        self.tags_input.clear();
        self.add_favorite = false;
        self.modal_image = None;
        self.editing = None;
        self.add_error = None;
    }

    fn close_add_modal(&mut self) {
        self.show_add_modal = false;
        self.reset_add_form();
    }

    fn submit_modal(&mut self) -> Task<Message> {
        if self.modal_image.is_none() && self.url_input.trim().is_empty() {
            self.add_error = Some(String::from("Paste a link or add an image first."));
            return Task::none();
        }

        let title = self.title_input.trim().to_string();
        let tags = parse_tags(&self.tags_input);
        let favorite = self.add_favorite;

        if let Some(id) = self.editing {
            return self.submit_edit(id, title, tags, favorite);
        }

        let bookmark = if let Some(path) = self.modal_image.clone() {
            let Some(media_path) = self.import_modal_image(&path) else {
                return Task::none();
            };
            let source_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("image");
            self.library.add_local_image(&media_path, source_name)
        } else {
            match self.library.add_url(self.url_input.trim()) {
                Ok(bookmark) => bookmark,
                Err(error) => {
                    self.add_error = Some(error.to_string());
                    return Task::none();
                }
            }
        };

        let id = bookmark.id;
        let kind = bookmark.kind;
        if !title.is_empty() {
            self.library.set_title(id, &title);
        }
        self.library.set_tags(id, tags);
        self.library.set_favorite(id, favorite);

        self.close_add_modal();
        self.trash_open = false;
        let keeps_view = matches!(self.view, View::All)
            || matches!(self.view, View::Kind(selected) if selected == kind);
        if !keeps_view {
            self.view = View::All;
        }
        self.search.clear();
        self.search_open = false;
        self.persist_bookmark(id);

        let has_image = self
            .library
            .find(id)
            .is_some_and(|bookmark| bookmark.local_image.is_some() || bookmark.image_url.is_some());
        let mut tasks = Vec::new();
        if has_image {
            tasks.push(self.queue_image_load(id));
        }
        if kind != Kind::Image {
            tasks.push(self.queue_preview(id));
        }
        Task::batch(tasks)
    }

    fn submit_edit(
        &mut self,
        id: Uuid,
        title: String,
        tags: Vec<String>,
        favorite: bool,
    ) -> Task<Message> {
        let Some(original) = self.library.find(id).cloned() else {
            self.close_add_modal();
            return Task::none();
        };
        if original.is_read_only() {
            self.add_error = Some(read_only_message(&original));
            return Task::none();
        }

        let mut source_changed = false;
        let mut kind = original.kind;
        let existing_media = original
            .local_image
            .as_deref()
            .and_then(|relative| storage::resolve_local_media(&self.paths.library, relative));
        let replacing_image = self
            .modal_image
            .as_ref()
            .is_some_and(|path| existing_media.as_deref() != Some(path.as_path()));

        if replacing_image {
            let path = self
                .modal_image
                .clone()
                .expect("replacing_image requires a picked path");
            let Some(media_path) = self.import_modal_image(&path) else {
                return Task::none();
            };
            let source_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("image");
            match self
                .library
                .replace_local_image(id, &media_path, source_name)
            {
                Some(updated_kind) => {
                    kind = updated_kind;
                    source_changed = true;
                }
                None => {
                    self.close_add_modal();
                    return Task::none();
                }
            }
        } else if self.modal_image.is_none() {
            let input = self.url_input.trim();
            if original.local_image.is_some() || original.url != input {
                match self.library.replace_url(id, input) {
                    Ok(Some(updated_kind)) => {
                        kind = updated_kind;
                        source_changed = true;
                    }
                    Ok(None) => {
                        self.close_add_modal();
                        return Task::none();
                    }
                    Err(error) => {
                        self.add_error = Some(error.to_string());
                        return Task::none();
                    }
                }
            }
        }

        if !title.is_empty() && title != original.title {
            self.library.set_title(id, &title);
        }
        self.library.set_tags(id, tags);
        self.library.set_favorite(id, favorite);
        self.close_add_modal();

        if source_changed {
            let keeps_view = matches!(self.view, View::All)
                || matches!(self.view, View::Kind(selected) if selected == kind);
            if !keeps_view {
                self.view = View::All;
            }
            self.images.remove(&id);
            self.image_versions.remove(&id);
            self.enriching.remove(&id);
            self.preview_versions.remove(&id);
            self.preview_failed.remove(&id);
            if self.hovered_card == Some(id) {
                self.hovered_card = None;
            }
        }
        self.persist_bookmark(id);

        if source_changed {
            let has_image = self.library.find(id).is_some_and(|bookmark| {
                bookmark.local_image.is_some() || bookmark.image_url.is_some()
            });
            let mut tasks = Vec::new();
            if has_image {
                tasks.push(self.queue_image_load(id));
            }
            if kind != Kind::Image {
                tasks.push(self.queue_preview(id));
            }
            Task::batch(tasks)
        } else {
            Task::none()
        }
    }

    fn import_modal_image(&mut self, source: &std::path::Path) -> Option<String> {
        match storage::import_media(&self.paths.library, source) {
            Ok(relative) => Some(relative),
            Err(error) => {
                tracing::warn!(error = %error, "couldn't import local image");
                self.add_error = Some(format!("Couldn't add that image: {error}"));
                None
            }
        }
    }

    fn queue_library_loads(&mut self) -> Vec<Task<Message>> {
        let ids: Vec<Uuid> = self
            .library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.id)
            .collect();
        let mut tasks = Vec::new();
        for id in ids {
            tasks.extend(self.queue_bookmark_loads(id));
        }
        tasks
    }

    fn queue_bookmark_loads(&mut self, id: Uuid) -> Vec<Task<Message>> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Vec::new();
        };
        let has_image = bookmark.kind == Kind::Image
            || bookmark.image_url.is_some()
            || bookmark.local_image.is_some();
        let needs_preview = bookmark.needs_preview();
        let mut tasks = Vec::new();
        if has_image {
            tasks.push(self.queue_image_load(id));
        }
        if needs_preview {
            tasks.push(self.queue_preview(id));
        }
        tasks
    }

    fn upsert_bookmark(&mut self, bookmark: Bookmark) {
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
    }

    fn refresh_trash(&mut self) -> Option<String> {
        let (trash, note) = storage::load_trash(&self.paths.library);
        self.trash = trash;
        note
    }

    fn clear_bookmark_state(&mut self, id: Uuid) {
        self.saved_hashes.remove(&id);
        self.images.remove(&id);
        self.enriching.remove(&id);
        self.preview_failed.remove(&id);
        self.image_versions.remove(&id);
        self.preview_versions.remove(&id);
        if self.editing == Some(id) {
            self.close_add_modal();
        }
        if self.hovered_card == Some(id) {
            self.hovered_card = None;
        }
        if self.pending_delete == Some(id) {
            self.pending_delete = None;
        }
        if self.pending_trash_delete == Some(id) {
            self.pending_trash_delete = None;
        }
    }

    fn switch_library(&mut self, target: PathBuf, action: LibrarySwitchAction) -> Task<Message> {
        let result = match action {
            LibrarySwitchAction::OpenExisting => Ok(()),
            LibrarySwitchAction::MoveToEmpty => {
                storage::copy_library_into(&self.paths.library, &target)
            }
            LibrarySwitchAction::MergeHere => {
                storage::merge_library_into(&self.paths.library, &target)
            }
        };
        self.library_switch = None;
        if let Err(error) = result {
            tracing::warn!(error = %error, "couldn't switch libraries");
            self.settings_error = Some(format!("Couldn't switch libraries: {error}"));
            return Task::none();
        }

        let new_paths = self.paths.with_library(target.clone());
        let mut settings = self.settings.clone();
        settings.library_path = Some(target);
        if let Err(error) = storage::save_settings(&new_paths, &settings) {
            tracing::warn!(error = %error, "couldn't save the new library location");
            self.settings_error = Some(format!("Couldn't save the new library location: {error}"));
            return Task::none();
        }

        self.paths = new_paths;
        self.settings = settings;
        let (library, load_note) = storage::load_or_seed(&self.paths);
        let (trash, trash_note) = storage::load_trash(&self.paths.library);
        self.library = library;
        self.saved_hashes = self
            .library
            .bookmarks
            .iter()
            .map(|bookmark| (bookmark.id, storage::bookmark_hash(bookmark)))
            .collect();
        self.trash = trash;
        self.storage_note = match (load_note, trash_note) {
            (Some(left), Some(right)) => Some(format!("{left} {right}")),
            (left, right) => left.or(right),
        };

        self.images.clear();
        self.enriching.clear();
        self.preview_failed.clear();
        self.image_versions.clear();
        self.preview_versions.clear();
        self.hovered_card = None;
        self.pending_delete = None;
        self.pending_trash_delete = None;
        self.pending_empty_trash = false;
        self.undo_trash = None;
        self.search.clear();
        self.search_open = false;
        self.add_error = None;
        self.show_add_modal = false;
        self.reset_add_form();

        if let View::Tag(tag) = &self.view
            && !self
                .library
                .bookmarks
                .iter()
                .any(|bookmark| bookmark.tags.iter().any(|candidate| candidate == tag))
        {
            self.view = View::All;
        }

        self.settings_notice = Some(format!("Library is now {}.", self.paths.library.display()));
        self.settings_error = None;
        Task::batch(self.queue_library_loads())
    }

    fn queue_image_load(&mut self, id: Uuid) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.local_image.is_none() && bookmark.image_url.is_none() {
            return Task::none();
        }
        if matches!(
            self.images.get(&id),
            Some(ImageSlot::Loading | ImageSlot::Ready { .. })
        ) {
            return Task::none();
        }

        self.request_seq = self.request_seq.wrapping_add(1);
        let version = self.request_seq;
        self.image_versions.insert(id, version);
        self.images.insert(id, ImageSlot::Loading);
        let library_root = self.paths.library.clone();
        let cache_dir = self.paths.cache_dir.clone();
        Task::perform(
            async move { loader::load_image(&bookmark, &library_root, &cache_dir).await },
            move |result| Message::ImageLoaded {
                id,
                version,
                result,
            },
        )
    }

    fn queue_preview(&mut self, id: Uuid) -> Task<Message> {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return Task::none();
        };
        if bookmark.is_read_only() || !self.network_enabled {
            return Task::none();
        }
        if !self.enriching.insert(id) {
            return Task::none();
        }
        self.preview_failed.remove(&id);

        self.request_seq = self.request_seq.wrapping_add(1);
        let version = self.request_seq;
        self.preview_versions.insert(id, version);
        Task::perform(
            async move { loader::fetch_preview(&bookmark).await },
            move |result| Message::PreviewFetched {
                id,
                version,
                result,
            },
        )
    }

    fn read_only_error(&self, id: Uuid) -> Option<String> {
        self.library
            .find(id)
            .filter(|bookmark| bookmark.is_read_only())
            .map(read_only_message)
    }

    fn persist_bookmark(&mut self, id: Uuid) {
        let Some(bookmark) = self.library.find(id).cloned() else {
            return;
        };
        if bookmark.is_read_only() {
            return;
        }
        let expected = self.saved_hashes.get(&id).cloned();
        match storage::save_bookmark_checked(&self.paths.library, &bookmark, expected.as_deref()) {
            Ok(outcome) => {
                if outcome.merged_from_disk {
                    let title = outcome.bookmark.title.clone();
                    tracing::warn!(
                        bookmark = %id,
                        "merged on-disk bookmark changes during save"
                    );
                    self.upsert_bookmark(outcome.bookmark);
                    self.storage_note = Some(format!(
                        "Merged changes saved by another copy of bkmrk into \"{title}\"."
                    ));
                } else {
                    self.saved_hashes
                        .insert(id, storage::bookmark_hash(&outcome.bookmark));
                    self.storage_note = None;
                }
            }
            Err(error) => {
                tracing::warn!(bookmark = %id, error = %error, "autosave failed");
                self.storage_note = Some(format!("Autosave failed: {error}"));
            }
        }
    }

    fn persist_settings(&mut self) {
        if let Err(error) = storage::save_settings(&self.paths, &self.settings) {
            tracing::warn!(error = %error, "couldn't save settings");
            self.storage_note = Some(format!("Couldn't save settings: {error}"));
        }
    }

    fn visible(&self) -> Vec<&Bookmark> {
        query::select(&self.library.bookmarks, &self.view, &self.search, self.sort)
    }

    fn view(&self) -> Element<'_, Message> {
        let base: Element<'_, Message> = container(
            row![self.sidebar(), self.main()]
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(style::canvas)
        .boxed();

        if self.show_add_modal {
            stack![base, self.add_modal()]
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed()
        } else if self.library_switch.is_some() {
            stack![base, self.library_switch_modal()]
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed()
        } else {
            base
        }
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let t = self.tones;
        let collapsed = self.sidebar_collapsed;
        let on_library = !self.show_settings;
        let total = self.library.bookmarks.len();
        let favorites = self
            .library
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.favorite)
            .count();
        let trash_count = self.trash.len();
        let active_tag = match &self.view {
            View::Tag(tag) if on_library && !self.trash_open => Some(tag.as_str()),
            _ => None,
        };

        let mut nav = column![].spacing(4).width(Length::Fill);
        if collapsed {
            nav = nav.push(nav_item_collapsed(
                t,
                String::from("All bookmarks"),
                Icon::LayoutGrid,
                Some(total),
                t.accent,
                on_library && !self.trash_open && matches!(self.view, View::All),
                Message::SelectView(View::All),
            ));
            nav = nav.push(nav_item_collapsed(
                t,
                String::from("Favorites"),
                Icon::Star,
                Some(favorites),
                t.star,
                on_library && !self.trash_open && matches!(self.view, View::Favorites),
                Message::SelectView(View::Favorites),
            ));
            nav = nav.push(nav_item_collapsed(
                t,
                String::from("Trash"),
                Icon::Trash,
                Some(trash_count),
                t.danger,
                on_library && self.trash_open,
                Message::OpenTrash,
            ));
            nav = nav.push(space().height(8).boxed());
            for kind in Kind::ALL {
                let count = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.kind == kind)
                    .count();
                nav = nav.push(nav_item_collapsed(
                    t,
                    kind.plural().to_string(),
                    kind_icon(kind),
                    Some(count),
                    t.kind_accent(kind),
                    on_library
                        && !self.trash_open
                        && matches!(&self.view, View::Kind(selected) if *selected == kind),
                    Message::SelectView(View::Kind(kind)),
                ));
            }
        } else {
            nav = nav.push(section_label("LIBRARY", t));
            nav = nav.push(nav_item(
                t,
                String::from("All bookmarks"),
                Icon::LayoutGrid,
                Some(total),
                t.accent,
                on_library && !self.trash_open && matches!(self.view, View::All),
                Message::SelectView(View::All),
            ));
            nav = nav.push(nav_item(
                t,
                String::from("Favorites"),
                Icon::Star,
                Some(favorites),
                t.star,
                on_library && !self.trash_open && matches!(self.view, View::Favorites),
                Message::SelectView(View::Favorites),
            ));
            nav = nav.push(nav_item(
                t,
                String::from("Trash"),
                Icon::Trash,
                Some(trash_count),
                t.danger,
                on_library && self.trash_open,
                Message::OpenTrash,
            ));
            nav = nav.push(space().height(10).boxed());
            nav = nav.push(section_label("TYPES", t));

            for kind in Kind::ALL {
                let count = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.kind == kind)
                    .count();
                nav = nav.push(nav_item(
                    t,
                    kind.plural().to_string(),
                    kind_icon(kind),
                    Some(count),
                    t.kind_accent(kind),
                    on_library
                        && !self.trash_open
                        && matches!(&self.view, View::Kind(selected) if *selected == kind),
                    Message::SelectView(View::Kind(kind)),
                ));
            }

            nav = nav.push(space().height(10).boxed());
            nav = nav.push(section_label("TAGS", t));

            let mut tags: Vec<(String, usize)> = tag_counts(&self.library.bookmarks);
            if let Some(active) = active_tag
                && !tags.iter().any(|(tag, _)| tag == active)
            {
                let count = self
                    .library
                    .bookmarks
                    .iter()
                    .filter(|bookmark| bookmark.tags.iter().any(|tag| tag == active))
                    .count();
                tags.push((active.to_string(), count));
            }

            if tags.is_empty() {
                nav = nav.push(
                    container(
                        text("Tags appear here as you add them.")
                            .size(11)
                            .color(t.text_faint),
                    )
                    .padding([4, 10])
                    .boxed(),
                );
            } else {
                for (tag, count) in tags {
                    let selected = active_tag == Some(tag.as_str());
                    nav = nav.push(
                        button(
                            row![
                                icon(
                                    Icon::Hash,
                                    12.0,
                                    if selected { t.accent } else { t.text_muted },
                                ),
                                text(shorten(&tag, 18)).size(13).color(if selected {
                                    t.accent
                                } else {
                                    t.text_muted
                                }),
                                space::horizontal(),
                                text(count.to_string()).size(11).color(if selected {
                                    t.accent
                                } else {
                                    t.text_faint
                                }),
                            ]
                            .spacing(6)
                            .align_y(Center),
                        )
                        .on_press(Message::SelectView(View::Tag(tag.clone())))
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(style::tag_button(selected))
                        .boxed(),
                    );
                }
            }
        }

        let brand_tile = container(icon(Icon::Bookmark, 19.0, t.on_accent))
            .center(38)
            .style(style::round(t.accent));

        let footer_note: Element<'_, Message> = if let Some(note) = &self.storage_note {
            text(shorten(note, 130))
                .size(11)
                .line_height(1.3)
                .color(t.danger)
                .boxed()
        } else {
            text(format!("{total} bookmarks · autosaved"))
                .size(11)
                .color(t.text_faint)
                .boxed()
        };

        let content: Element<'_, Message> = if collapsed {
            let footer_tip = self
                .storage_note
                .clone()
                .unwrap_or_else(|| format!("{total} bookmarks · stored locally"));
            let footer = container(icon(
                if self.storage_note.is_some() {
                    Icon::CircleAlert
                } else {
                    Icon::CircleCheck
                },
                16.0,
                if self.storage_note.is_some() {
                    t.danger
                } else {
                    t.success
                },
            ))
            .center_x(Length::Fill)
            .padding(10)
            .style(style::panel);

            column![
                brand_tile,
                space().height(8),
                sidebar_toggle_button(t, true),
                space().height(12),
                scrollable(container(nav).padding(pad(0.0, 0.0, 8.0, 0.0)))
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .direction(style::scroll_direction())
                    .style(style::scrollable_style),
                nav_item_collapsed(
                    t,
                    String::from("Settings"),
                    Icon::Settings,
                    None,
                    t.accent,
                    self.show_settings,
                    Message::ToggleSettings,
                ),
                space().height(8),
                tooltip(footer, tooltip_box(footer_tip, t))
                    .position(TooltipPosition::Right)
                    .gap(8)
                    .boxed(),
            ]
            .height(Length::Fill)
            .width(Length::Fill)
            .align_x(Center)
            .boxed()
        } else {
            let brand = row![
                brand_tile,
                column![
                    text("bkmrk").size(24).font(bold()).color(t.text),
                    text("bookmarks, unpacked").size(11).color(t.text_muted),
                ]
                .spacing(1),
                space::horizontal(),
                sidebar_toggle_button(t, false),
            ]
            .spacing(11)
            .align_y(Center)
            .width(Length::Fill);

            let footer = container(
                column![
                    row![
                        icon(Icon::CircleCheck, 14.0, t.success),
                        text("Stored locally")
                            .size(12)
                            .font(bold())
                            .color(t.text_soft),
                    ]
                    .spacing(8)
                    .align_y(Center),
                    footer_note,
                ]
                .spacing(6),
            )
            .padding(12)
            .width(Length::Fill)
            .style(style::panel);

            let settings_item = container(nav_item(
                t,
                String::from("Settings"),
                Icon::Settings,
                None,
                t.accent,
                self.show_settings,
                Message::ToggleSettings,
            ))
            .padding(pad(0.0, 10.0, 0.0, 0.0));

            column![
                brand,
                space().height(18),
                scrollable(container(nav).padding(pad(0.0, 10.0, 8.0, 0.0)))
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .direction(style::scroll_direction())
                    .style(style::scrollable_style),
                settings_item,
                space().height(8),
                footer,
            ]
            .height(Length::Fill)
            .width(Length::Fill)
            .boxed()
        };

        container(content)
            .width(if collapsed { 76 } else { 246 })
            .height(Length::Fill)
            .padding(if collapsed {
                Padding::from([22, 10])
            } else {
                Padding::from([22, 16])
            })
            .style(style::sidebar)
            .boxed()
    }

    fn main(&self) -> Element<'_, Message> {
        if self.show_settings {
            return self.settings_view();
        }

        let top_row = if self.trash_open {
            self.trash_header()
        } else {
            self.toolbar()
        };
        let top: Element<'_, Message> = container(top_row)
            .width(Length::Fill)
            .padding(pad(TOOLBAR_TOP, 28.0, 12.0, 28.0))
            .boxed();

        let mut layout = column![top].width(Length::Fill).height(Length::Fill);
        if let Some(undo) = &self.undo_trash {
            layout = layout.push(
                container(self.undo_banner(undo))
                    .width(Length::Fill)
                    .padding(pad(0.0, 28.0, 12.0, 28.0))
                    .boxed(),
            );
        }

        let feed: Element<'_, Message> = container(if self.trash_open {
            self.trash_feed()
        } else {
            self.feed()
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(pad(0.0, 28.0, 24.0, 28.0))
        .boxed();

        let base = layout.push(feed).boxed();

        if self.trash_open || !self.search_open {
            return base;
        }

        let backdrop = column![
            space().height(TOOLBAR_TOP + CONTROL_HEIGHT),
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
                .on_press(Message::CloseSearch),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let dropdown_layer =
            container(container(opaque(self.search_dropdown())).width(DROPDOWN_WIDTH))
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(pad(TOOLBAR_TOP + DROPDOWN_OFFSET, 0.0, 0.0, 28.0));

        stack![base, backdrop, dropdown_layer]
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }

    fn undo_banner<'a>(&'a self, undo: &'a UndoTrash) -> Element<'a, Message> {
        let t = self.tones;
        container(
            row![
                icon(Icon::Trash, 15.0, t.text_soft),
                text(format!("Moved “{}” to Trash.", shorten(&undo.title, 54)))
                    .size(13)
                    .color(t.text),
                space::horizontal(),
                button(button_content(
                    row![
                        icon(Icon::RotateCcw, 13.0, t.accent),
                        text("Undo").size(13).font(bold()).color(t.accent),
                    ]
                    .spacing(6)
                    .align_y(Center),
                    32.0,
                ))
                .on_press(Message::UndoTrash)
                .height(32)
                .padding([0, 12])
                .style(style::secondary_button),
            ]
            .spacing(9)
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(style::notice(t.accent.scale_alpha(0.10)))
        .boxed()
    }

    fn trash_header(&self) -> Element<'_, Message> {
        let t = self.tones;
        let count = self.trash.len();
        let noun = if count == 1 { "item" } else { "items" };
        let empty_button: Element<'_, Message> = if count == 0 {
            button(button_content(
                row![
                    icon(Icon::Trash, 15.0, t.text_faint),
                    text("Empty trash").size(13).color(t.text_faint),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button)
            .boxed()
        } else {
            let label = if self.pending_empty_trash {
                "Click again to empty"
            } else {
                "Empty trash"
            };
            button(button_content(
                row![
                    icon(Icon::Trash, 15.0, t.danger),
                    text(label).size(13).font(bold()).color(t.danger),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::EmptyTrash)
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::danger_action_button)
            .boxed()
        };

        row![
            container(icon(Icon::Trash, 18.0, t.danger))
                .center(38)
                .style(style::round(t.danger.scale_alpha(0.14))),
            column![
                text("Trash").size(20).font(bold()).color(t.text),
                text(format!(
                    "{count} {noun} · restore or delete forever; items stay until you purge them"
                ))
                .size(11)
                .color(t.text_muted),
            ]
            .spacing(1),
            space::horizontal(),
            empty_button,
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill)
        .height(CONTROL_HEIGHT)
        .boxed()
    }

    fn trash_feed(&self) -> Element<'_, Message> {
        let t = self.tones;
        if self.trash.is_empty() {
            return container(
                column![
                    container(icon(Icon::Trash, 30.0, t.accent))
                        .center(72)
                        .style(style::round(t.accent.scale_alpha(0.14))),
                    text("Trash is empty").size(22).font(bold()).color(t.text),
                    text(
                        "Removed bookmarks wait here until you restore them or delete them forever."
                    )
                    .size(14)
                    .line_height(1.4)
                    .color(t.text_muted),
                    space().height(4),
                    button(
                        text("Back to bookmarks")
                            .size(13)
                            .font(bold())
                            .color(t.on_accent),
                    )
                    .on_press(Message::SelectView(View::All))
                    .padding([9, 14])
                    .style(style::primary_button),
                ]
                .align_x(Center)
                .spacing(9)
                .width(Length::Fixed(440.0)),
            )
            .center(Length::Fill)
            .padding(40)
            .boxed();
        }

        let mut rows = column![].spacing(12).width(Length::Fill);
        for item in &self.trash {
            rows = rows.push(self.trash_row(item));
        }
        scrollable(container(rows).padding(pad(0.0, 4.0, 24.0, 2.0)))
            .height(Length::Fill)
            .width(Length::Fill)
            .direction(style::scroll_direction())
            .style(style::scrollable_style)
            .boxed()
    }

    fn trash_row<'a>(&'a self, item: &'a storage::TrashItem) -> Element<'a, Message> {
        let t = self.tones;
        let bookmark = &item.bookmark;
        let id = bookmark.id;
        let accent = t.kind_accent(bookmark.kind);
        let read_only = bookmark.is_read_only();
        let pending_delete = self.pending_trash_delete == Some(id);
        let trashed: chrono::DateTime<chrono::Utc> = item.trashed_at.into();
        let trashed_label = format!("Trashed {}", trashed.format("%Y-%m-%d %H:%M UTC"));

        let mut title_row = row![bounded_text(
            shorten(&bookmark.title, 84),
            16.0,
            1.2,
            1,
            t.text,
            Length::Fill,
            true,
        )]
        .spacing(8)
        .align_y(Center)
        .width(Length::Fill);
        if read_only {
            title_row = title_row.push(
                container(
                    text(format!("Read-only · v{}", bookmark.schema_version))
                        .size(10)
                        .font(bold())
                        .color(t.danger),
                )
                .padding([3, 7])
                .style(style::pill(t.danger.scale_alpha(0.14)))
                .boxed(),
            );
        }

        let mut details = column![
            title_row,
            bounded_text(
                shorten(&bookmark.description, 150),
                12.0,
                1.35,
                2,
                t.text_muted,
                Length::Fill,
                false,
            ),
            row![
                kind_badge(t, bookmark.kind),
                text(shorten(&bookmark.site, 28))
                    .size(11)
                    .color(t.text_muted),
                text("·").size(11).color(t.text_faint),
                text(compact_url(&bookmark.url))
                    .size(11)
                    .color(t.text_faint),
                text("·").size(11).color(t.text_faint),
                text(trashed_label).size(11).color(t.text_faint),
            ]
            .spacing(6)
            .align_y(Center),
        ]
        .spacing(5)
        .width(Length::Fill);
        if !bookmark.tags.is_empty() {
            let tags = bookmark
                .tags
                .iter()
                .take(4)
                .map(|tag| format!("#{tag}"))
                .collect::<Vec<_>>()
                .join(" ");
            details = details.push(text(tags).size(11).color(t.text_faint).boxed());
        }

        let restore_button = button(button_content(
            row![
                icon(Icon::RotateCcw, 14.0, t.accent),
                text("Restore").size(13).font(bold()).color(t.accent),
            ]
            .spacing(7)
            .align_y(Center),
            CONTROL_HEIGHT,
        ))
        .on_press(Message::RestoreFromTrash(id))
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .style(style::secondary_button);

        let delete_button: Element<'a, Message> = if read_only {
            button(button_content(
                row![
                    icon(Icon::Trash, 14.0, t.text_faint),
                    text("Delete forever").size(13).color(t.text_faint),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button)
            .boxed()
        } else {
            button(button_content(
                row![
                    icon(Icon::Trash, 14.0, t.danger),
                    text(if pending_delete {
                        "Delete forever?"
                    } else {
                        "Delete forever"
                    })
                    .size(13)
                    .font(bold())
                    .color(t.danger),
                ]
                .spacing(7)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::PermanentDeleteFromTrash(id))
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::danger_action_button)
            .boxed()
        };

        container(
            row![
                container(icon(kind_icon(bookmark.kind), 18.0, accent))
                    .center(40)
                    .style(style::round(accent.scale_alpha(0.14))),
                details,
                restore_button,
                delete_button,
            ]
            .spacing(12)
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding(14)
        .width(Length::Fill)
        .style(style::panel)
        .boxed()
    }

    fn settings_view(&self) -> Element<'_, Message> {
        let t = self.tones;
        let starters = self
            .library
            .bookmarks
            .iter()
            .filter(|bookmark| bookmark.starter && !bookmark.is_read_only())
            .count();
        let total = self.library.bookmarks.len();

        let back = button(
            row![
                icon(Icon::ArrowLeft, 14.0, t.text_soft),
                text("Back to bookmarks")
                    .size(12)
                    .font(bold())
                    .color(t.text_soft),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .on_press(Message::CloseSettings)
        .padding([8, 12])
        .style(style::secondary_button);

        let header = row![
            column![
                text("Settings").size(30).font(bold()).color(t.text),
                text("Appearance and library housekeeping.")
                    .size(13)
                    .color(t.text_muted),
            ]
            .spacing(3),
            space::horizontal(),
            back,
        ]
        .align_y(Center)
        .width(Length::Fill);

        let mut theme_rows = column![].spacing(10).width(Length::Fill);
        for (row_index, chunk) in self.themes.chunks(3).enumerate() {
            let mut cards = row![].spacing(10).width(Length::Fill);
            for (column_index, candidate) in chunk.iter().enumerate() {
                let index = row_index * 3 + column_index;
                cards = cards.push(self.theme_card(index, candidate));
            }
            for _ in chunk.len()..3 {
                cards = cards.push(space().width(Length::Fill).boxed());
            }
            theme_rows = theme_rows.push(cards);
        }

        let theme_section = container(
            column![
                row![
                    icon(Icon::Palette, 18.0, t.accent),
                    column![
                        text("Theme").size(18).font(bold()).color(t.text),
                        text("Switch between iced's built-in themes or bkmrk's midnight palette.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                    space::horizontal(),
                    text(format!("{} themes", self.themes.len()))
                        .size(11)
                        .color(t.text_faint),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                space().height(2),
                theme_rows,
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let mut folder_body = column![
            text(
                "Your bookmark records, Trash, and local images live in this folder — the unit to sync with Syncthing. Settings, device state, and image caches stay on this device."
            )
            .size(12)
            .line_height(1.4)
            .color(t.text_muted),
            row![
                icon(Icon::HardDrive, 14.0, t.text_soft),
                text(self.paths.library.display().to_string())
                    .size(12)
                    .color(t.text_soft)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Center)
            .width(Length::Fill),
            row![
                button(
                    row![
                        icon(Icon::HardDrive, 14.0, t.accent),
                        text("Change folder…").size(13).font(bold()).color(t.accent),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .on_press(Message::PickLibraryFolder)
                .padding([9, 14])
                .style(style::secondary_button),
                text("Opening or moving into an existing library asks first.")
                    .size(11)
                    .color(t.text_faint),
            ]
            .spacing(12)
            .align_y(Center)
            .boxed(),
        ]
        .spacing(12)
        .width(Length::Fill);

        if let Some(error) = &self.settings_error {
            folder_body = folder_body.push(
                container(
                    row![
                        icon(Icon::CircleAlert, 14.0, t.danger),
                        text(error.clone()).size(12).font(bold()).color(t.danger),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(style::notice(t.danger.scale_alpha(0.12)))
                .boxed(),
            );
        }

        if let Some(notice) = &self.settings_notice {
            folder_body = folder_body.push(
                container(
                    row![
                        icon(Icon::CircleCheck, 14.0, t.success),
                        text(notice.clone()).size(12).font(bold()).color(t.success),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(style::notice(t.success.scale_alpha(0.12)))
                .boxed(),
            );
        }

        let folder_section = container(
            column![
                row![
                    icon(Icon::HardDrive, 18.0, t.accent),
                    column![
                        text("Library folder").size(18).font(bold()).color(t.text),
                        text("Synced with Syncthing; caches and settings stay device-local.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                folder_body,
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let mut library_body = column![
            text(
                "bkmrk planted a starter shelf on first launch. Removing the samples moves their bookmark records to Trash, where you can restore them or empty Trash to delete them permanently; unused sample artwork is removed by a later cleanup, and bookmarks you added are never touched."
            )
            .size(12)
            .line_height(1.4)
            .color(t.text_muted),
        ]
        .spacing(12)
        .width(Length::Fill);

        if starters > 0 {
            library_body = library_body.push(
                row![
                    button(
                        row![
                            icon(Icon::Trash, 14.0, t.danger),
                            text(format!(
                                "Remove {starters} sample {}",
                                if starters == 1 {
                                    "bookmark"
                                } else {
                                    "bookmarks"
                                }
                            ))
                            .size(13)
                            .font(bold())
                            .color(t.danger),
                        ]
                        .spacing(7)
                        .align_y(Center),
                    )
                    .on_press(Message::RemoveStarterBookmarks)
                    .padding([9, 14])
                    .style(style::danger_action_button),
                    text("One click · no confirmation")
                        .size(11)
                        .color(t.text_faint),
                ]
                .spacing(12)
                .align_y(Center)
                .boxed(),
            );
        } else {
            library_body = library_body.push(
                row![
                    icon(Icon::CircleCheck, 14.0, t.success),
                    text("Starter shelf cleared — this library is entirely yours.")
                        .size(12)
                        .font(bold())
                        .color(t.text_soft),
                ]
                .spacing(8)
                .align_y(Center)
                .boxed(),
            );
        }

        library_body = library_body.push(
            row![
                icon(Icon::HardDrive, 12.0, t.text_faint),
                text(format!(
                    "{total} {} in the library · {}",
                    if total == 1 { "bookmark" } else { "bookmarks" },
                    self.paths.library.display()
                ))
                .size(11)
                .color(t.text_faint),
            ]
            .spacing(6)
            .align_y(Center)
            .boxed(),
        );

        let starter_section = container(
            column![
                row![
                    icon(Icon::Sparkles, 18.0, t.accent),
                    column![
                        text("Starter bookmarks")
                            .size(18)
                            .font(bold())
                            .color(t.text),
                        text("A one-click clean-up for the bundled sample shelf.")
                            .size(12)
                            .color(t.text_muted),
                    ]
                    .spacing(3),
                    space::horizontal(),
                    container(
                        text(format!("{starters} of {total}"))
                            .size(11)
                            .font(bold())
                            .color(if starters > 0 { t.accent } else { t.success }),
                    )
                    .padding([4, 9])
                    .style(style::pill(if starters > 0 {
                        t.accent.scale_alpha(0.14)
                    } else {
                        t.success.scale_alpha(0.14)
                    },)),
                ]
                .spacing(10)
                .align_y(Center)
                .width(Length::Fill),
                library_body,
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::panel);

        let body = scrollable(
            column![theme_section, folder_section, starter_section]
                .spacing(16)
                .padding(pad(0.0, 4.0, 24.0, 2.0))
                .width(Length::Fill),
        )
        .height(Length::Fill)
        .width(Length::Fill)
        .direction(style::scroll_direction())
        .style(style::scrollable_style);

        container(
            column![header, space().height(4), body]
                .spacing(14)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(pad(24.0, 28.0, 0.0, 28.0))
        .boxed()
    }

    fn theme_card<'a>(&'a self, index: usize, candidate: &'a Theme) -> Element<'a, Message> {
        let t = self.tones;
        let selected = index == self.theme_index;
        let preview = style::Tones::from_theme(candidate);
        let label = theme::name(candidate);
        let mark: Element<'a, Message> = if selected {
            icon(Icon::Check, 14.0, t.accent)
        } else {
            space().width(0).boxed()
        };

        let swatches = row![
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.bg)),
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.bg_panel)),
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.accent)),
            container(space())
                .width(15)
                .height(15)
                .style(style::swatch(preview.kind_accent(Kind::Manga))),
        ]
        .spacing(4);

        button(
            column![
                row![
                    text(shorten(&label, 24))
                        .size(13)
                        .font(if selected { bold() } else { Font::default() })
                        .color(t.text),
                    space::horizontal(),
                    mark,
                ]
                .align_y(Center)
                .width(Length::Fill),
                swatches,
            ]
            .spacing(8)
            .width(Length::Fill),
        )
        .on_press(Message::SetTheme(index))
        .width(Length::Fill)
        .padding([10, 12])
        .style(style::theme_card(selected))
        .boxed()
    }

    fn toolbar(&self) -> Element<'_, Message> {
        let t = self.tones;
        let trailing: Element<'_, Message> = if self.search.is_empty() {
            container(text("/").size(11).color(t.text_muted))
                .padding([0, 7])
                .style(style::key_badge)
                .boxed()
        } else {
            button(icon(Icon::X, 16.0, t.text_muted))
                .on_press(Message::ClearSearch)
                .padding([4, 4])
                .style(style::ghost_button)
                .boxed()
        };

        let search_shell = container(
            row![
                press_to_open(
                    row![
                        icon(Icon::Search, 16.0, t.text_muted),
                        text_input("Search title, tag, site…", &self.search)
                            .id(Id::new(SEARCH_INPUT_ID))
                            .on_input(Message::SearchChanged)
                            .padding(0)
                            .size(FIELD_TEXT_SIZE)
                            .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                            .width(Length::Fill)
                            .style(style::bare_field),
                    ]
                    .spacing(10)
                    .align_y(Center)
                    .width(Length::Fill)
                    .height(CONTROL_HEIGHT),
                    Message::SearchFocused,
                ),
                trailing,
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill)
            .height(CONTROL_HEIGHT),
        )
        .width(Length::Fill)
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .align_y(Center)
        .style(style::search_box(self.search_open));

        let sort_button = button(button_content(
            row![
                icon(Icon::ArrowUpDown, 14.0, t.text_soft),
                text("Sort").size(12).color(t.text_muted),
                text(self.sort.label()).size(13).font(bold()).color(t.text),
            ]
            .spacing(8)
            .align_y(Center),
            CONTROL_HEIGHT,
        ))
        .on_press(Message::CycleSort)
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .style(style::secondary_button);

        let add_button = button(button_content(
            row![
                icon(Icon::Plus, 16.0, t.on_accent),
                text("Add bookmark")
                    .size(14)
                    .font(bold())
                    .color(t.on_accent),
            ]
            .spacing(8)
            .align_y(Center),
            CONTROL_HEIGHT,
        ))
        .on_press(Message::OpenAddModal)
        .height(CONTROL_HEIGHT)
        .padding([0, 14])
        .style(style::primary_button);

        row![search_shell, sort_button, add_button]
            .spacing(8)
            .align_y(Center)
            .width(Length::Fill)
            .boxed()
    }

    fn search_dropdown(&self) -> Element<'_, Message> {
        let t = self.tones;

        let header = container(
            row![
                text("Narrow your search").size(13).color(t.text_muted),
                space::horizontal(),
                button(button_content(
                    text("Close").size(13).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(Message::CloseSearch)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::ghost_button),
            ]
            .align_y(Center)
            .width(Length::Fill),
        )
        .padding(pad(0.0, 16.0, 0.0, 16.0))
        .width(Length::Fill);

        let mut rows = column![header.boxed()].width(Length::Fill);
        for (example, explanation) in SEARCH_SUGGESTIONS {
            rows = rows.push(
                button(button_content(
                    row![
                        text(example).size(14).font(bold()).color(t.accent),
                        space::horizontal(),
                        text(explanation).size(14).color(t.text_muted),
                    ]
                    .align_y(Center)
                    .width(Length::Fill),
                    CONTROL_HEIGHT,
                ))
                .on_press(Message::ApplySearchSuggestion(example))
                .width(Length::Fill)
                .height(CONTROL_HEIGHT)
                .padding([0, 16])
                .style(style::suggestion_row)
                .boxed(),
            );
        }

        container(rows)
            .width(DROPDOWN_WIDTH)
            .padding(pad(8.0, 0.0, 8.0, 0.0))
            .style(style::dropdown)
            .boxed()
    }

    fn add_modal(&self) -> Element<'_, Message> {
        opaque(
            mouse_area(
                container(opaque(self.add_dialog()))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center(Length::Fill)
                    .style(style::modal_backdrop),
            )
            .on_press(Message::CloseAddModal),
        )
        .capture_scroll(true)
        .boxed()
    }

    fn library_switch_modal(&self) -> Element<'_, Message> {
        let t = self.tones;
        let Some(target) = &self.library_switch else {
            return space().boxed();
        };
        let body = column![
            row![
                text("Library folder already in use")
                    .size(20)
                    .font(bold())
                    .color(t.text),
                space::horizontal(),
                button(button_content(
                    icon(Icon::X, 16.0, t.text_soft),
                    CONTROL_HEIGHT,
                ))
                .on_press(Message::CancelLibrarySwitch)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button),
            ]
            .align_y(Center)
            .width(Length::Fill),
            text(format!(
                "{} already contains a bkmrk library.",
                target.display()
            ))
            .size(13)
            .line_height(1.35)
            .color(t.text_soft)
            .width(Length::Fill),
            text("Open existing switches to that library and leaves your current folder untouched. Move current library here merges your bookmarks into the target without replacing its items, then switches. Both folders stay on disk.")
                .size(12)
                .line_height(1.45)
                .color(t.text_muted)
                .width(Length::Fill),
            row![
                space::horizontal(),
                button(button_content(
                    text("Cancel").size(14).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(Message::CancelLibrarySwitch)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button),
                button(button_content(
                    text("Open existing").size(14).color(t.text),
                    CONTROL_HEIGHT,
                ))
                .on_press(Message::OpenExistingLibrary)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::secondary_button),
                button(button_content(
                    text("Move current library here").size(14).font(bold()).color(t.on_accent),
                    CONTROL_HEIGHT,
                ))
                .on_press(Message::MoveLibraryHere)
                .height(CONTROL_HEIGHT)
                .padding([0, 14])
                .style(style::primary_button),
            ]
            .spacing(10)
            .align_y(Center)
            .width(Length::Fill),
        ]
        .spacing(16)
        .width(Length::Fill);

        opaque(
            mouse_area(
                container(opaque(
                    container(body)
                        .width(MODAL_WIDTH)
                        .padding(24)
                        .style(style::modal_dialog),
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .center(Length::Fill)
                .style(style::modal_backdrop),
            )
            .on_press(Message::CancelLibrarySwitch),
        )
        .capture_scroll(true)
        .boxed()
    }

    fn add_dialog(&self) -> Element<'_, Message> {
        let t = self.tones;
        let editing = self.editing.is_some();

        let header = row![
            text(if editing {
                "Edit bookmark"
            } else {
                "Add bookmark"
            })
            .size(22)
            .font(bold())
            .color(t.text),
            space::horizontal(),
            button(button_content(
                icon(Icon::X, 16.0, t.text_soft),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::CloseAddModal)
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button),
        ]
        .align_y(Center)
        .width(Length::Fill);

        let link_field = column![
            text("Link").size(14).font(bold()).color(t.text),
            text_input(
                "Paste a link — X post, image, manga, article…",
                &self.url_input,
            )
            .id(Id::new(URL_INPUT_ID))
            .on_input(Message::UrlChanged)
            .on_submit(Message::SubmitUrl)
            .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
            .size(FIELD_TEXT_SIZE)
            .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
            .width(Length::Fill)
            .style(style::field),
        ]
        .spacing(6)
        .width(Length::Fill);

        let (upload_label, upload_color) = match &self.modal_image {
            Some(path) => {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("image");
                (format!("Selected: {}", shorten(name, 34)), t.accent)
            }
            None => (
                String::from(if editing {
                    "Replace image from your device"
                } else {
                    "Add image from your device"
                }),
                t.text_soft,
            ),
        };

        let upload_button = button(
            container(
                row![
                    icon(Icon::ImagePlus, 18.0, upload_color),
                    text(upload_label).size(14).color(upload_color),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .width(Length::Fill)
            .height(80.0)
            .align_x(Center)
            .align_y(Center),
        )
        .on_press(Message::PickImageFile)
        .width(Length::Fill)
        .height(80.0)
        .padding([0, 14])
        .style(style::upload_button);

        let title_field = column![
            text("Title").size(14).font(bold()).color(t.text),
            text_input("Leave blank to use the page title", &self.title_input,)
                .on_input(Message::TitleChanged)
                .on_submit(Message::SubmitUrl)
                .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
                .size(FIELD_TEXT_SIZE)
                .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                .width(Length::Fill)
                .style(style::field),
        ]
        .spacing(6)
        .width(Length::Fill);

        let tags_field = column![
            text("Tags").size(14).font(bold()).color(t.text),
            text_input("design, reading", &self.tags_input)
                .on_input(Message::TagsChanged)
                .on_submit(Message::SubmitUrl)
                .padding(pad(FIELD_PADDING_Y, 14.0, FIELD_PADDING_Y, 14.0,))
                .size(FIELD_TEXT_SIZE)
                .line_height(LineHeight::Absolute(Pixels(FIELD_LINE_HEIGHT)))
                .width(Length::Fill)
                .style(style::field),
        ]
        .spacing(6)
        .width(Length::Fill);

        let favorite = container(
            checkbox(self.add_favorite)
                .label("Add to favorites")
                .on_toggle(Message::ToggleAddFavorite)
                .size(18.0)
                .spacing(10.0)
                .text_size(14.0)
                .style(style::checkbox_style),
        )
        .height(CONTROL_HEIGHT)
        .align_y(Center);

        let footer = row![
            space::horizontal(),
            button(button_content(
                text("Cancel").size(14).color(t.text),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::CloseAddModal)
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::secondary_button),
            button(button_content(
                row![
                    icon(
                        if editing { Icon::Check } else { Icon::Plus },
                        16.0,
                        t.on_accent,
                    ),
                    text(if editing {
                        "Save changes"
                    } else {
                        "Add bookmark"
                    })
                    .size(14)
                    .font(bold())
                    .color(t.on_accent),
                ]
                .spacing(8)
                .align_y(Center),
                CONTROL_HEIGHT,
            ))
            .on_press(Message::SubmitUrl)
            .height(CONTROL_HEIGHT)
            .padding([0, 14])
            .style(style::primary_button),
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill);

        let mut form =
            column![header.boxed(), link_field.boxed(), upload_button.boxed()].spacing(16);
        if let Some(error) = &self.add_error {
            form = form.push(
                container(text(error).size(12).color(t.danger))
                    .width(Length::Fill)
                    .boxed(),
            );
        }
        form = form.push(title_field.boxed());
        form = form.push(tags_field.boxed());
        form = form.push(favorite.boxed());
        form = form.push(footer.boxed());

        container(form.width(Length::Fill))
            .width(MODAL_WIDTH)
            .padding(24)
            .style(style::modal_dialog)
            .boxed()
    }

    fn feed(&self) -> Element<'_, Message> {
        let visible = self.visible();
        let _ = self.tones;

        if visible.is_empty() {
            return self.empty_state();
        }

        let mut rows = column![].spacing(18).width(Length::Fill);
        for pair in visible.chunks(2) {
            let left = self.card(pair[0]);
            let right: Element<'_, Message> = match pair.get(1) {
                Some(second) => self.card(second),
                None => space::horizontal().boxed(),
            };
            rows = rows.push(row![left, right].spacing(18).width(Length::Fill));
        }

        scrollable(container(rows).padding(pad(0.0, 4.0, 24.0, 2.0)))
            .height(Length::Fill)
            .width(Length::Fill)
            .direction(style::scroll_direction())
            .style(style::scrollable_style)
            .boxed()
    }

    fn empty_state(&self) -> Element<'_, Message> {
        let t = self.tones;
        let searching = !self.search.is_empty();
        let filtered = !matches!(self.view, View::All);

        let (glyph, title, description) = if searching {
            (
                Icon::SearchX,
                format!("No matches for “{}”", shorten(&self.search, 28)),
                String::from("Try another word, or clear the search to see the whole shelf."),
            )
        } else if filtered {
            (
                self.view_icon(),
                format!("Nothing in {} yet", self.view.title()),
                String::from("Use “Add bookmark” to save a link or an image."),
            )
        } else {
            (
                Icon::Bookmark,
                String::from("Your shelf is empty"),
                String::from("Use “Add bookmark” to save a link or an image."),
            )
        };

        let mut actions = row![].spacing(10).align_y(Center);
        if searching {
            actions = actions.push(
                button(
                    text("Clear search")
                        .size(13)
                        .font(bold())
                        .color(t.on_accent),
                )
                .on_press(Message::ClearSearch)
                .padding([9, 14])
                .style(style::primary_button)
                .boxed(),
            );
        }
        if filtered {
            actions = actions.push(
                button(
                    text("Show all bookmarks")
                        .size(13)
                        .font(bold())
                        .color(t.text_soft),
                )
                .on_press(Message::SelectView(View::All))
                .padding([9, 14])
                .style(style::secondary_button)
                .boxed(),
            );
        }

        container(
            column![
                container(icon(glyph, 30.0, t.accent))
                    .center(72)
                    .style(style::round(t.accent.scale_alpha(0.14))),
                text(title).size(22).font(bold()).color(t.text),
                text(description)
                    .size(14)
                    .line_height(1.4)
                    .color(t.text_muted),
                space().height(4),
                actions,
            ]
            .align_x(Center)
            .spacing(9)
            .width(Length::Fixed(440.0)),
        )
        .center(Length::Fill)
        .padding(40)
        .boxed()
    }

    fn view_icon(&self) -> Icon {
        match &self.view {
            View::All => Icon::LayoutGrid,
            View::Favorites => Icon::Star,
            View::Kind(kind) => kind_icon(*kind),
            View::Tag(_) => Icon::Tag,
        }
    }

    fn card<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let kind = bookmark.kind;
        let restricted = has_restricted_tag(&bookmark.tags);
        let _ = self.tones;

        let card: Element<'a, Message> = if restricted && self.hovered_card != Some(bookmark.id) {
            self.restricted_cover(bookmark)
        } else {
            let main: Element<'a, Message> = match kind {
                Kind::Tweet => self.tweet_main(bookmark),
                Kind::Image => self.image_main(bookmark),
                Kind::Manga => self.manga_main(bookmark),
                Kind::Video => self.video_main(bookmark),
                Kind::Article | Kind::Link => self.text_main(bookmark),
            };

            let body = column![
                self.meta_row(bookmark),
                container(main)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .clip(true),
                container(self.tags_row(bookmark))
                    .width(Length::Fill)
                    .clip(true),
                divider(kind),
                self.footer(bookmark),
            ]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill);

            let inner: Element<'a, Message> = match kind {
                Kind::Image | Kind::Video => {
                    let preview = if kind == Kind::Image {
                        self.image_preview(bookmark)
                    } else {
                        self.video_preview(bookmark)
                    };
                    column![
                        container(preview)
                            .width(Length::Fill)
                            .padding(pad(10.0, 10.0, 0.0, 10.0)),
                        container(body)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .padding(pad(12.0, 16.0, 12.0, 16.0)),
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .boxed()
                }
                _ => container(body)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(pad(16.0, 18.0, 14.0, 18.0))
                    .boxed(),
            };

            container(inner)
                .width(Length::Fill)
                .height(CARD_HEIGHT)
                .clip(true)
                .style(style::card(kind))
                .boxed()
        };

        if restricted {
            mouse_area(card)
                .on_enter(Message::CardHovered(bookmark.id))
                .on_exit(Message::CardUnhovered(bookmark.id))
                .boxed()
        } else {
            card
        }
    }

    fn restricted_cover<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let kind = bookmark.kind;
        let accent = t.kind_accent(kind);

        let background: Element<'a, Message> = match self.images.get(&bookmark.id) {
            Some(ImageSlot::Ready { blurred, .. }) => image(blurred.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Cover)
                .border_radius(18)
                .boxed(),
            _ => container(
                container(icon(kind_icon(kind), 84.0, accent.scale_alpha(0.28))).center(120),
            )
            .center(Length::Fill)
            .boxed(),
        };

        let veil = container(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(style::restricted_veil);

        let hint = container(
            column![
                container(text("+18").size(20).font(bold()).color(t.accent))
                    .center(64)
                    .style(style::round(t.accent.scale_alpha(0.22))),
                text("Hover to reveal").size(13).font(bold()).color(t.text),
                row![
                    icon(Icon::Eye, 13.0, t.text_soft),
                    text("Sensitive content").size(11).color(t.text_soft),
                ]
                .spacing(5)
                .align_y(Center),
            ]
            .spacing(9)
            .align_x(Center),
        )
        .center(Length::Fill);

        container(
            stack![background, veil, hint]
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(CARD_HEIGHT)
        .clip(true)
        .style(style::card(kind))
        .boxed()
    }

    fn meta_row<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let kind = bookmark.kind;
        let mut meta = row![
            kind_badge(t, kind),
            bounded_text(
                shorten(&bookmark.site, 24),
                12.0,
                1.2,
                1,
                t.text_muted,
                Length::Fill,
                false,
            ),
        ]
        .spacing(8)
        .align_y(Center)
        .width(Length::Fill);

        let show_preview_status = !matches!(kind, Kind::Image | Kind::Video);
        if bookmark.is_read_only() {
            let warning = container(
                row![
                    icon(Icon::CircleAlert, 11.0, t.danger),
                    text(format!("Read-only · v{}", bookmark.schema_version))
                        .size(10)
                        .font(bold())
                        .color(t.danger),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([3, 7])
            .style(style::pill(t.danger.scale_alpha(0.14)));
            meta = meta.push(
                tooltip(warning, tooltip_box(read_only_message(bookmark), t))
                    .position(TooltipPosition::Bottom)
                    .gap(6)
                    .boxed(),
            );
        } else if show_preview_status && self.enriching.contains(&bookmark.id) {
            meta = meta.push(
                text("Updating preview…")
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        } else if show_preview_status && self.preview_failed.contains(&bookmark.id) {
            meta = meta.push(
                text("Preview unavailable")
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        } else if kind == Kind::Image
            && let Some(ImageSlot::Ready { width, height, .. }) = self.images.get(&bookmark.id)
        {
            meta = meta.push(
                text(format!("{width} × {height}"))
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        }

        meta.boxed()
    }

    fn tweet_main<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let name = bookmark
            .author
            .clone()
            .or_else(|| bookmark.handle.as_ref().map(|handle| format!("@{handle}")))
            .unwrap_or_else(|| String::from("X post"));
        let handle_line = bookmark
            .handle
            .as_ref()
            .map(|handle| format!("@{handle}"))
            .unwrap_or_else(|| String::from("on X"));
        let initial = name
            .chars()
            .find(|character| character.is_alphanumeric())
            .map(|character| character.to_uppercase().collect::<String>())
            .unwrap_or_else(|| String::from("X"));

        let header = row![
            container(text(initial).size(16).font(bold()).color(t.on_accent))
                .center(38)
                .style(style::round(t.kind_accent(Kind::Tweet))),
            column![
                bounded_text(shorten(&name, 30), 14.0, 1.2, 1, t.text, Length::Fill, true),
                bounded_text(handle_line, 12.0, 1.2, 1, t.text_muted, Length::Fill, false,),
            ]
            .spacing(1)
            .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Center)
        .width(Length::Fill);

        let mut main = column![header].spacing(8).width(Length::Fill);
        let description_lines = if bookmark.image_url.is_some() { 2 } else { 4 };

        main = main.push(bounded_text(
            shorten(&bookmark.description, 200),
            13.0,
            1.4,
            description_lines,
            t.text_soft,
            Length::Fill,
            false,
        ));

        if bookmark.image_url.is_some() {
            match self.images.get(&bookmark.id) {
                Some(ImageSlot::Ready { handle, .. }) => {
                    main = main.push(
                        image(handle.clone())
                            .width(Length::Fill)
                            .height(104)
                            .content_fit(ContentFit::Cover)
                            .border_radius(10)
                            .boxed(),
                    );
                }
                Some(ImageSlot::Loading) => {
                    main = main.push(
                        container(
                            column![
                                spinner(self.spinner_phase, 18.0, t.text_faint),
                                text("Loading media…").size(11).color(t.text_faint),
                            ]
                            .spacing(4)
                            .align_x(Center),
                        )
                        .width(Length::Fill)
                        .height(64)
                        .align_x(Center)
                        .align_y(Center)
                        .style(style::media(t.kind_accent(Kind::Tweet).scale_alpha(0.08)))
                        .boxed(),
                    );
                }
                _ => {}
            }
        }

        let embed_line = bookmark
            .stats
            .clone()
            .map(|stats| shorten(&stats, 66))
            .unwrap_or_else(|| compact_url(&bookmark.url));
        main = main.push(
            container(
                row![
                    container(icon(Icon::Twitter, 14.0, t.kind_accent(Kind::Tweet)))
                        .center(30)
                        .style(style::round(t.kind_accent(Kind::Tweet).scale_alpha(0.16))),
                    column![
                        text("Embedded post")
                            .size(11)
                            .font(bold())
                            .color(t.text_soft),
                        bounded_text(embed_line, 11.0, 1.2, 1, t.text_faint, Length::Fill, false,),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                ]
                .spacing(9)
                .align_y(Center),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(style::media(t.kind_accent(Kind::Tweet).scale_alpha(0.07)))
            .boxed(),
        );

        main.boxed()
    }

    fn image_main<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        column![
            bounded_text(
                shorten(&bookmark.title, 64),
                17.0,
                1.2,
                2,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(
                shorten(&bookmark.description, 110),
                12.0,
                1.35,
                2,
                t.text_muted,
                Length::Fill,
                false,
            ),
        ]
        .spacing(5)
        .width(Length::Fill)
        .boxed()
    }

    fn video_main<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let mut details = column![
            bounded_text(
                shorten(&bookmark.title, 64),
                17.0,
                1.2,
                2,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(
                shorten(&bookmark.description, 110),
                12.0,
                1.35,
                2,
                t.text_muted,
                Length::Fill,
                false,
            ),
        ]
        .spacing(5)
        .width(Length::Fill);

        if let Some(stats) = &bookmark.stats {
            details = details.push(bounded_text(
                shorten(stats, 36),
                11.0,
                1.2,
                1,
                t.text_faint,
                Length::Fill,
                false,
            ));
        }

        details.boxed()
    }

    fn manga_main<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let accent = t.kind_accent(Kind::Manga);
        let cover: Element<'a, Message> = match self.images.get(&bookmark.id) {
            Some(ImageSlot::Ready { handle, .. }) => image(handle.clone())
                .width(104)
                .height(146)
                .content_fit(ContentFit::Cover)
                .border_radius(10)
                .boxed(),
            Some(ImageSlot::Loading) => manga_cover_placeholder(t, true, self.spinner_phase),
            _ => manga_cover_placeholder(t, false, self.spinner_phase),
        };

        let author_line = bookmark
            .author
            .clone()
            .map(|author| shorten(&author, 34))
            .unwrap_or_else(|| shorten(&bookmark.site, 34));

        let mut details = column![
            bounded_text(
                shorten(&bookmark.title, 56),
                17.0,
                1.2,
                3,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(author_line, 12.0, 1.2, 1, t.text_muted, Length::Fill, false,),
        ]
        .spacing(5)
        .width(Length::Fill);

        if let Some(meta) = &bookmark.meta {
            details = details.push(
                container(bounded_text(
                    shorten(meta, 30),
                    10.0,
                    1.2,
                    1,
                    accent,
                    Length::Fit.max(180.0),
                    true,
                ))
                .padding([4, 8])
                .style(style::pill(accent.scale_alpha(0.14)))
                .boxed(),
            );
        }

        details = details.push(bounded_text(
            shorten(&bookmark.description, 142),
            12.0,
            1.35,
            4,
            t.text_soft,
            Length::Fill,
            false,
        ));

        if let Some(stats) = &bookmark.stats {
            details = details.push(bounded_text(
                shorten(stats, 34),
                11.0,
                1.2,
                1,
                t.text_faint,
                Length::Fill,
                false,
            ));
        }

        row![cover, details]
            .spacing(12)
            .width(Length::Fill)
            .align_y(iced::Top)
            .boxed()
    }

    fn text_main<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let kind = bookmark.kind;
        let accent = t.kind_accent(kind);
        let host = compact_url(&bookmark.url);

        let source = container(
            row![
                container(icon(kind_icon(kind), 13.0, accent))
                    .center(30)
                    .style(style::round(accent.scale_alpha(0.16))),
                column![
                    bounded_text(
                        shorten(&bookmark.site, 30),
                        12.0,
                        1.2,
                        1,
                        t.text_soft,
                        Length::Fill,
                        true,
                    ),
                    bounded_text(host, 11.0, 1.2, 1, t.text_faint, Length::Fill, false,),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(9)
            .align_y(Center),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(style::media(accent.scale_alpha(0.07)));

        column![
            bounded_text(
                shorten(&bookmark.title, 76),
                17.0,
                1.2,
                3,
                t.text,
                Length::Fill,
                true,
            ),
            bounded_text(
                shorten(&bookmark.description, 190),
                12.0,
                1.4,
                5,
                t.text_muted,
                Length::Fill,
                false,
            ),
            space().height(2),
            source,
        ]
        .spacing(6)
        .width(Length::Fill)
        .boxed()
    }

    fn image_preview<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        match self.images.get(&bookmark.id) {
            Some(ImageSlot::Ready { handle, .. }) => image(handle.clone())
                .width(Length::Fill)
                .height(IMAGE_PREVIEW_HEIGHT)
                .content_fit(ContentFit::Cover)
                .border_radius(12)
                .boxed(),
            Some(ImageSlot::Failed) => media_placeholder(
                t,
                "Image preview unavailable",
                Icon::ImageOff,
                false,
                self.spinner_phase,
                IMAGE_PREVIEW_HEIGHT,
            ),
            _ => media_placeholder(
                t,
                "Loading image…",
                Icon::Loader,
                true,
                self.spinner_phase,
                IMAGE_PREVIEW_HEIGHT,
            ),
        }
    }

    fn video_preview<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        match self.images.get(&bookmark.id) {
            Some(ImageSlot::Ready { handle, .. }) => container(
                iced::widget::stack![
                    image(handle.clone())
                        .width(Length::Fill)
                        .height(VIDEO_PREVIEW_HEIGHT)
                        .content_fit(ContentFit::Cover)
                        .border_radius(12),
                    container(
                        container(icon(Icon::Play, 20.0, t.text))
                            .center(46)
                            .style(style::round(Color::from_rgba8(0x08, 0x0D, 0x14, 0.84)))
                    )
                    .center(Length::Fill),
                ]
                .width(Length::Fill)
                .height(VIDEO_PREVIEW_HEIGHT),
            )
            .boxed(),
            Some(ImageSlot::Failed) => media_placeholder(
                t,
                "Video preview unavailable",
                Icon::VideoOff,
                false,
                self.spinner_phase,
                VIDEO_PREVIEW_HEIGHT,
            ),
            Some(ImageSlot::Loading) => media_placeholder(
                t,
                "Loading video preview…",
                Icon::Loader,
                true,
                self.spinner_phase,
                VIDEO_PREVIEW_HEIGHT,
            ),
            None if bookmark.image_url.is_some() || self.enriching.contains(&bookmark.id) => {
                media_placeholder(
                    t,
                    "Loading video preview…",
                    Icon::Loader,
                    true,
                    self.spinner_phase,
                    VIDEO_PREVIEW_HEIGHT,
                )
            }
            None => media_placeholder(
                t,
                "Video preview unavailable",
                Icon::VideoOff,
                false,
                self.spinner_phase,
                VIDEO_PREVIEW_HEIGHT,
            ),
        }
    }

    fn tags_row<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let mut tags = row![].spacing(6).align_y(Center).width(Length::Fill);
        for tag in bookmark.tags.iter().take(3) {
            tags = tags.push(
                button(
                    row![
                        icon(Icon::Hash, 10.0, t.text_soft),
                        bounded_text(
                            shorten(tag, 14),
                            11.0,
                            1.2,
                            1,
                            t.text_soft,
                            Length::Fit.max(84.0),
                            false,
                        ),
                    ]
                    .spacing(3)
                    .align_y(Center),
                )
                .on_press(Message::SelectView(View::Tag(tag.clone())))
                .padding([3, 7])
                .style(style::chip_button)
                .boxed(),
            );
        }
        if bookmark.tags.len() > 3 {
            tags = tags.push(
                text(format!("+{}", bookmark.tags.len() - 3))
                    .size(11)
                    .color(t.text_faint)
                    .boxed(),
            );
        }
        tags.boxed()
    }

    fn footer<'a>(&'a self, bookmark: &'a Bookmark) -> Element<'a, Message> {
        let t = self.tones;
        let id = bookmark.id;
        let read_only = bookmark.is_read_only();
        let pending_delete = self.pending_delete == Some(id);
        let star_color = if read_only {
            t.text_faint
        } else if bookmark.favorite {
            t.star
        } else {
            t.text_muted
        };
        let edit_color = if read_only {
            t.text_faint
        } else {
            t.text_muted
        };
        let delete_color = if read_only {
            t.text_faint
        } else {
            t.text_muted
        };
        let delete_content: Element<'static, Message> = if pending_delete {
            text("Remove?").size(12).color(t.danger).boxed()
        } else {
            icon(Icon::Trash, 16.0, delete_color)
        };

        let star_button = button(icon(Icon::Star, 17.0, star_color))
            .padding([4, 8])
            .style(style::ghost_button);
        let edit_button = button(icon(Icon::Pencil, 16.0, edit_color))
            .padding([4, 8])
            .style(style::ghost_button);
        let delete_button = button(delete_content)
            .padding([5, 8])
            .style(style::danger_button);

        let star_item: Element<'a, Message> = if read_only {
            star_button.boxed()
        } else {
            star_button.on_press(Message::ToggleFavorite(id)).boxed()
        };
        let edit_item: Element<'a, Message> = if read_only {
            edit_button.boxed()
        } else {
            edit_button.on_press(Message::OpenEditModal(id)).boxed()
        };
        let delete_item: Element<'a, Message> = if read_only {
            delete_button.boxed()
        } else {
            delete_button.on_press(Message::Delete(id)).boxed()
        };

        row![
            star_item,
            edit_item,
            delete_item,
            space::horizontal(),
            button(
                row![
                    text("Open").size(12).font(bold()).color(t.text_soft),
                    icon(Icon::ExternalLink, 13.0, t.text_soft),
                ]
                .spacing(5)
                .align_y(Center),
            )
            .on_press(Message::Open(id))
            .padding([6, 11])
            .style(style::secondary_button),
        ]
        .spacing(4)
        .align_y(Center)
        .width(Length::Fill)
        .boxed()
    }
}

fn button_content<'a, W>(content: W, height: f32) -> Element<'a, Message>
where
    W: Widget<Message, Theme, iced::Renderer> + 'a,
{
    container(content).height(height).align_y(Center).boxed()
}

struct PressToOpen<W> {
    content: W,
    message: Message,
}

impl<W> widget::Meta for PressToOpen<W> {}

impl<W, Renderer> widget::Widget<Message, Theme, Renderer> for PressToOpen<W>
where
    W: widget::Widget<Message, Theme, Renderer>,
{
    fn tag(&self) -> tree::Tag {
        self.content.tag()
    }

    fn state(&self) -> tree::State {
        self.content.state()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);
        tree.size = tree.children[0].size;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();

        self.content
            .operate(tree, layout, viewport, renderer, operation);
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
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();

        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) && cursor.is_over(layout.bounds())
        {
            shell.publish(self.message.clone());
        }

        self.content
            .update(tree, event, layout, cursor, renderer, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let (layout, tree) = layout.iter(&tree.children).next().unwrap();

        self.content
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        let (layout, tree) = layout.iter(&tree.children).next().unwrap();

        self.content
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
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
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();

        self.content
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}

fn press_to_open<W>(content: W, message: Message) -> PressToOpen<W>
where
    W: widget::Widget<Message, Theme, iced::Renderer>,
{
    PressToOpen { content, message }
}

fn bounded_text(
    content: String,
    size: f32,
    line_height: f32,
    max_lines: usize,
    color: Color,
    width: Length,
    is_bold: bool,
) -> Element<'static, Message> {
    let visible_height = size * line_height * max_lines as f32;
    // iced passes the widget height straight to cosmic-text as its height
    // limit, and cosmic-text's height check uses the font size rather than the
    // configured line height when deciding where to ellipsize. Keep the text's
    // own height within the current font-size line bucket for exactly
    // `max_lines` lines, then reserve the full styled line height in the
    // clipped container around it.
    let ellipsis_height = (((max_lines + 1) as f32 * size) - 0.5)
        .min(visible_height - 0.5)
        .max(size);

    let mut label = text(content)
        .size(size)
        .line_height(line_height)
        .color(color)
        .width(width)
        .height(Length::Fixed(ellipsis_height))
        .ellipsis(Ellipsis::End)
        .wrapping(Wrapping::WordOrGlyph);

    if is_bold {
        label = label.font(bold());
    }

    container(label)
        .width(width)
        .height(Length::Fixed(visible_height))
        .clip(true)
        .boxed()
}

fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding {
        top,
        right,
        bottom,
        left,
    }
}

fn read_only_message(bookmark: &Bookmark) -> String {
    format!(
        "This bookmark uses schema version {}; this app supports version {}. Update bkmrk to edit, refresh, star, or delete it.",
        bookmark.schema_version, CURRENT_SCHEMA_VERSION
    )
}

fn parse_tags(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_string)
        .collect()
}

fn has_restricted_tag(tags: &[String]) -> bool {
    tags.iter()
        .any(|tag| tag.eq_ignore_ascii_case("+18") || tag.eq_ignore_ascii_case("18+"))
}

fn section_label(label: &'static str, t: style::Tones) -> Element<'static, Message> {
    container(text(label).size(10).font(bold()).color(t.text_faint))
        .padding([2, 10])
        .boxed()
}

fn nav_item(
    t: style::Tones,
    label: String,
    icon_kind: Icon,
    count: Option<usize>,
    accent: Color,
    selected: bool,
    message: Message,
) -> Element<'static, Message> {
    let mut row = row![
        container(icon(icon_kind, 13.0, accent))
            .center(24)
            .style(style::round(accent.scale_alpha(0.16))),
        text(label)
            .size(14)
            .font(if selected { bold() } else { Font::default() })
            .color(if selected { t.text } else { t.text_soft }),
        space::horizontal(),
    ]
    .spacing(10)
    .align_y(Center);

    if let Some(count) = count {
        row = row.push(
            text(count.to_string())
                .size(11)
                .color(if selected { accent } else { t.text_faint })
                .boxed(),
        );
    }

    button(row)
        .on_press(message)
        .width(Length::Fill)
        .padding([7, 9])
        .style(style::nav_button(accent, selected))
        .boxed()
}

fn nav_item_collapsed(
    t: style::Tones,
    label: String,
    icon_kind: Icon,
    count: Option<usize>,
    accent: Color,
    selected: bool,
    message: Message,
) -> Element<'static, Message> {
    let mut content = column![icon(
        icon_kind,
        18.0,
        if selected { accent } else { t.text_soft },
    )]
    .align_x(Center)
    .spacing(2)
    .width(Length::Fill);

    if let Some(count) = count {
        content = content.push(
            text(count.to_string())
                .size(9)
                .color(if selected { accent } else { t.text_faint })
                .boxed(),
        );
    }

    let button = button(container(content).center_x(Length::Fill).padding([5, 0]))
        .on_press(message)
        .width(Length::Fill)
        .padding([5, 4])
        .style(style::nav_button(accent, selected));

    let tip = match count {
        Some(count) => format!("{label} · {count}"),
        None => label,
    };

    tooltip(button, tooltip_box(tip, t))
        .position(TooltipPosition::Right)
        .gap(8)
        .boxed()
}

fn sidebar_toggle_button(t: style::Tones, collapsed: bool) -> Element<'static, Message> {
    let (icon_kind, label) = if collapsed {
        (Icon::PanelOpen, "Expand sidebar")
    } else {
        (Icon::PanelClose, "Collapse sidebar")
    };

    let button = button(icon(icon_kind, 17.0, t.text_muted))
        .on_press(Message::ToggleSidebar)
        .padding([6, 6])
        .style(style::ghost_button);

    tooltip(button, tooltip_box(label, t))
        .position(TooltipPosition::Bottom)
        .gap(8)
        .boxed()
}

fn tooltip_box(label: impl Into<String>, t: style::Tones) -> Element<'static, Message> {
    container(text(label.into()).size(11).color(t.text_soft))
        .padding([5, 8])
        .style(style::tooltip)
        .boxed()
}

fn kind_badge(t: style::Tones, kind: Kind) -> Element<'static, Message> {
    let accent = t.kind_accent(kind);
    container(
        row![
            icon(kind_icon(kind), 11.0, accent),
            text(kind.label()).size(10).font(bold()).color(accent),
        ]
        .spacing(5)
        .align_y(Center),
    )
    .padding([4, 8])
    .style(style::pill(accent.scale_alpha(0.15)))
    .boxed()
}

fn divider<'a>(kind: Kind) -> Element<'a, Message> {
    container(space())
        .width(Length::Fill)
        .height(1)
        .style(move |theme| container::Style {
            background: Some(
                style::Tones::from_theme(theme)
                    .kind_border(kind)
                    .scale_alpha(0.8)
                    .into(),
            ),
            ..container::Style::default()
        })
        .boxed()
}

fn manga_cover_placeholder(
    t: style::Tones,
    loading: bool,
    phase: usize,
) -> Element<'static, Message> {
    let accent = t.kind_accent(Kind::Manga);
    let glyph: Element<'static, Message> = if loading {
        spinner(phase, 26.0, accent)
    } else {
        icon(Icon::BookOpen, 30.0, accent)
    };
    container(
        column![
            glyph,
            text(if loading { "Loading…" } else { "No cover" })
                .size(9)
                .color(t.text_faint),
        ]
        .spacing(4)
        .align_x(Center),
    )
    .width(104)
    .height(146)
    .align_x(Center)
    .align_y(Center)
    .style(style::media(accent.scale_alpha(0.1)))
    .boxed()
}

fn media_placeholder(
    t: style::Tones,
    label: &'static str,
    icon_kind: Icon,
    loading: bool,
    phase: usize,
    height: f32,
) -> Element<'static, Message> {
    let glyph: Element<'static, Message> = if loading {
        spinner(phase, 24.0, t.text_faint)
    } else {
        icon(icon_kind, 24.0, t.text_faint)
    };
    container(
        column![glyph, text(label).size(12).color(t.text_muted),]
            .spacing(4)
            .align_x(Center),
    )
    .width(Length::Fill)
    .height(height)
    .align_x(Center)
    .align_y(Center)
    .style(style::media(t.bg_field))
    .boxed()
}

struct Spinner {
    phase: usize,
    size: f32,
    color: Color,
}

impl widget::Meta for Spinner {}

impl<Message, Theme, Renderer> widget::Widget<Message, Theme, Renderer> for Spinner
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fixed(self.size),
            height: Length::Fixed(self.size),
        }
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) {
        tree.size = layout::atomic(limits, Length::Fixed(self.size), Length::Fixed(self.size));
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        const DOTS: usize = 8;
        let bounds = layout.bounds();
        let center_x = bounds.x + bounds.width / 2.0;
        let center_y = bounds.y + bounds.height / 2.0;
        let radius = self.size * 0.30;
        let dot = (self.size * 0.15).max(2.0);
        let phase = self.phase % DOTS;

        for index in 0..DOTS {
            let angle =
                index as f32 * std::f32::consts::TAU / DOTS as f32 - std::f32::consts::FRAC_PI_2;
            let step = (index + DOTS - phase) % DOTS;
            let alpha = 0.16 + 0.84 * (step as f32 / (DOTS - 1) as f32);
            let x = center_x + angle.cos() * radius - dot / 2.0;
            let y = center_y + angle.sin() * radius - dot / 2.0;

            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x,
                        y,
                        width: dot,
                        height: dot,
                    },
                    border: Border {
                        radius: (dot / 2.0).into(),
                        ..Border::default()
                    },
                    ..renderer::Quad::default()
                },
                self.color.scale_alpha(alpha),
            );
        }
    }
}

fn spinner(phase: usize, size: f32, color: Color) -> Element<'static, Message> {
    Spinner { phase, size, color }.boxed()
}

#[derive(Debug, Clone, Copy)]
enum Icon {
    Bookmark,
    LayoutGrid,
    Star,
    Twitter,
    Image,
    BookOpen,
    Clapperboard,
    Newspaper,
    Link,
    Tag,
    Hash,
    Settings,
    PanelClose,
    PanelOpen,
    Plus,
    ImagePlus,
    X,
    Trash,
    ExternalLink,
    Check,
    ArrowLeft,
    ArrowUpDown,
    CircleCheck,
    CircleAlert,
    Loader,
    ImageOff,
    VideoOff,
    Play,
    Palette,
    HardDrive,
    Sparkles,
    Search,
    SearchX,
    Eye,
    Pencil,
    RotateCcw,
}

fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Tweet => Icon::Twitter,
        Kind::Image => Icon::Image,
        Kind::Manga => Icon::BookOpen,
        Kind::Video => Icon::Clapperboard,
        Kind::Article => Icon::Newspaper,
        Kind::Link => Icon::Link,
    }
}

fn icon(kind: Icon, size: f32, color: Color) -> Element<'static, Message> {
    let glyph = match kind {
        Icon::Bookmark => lucide::bookmark::<Theme>(),
        Icon::LayoutGrid => lucide::layout_grid::<Theme>(),
        Icon::Star => lucide::star::<Theme>(),
        Icon::Twitter => lucide::twitter::<Theme>(),
        Icon::Image => lucide::image::<Theme>(),
        Icon::BookOpen => lucide::book_open::<Theme>(),
        Icon::Clapperboard => lucide::clapperboard::<Theme>(),
        Icon::Newspaper => lucide::newspaper::<Theme>(),
        Icon::Link => lucide::link::<Theme>(),
        Icon::Tag => lucide::tag::<Theme>(),
        Icon::Hash => lucide::hash::<Theme>(),
        Icon::Settings => lucide::settings::<Theme>(),
        Icon::PanelClose => lucide::panel_left_close::<Theme>(),
        Icon::PanelOpen => lucide::panel_left_open::<Theme>(),
        Icon::Plus => lucide::plus::<Theme>(),
        Icon::ImagePlus => lucide::image_plus::<Theme>(),
        Icon::X => lucide::x::<Theme>(),
        Icon::Trash => lucide::trash::<Theme>(),
        Icon::ExternalLink => lucide::external_link::<Theme>(),
        Icon::Check => lucide::check::<Theme>(),
        Icon::ArrowLeft => lucide::arrow_left::<Theme>(),
        Icon::ArrowUpDown => lucide::arrow_up_down::<Theme>(),
        Icon::CircleCheck => lucide::circle_check::<Theme>(),
        Icon::CircleAlert => lucide::circle_alert::<Theme>(),
        Icon::Loader => lucide::loader_circle::<Theme>(),
        Icon::ImageOff => lucide::image_off::<Theme>(),
        Icon::VideoOff => lucide::video_off::<Theme>(),
        Icon::Play => lucide::play::<Theme>(),
        Icon::Palette => lucide::palette::<Theme>(),
        Icon::HardDrive => lucide::hard_drive::<Theme>(),
        Icon::Sparkles => lucide::sparkles::<Theme>(),
        Icon::Search => lucide::search::<Theme>(),
        Icon::SearchX => lucide::search_x::<Theme>(),
        Icon::Eye => lucide::eye::<Theme>(),
        Icon::Pencil => lucide::pencil::<Theme>(),
        Icon::RotateCcw => lucide::rotate_ccw::<Theme>(),
    };

    glyph.size(size).line_height(1.0).color(color).boxed()
}

fn bold() -> Font {
    Font {
        weight: font::Weight::Bold,
        ..Font::default()
    }
}

fn compact_url(url: &str) -> String {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return String::from("local file");
    };
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    shorten(rest.trim_end_matches('/'), 42)
}

fn shorten(text: &str, limit: usize) -> String {
    let mut characters = text.chars();
    if characters.clone().count() <= limit {
        return text.to_string();
    }
    let mut output: String = characters.by_ref().take(limit.saturating_sub(1)).collect();
    output.push('…');
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_split_on_commas_and_trimmed() {
        assert_eq!(
            parse_tags(" design, reading ,, #rust "),
            vec![
                String::from("design"),
                String::from("reading"),
                String::from("#rust")
            ]
        );
    }

    #[test]
    fn long_text_is_shortened_on_character_boundaries() {
        assert_eq!(shorten("bookmarks", 6), "bookm…");
        assert_eq!(shorten("短い", 6), "短い");
        assert_eq!(shorten("日本語のテキスト", 4), "日本語…");
    }

    #[test]
    fn compact_urls_drop_the_scheme_and_www() {
        assert_eq!(
            compact_url("https://www.example.com/notes/tools/"),
            "example.com/notes/tools"
        );
        assert_eq!(compact_url("/home/me/photo.png"), "local file");
    }

    #[test]
    fn restricted_tags_are_detected() {
        assert!(has_restricted_tag(&[String::from("+18")]));
        assert!(has_restricted_tag(&[String::from("18+")]));
        assert!(has_restricted_tag(&[
            String::from("design"),
            String::from("+18")
        ]));
        assert!(!has_restricted_tag(&[String::from("design")]));
        assert!(!has_restricted_tag(&[]));
    }
}
