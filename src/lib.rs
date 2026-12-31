//! bkmrk — a bookmarks shelf that unpacks links into the right shape.
//!
//! The app is one iced TEA screen: a sidebar for views, a link composer, and a
//! responsive one-to-three-column feed of kind-aware cards (tweet embeds,
//! photo tiles, manga entries, video previews, and reading links).

pub use bkmrk_core as core;

pub mod cli;
mod feed_window;
mod fonts;
mod loader;
mod storage;
mod style;
mod theme;
mod tokens;
mod update;
mod views;
mod widgets;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration as StdDuration, Instant};

use iced::font::{self, Font};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::image::Handle;
use iced::widget::text_editor;
use iced::{Animation, Element, Point, Size, Subscription, Task, Theme, time, window};
use iced_fonts::LUCIDE_FONT_BYTES;
use tokio::sync::Semaphore;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, PreviewData, is_restricted_tag};
use crate::core::query::{self, Sort, View};
use crate::core::store::{ImportSummary, Library, MAX_TAGS, normalize_tag};
use crate::storage::{ArchiveImportSummary, LogLevel, Settings};
use crate::update::{
    AddFormMessage, ImportMessage, LibrarySwitchMessage, SearchMessage, SettingsMessage,
    StartupData, SwitchedLibrary, UpdateMessage, UpdateState, UpdateSupport,
};
use crate::widgets::CollapsibleSection;

pub(crate) use tokens::{
    CARD_GAP, CARD_HEIGHT, CONTROL_HEIGHT, DROPDOWN_OFFSET, DROPDOWN_WIDTH, FIELD_LINE_HEIGHT,
    FIELD_PADDING_Y, FIELD_TEXT_SIZE, IMAGE_PREVIEW_HEIGHT, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    MODAL_WIDTH, TOOLBAR_TOP, VIDEO_PREVIEW_HEIGHT,
};
pub(crate) const SIDEBAR_ANIMATION_DURATION: StdDuration = StdDuration::from_millis(220);
pub(crate) const RESTRICTED_REVEAL_DURATION: StdDuration = StdDuration::from_millis(180);
pub(crate) const URL_INPUT_ID: &str = "bkmrk-url-input";
pub(crate) const TAGS_INPUT_ID: &str = "bkmrk-tags-input";
pub(crate) const SEARCH_INPUT_ID: &str = "bkmrk-search-input";
pub(crate) const NOTES_INPUT_ID: &str = "bkmrk-notes-input";
/// Maximum number of image/preview tasks allowed to run at once.
pub(crate) const ENRICH_CONCURRENCY: usize = 6;
/// Byte budget for decoded image handles kept offscreen for instant reuse.
pub(crate) const OFFSCREEN_IMAGE_BUDGET: usize = 48 * 1024 * 1024;
/// Build the sidebar width animation from its logical collapsed state.
pub(crate) fn sidebar_animation(collapsed: bool) -> Animation<f32> {
    Animation::new(if collapsed { 0.0 } else { 1.0 })
        .duration(SIDEBAR_ANIMATION_DURATION)
        .easing(iced::animation::Easing::EaseInOut)
}

/// Crossfade used when a restricted card is revealed on hover.
pub(crate) fn restricted_reveal_animation() -> Animation<f32> {
    Animation::new(0.0)
        .duration(RESTRICTED_REVEAL_DURATION)
        .easing(iced::animation::Easing::EaseOutCubic)
}

/// Built-in tag suggestions shown even when the library has no matching tags.
pub(crate) const DEFAULT_TAG_SUGGESTIONS: &[&str] = &["+18"];
/// Maximum number of tag suggestion chips shown in the Add/Edit dialog.
pub(crate) const TAG_SUGGESTION_LIMIT: usize = 6;

type LogReloadHandle = tracing_subscriber::reload::Handle<
    tracing::level_filters::LevelFilter,
    tracing_subscriber::Registry,
>;

static LOG_RELOAD: OnceLock<LogReloadHandle> = OnceLock::new();

/// Start the desktop application.
pub fn run() -> iced::Result {
    let paths = storage::default_paths();
    let log_level = storage::load_log_level(&paths);
    let _log_guard = init_logging(&paths, log_level);
    install_panic_hook();
    let pid = std::process::id();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        pid,
        log_level = log_level.label(),
        config = %paths.config_dir.display(),
        cache = %paths.cache_dir.display(),
        library = %paths.library.display(),
        "bkmrk starting"
    );

    let instance_lock = match storage::acquire_instance_lock(&paths) {
        Ok(lock) => lock,
        Err(error) => {
            tracing::warn!(
                pid,
                lock = %paths.lock_file().display(),
                error = %error,
                "bkmrk did not open"
            );
            eprintln!("bkmrk: {error}");
            std::process::exit(1);
        }
    };
    fonts::restrict_system_fonts();
    let instance_lock = Arc::new(std::sync::Mutex::new(Some(instance_lock)));
    let boot = move || {
        let lock = instance_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        App::with_instance_lock(lock)
    };

    let result = iced::application(boot, App::update, App::view)
        .title("bkmrk — bookmarks, unpacked")
        .theme(theme)
        .window(window::Settings {
            size: Size::new(1340.0, 880.0),
            min_size: Some(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
            ..window::Settings::default()
        })
        .antialiasing(true)
        .subscription(App::subscription)
        .run();
    match &result {
        Ok(_) => tracing::info!(pid, "bkmrk closed"),
        Err(error) => tracing::error!(pid, error = %error, "bkmrk closed with error"),
    }
    result
}

pub(crate) fn init_logging(
    paths: &storage::Paths,
    level: LogLevel,
) -> Option<tracing_appender::non_blocking::WorkerGuard> {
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
    let (filter, reload_handle) = tracing_subscriber::reload::Layer::new(level.level_filter());
    let initialized = tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false),
        )
        .try_init()
        .is_ok();
    if initialized {
        let _ = LOG_RELOAD.set(reload_handle);
    }
    Some(guard)
}

/// Update the active logging filter without restarting the app.
pub(crate) fn apply_log_level(level: LogLevel) {
    if let Some(handle) = LOG_RELOAD.get()
        && let Err(error) = handle.reload(level.level_filter())
    {
        eprintln!("bkmrk: couldn't update the log level: {error}");
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "application panicked");
        default_hook(info);
    }));
}

fn theme(state: &App) -> Theme {
    state.active_theme().clone()
}

#[derive(Debug, Clone)]
pub(crate) enum ImageSlot {
    Loading,
    Deferred,
    Ready {
        handle: Handle,
        blurred: Handle,
        width: u32,
        height: u32,
    },
    Failed,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LibrarySwitchAction {
    OpenExisting,
    MoveToEmpty,
    MergeHere,
}

/// Existing bookmark that matches the link currently being saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DuplicateWarning {
    pub(crate) id: Uuid,
    pub(crate) title: String,
    pub(crate) url: String,
}

/// State for the Add/Edit bookmark dialog. Its presence encodes that the modal
/// is open; `editing` distinguishes editing an existing bookmark from adding.
pub(crate) struct AddForm {
    pub(crate) editing: Option<Uuid>,
    pub(crate) url_input: String,
    pub(crate) title_input: String,
    pub(crate) tags: Vec<String>,
    pub(crate) tag_draft: text_editor::Content,
    pub(crate) notes: text_editor::Content,
    pub(crate) favorite: bool,
    pub(crate) image: Option<PathBuf>,
    pub(crate) duplicate: Option<DuplicateWarning>,
    pub(crate) refreshing_preview: bool,
}

impl AddForm {
    pub(crate) fn new() -> Self {
        Self {
            editing: None,
            url_input: String::new(),
            title_input: String::new(),
            tags: Vec::new(),
            tag_draft: text_editor::Content::new(),
            notes: text_editor::Content::new(),
            favorite: false,
            image: None,
            duplicate: None,
            refreshing_preview: false,
        }
    }
}

/// Which picker and copy an import dialog uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportKind {
    /// Netscape browser bookmark HTML.
    Browser,
    /// bkmrk portable export zip archive.
    Archive,
}

/// Final stats from a completed import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ImportOutcome {
    Browser(ImportSummary),
    Archive(ArchiveImportSummary),
}

/// Progress or final stats for a bookmark or archive import.
#[derive(Debug, Clone)]
pub(crate) enum ImportPhase {
    /// Parsing, validating, and saving imported bookmarks.
    Running,
    /// Import finished with a summary or an error message.
    Done(Result<ImportOutcome, String>),
}

/// State for the blocking import progress/results modal.
#[derive(Debug, Clone)]
pub(crate) struct ImportDialog {
    pub(crate) file_name: String,
    pub(crate) kind: ImportKind,
    pub(crate) phase: ImportPhase,
}

impl ImportDialog {
    pub(crate) fn is_running(&self) -> bool {
        matches!(self.phase, ImportPhase::Running)
    }
}

/// The single user-facing notification channel.
#[derive(Debug, Clone)]
pub(crate) enum Notice {
    Sidebar(String),
    AddForm(String),
    AddFormStatus(String),
    SettingsSuccess(String),
    SettingsError(String),
}

impl Notice {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Sidebar(message)
            | Self::AddForm(message)
            | Self::AddFormStatus(message)
            | Self::SettingsSuccess(message)
            | Self::SettingsError(message) => message,
        }
    }

    pub(crate) fn is_error(&self) -> bool {
        matches!(
            self,
            Self::Sidebar(_) | Self::AddForm(_) | Self::SettingsError(_)
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Message {
    LibraryLoaded(Result<StartupData, String>),
    AddForm(AddFormMessage),
    Search(SearchMessage),
    Settings(SettingsMessage),
    Import(ImportMessage),
    ToggleSection(CollapsibleSection),
    Update(UpdateMessage),
    LibrarySwitch(LibrarySwitchMessage),
    LibrarySwitched(Result<Box<SwitchedLibrary>, String>),
    SelectView(View),
    OpenTrash,
    RestoreFromTrash(Uuid),
    PermanentDeleteFromTrash(Uuid),
    EmptyTrash,
    UndoTrash,
    UndoExpired,
    CycleSort,
    ToggleFavorite(Uuid),
    DragStart(Uuid),
    DragOver(Uuid),
    DragLeave(Uuid),
    CursorMoved(Point),
    Drop,
    Delete(Uuid),
    Open(Uuid),
    OpenFinished {
        id: Uuid,
        result: Result<(), String>,
    },
    CardHovered(Uuid),
    CardUnhovered(Uuid),
    PreviewFetched {
        id: Uuid,
        version: u64,
        result: Result<PreviewData, String>,
        manual: bool,
    },
    ImageLoaded {
        id: Uuid,
        version: u64,
        result: Result<loader::LoadedBookmarkImage, String>,
        manual: bool,
    },
    RetryImage(Uuid),
    FeedScrolled {
        offset_y: f32,
        width: f32,
        height: f32,
    },
    FeedResized {
        width: f32,
        height: f32,
    },
    BookmarkSaved {
        id: Uuid,
        version: u64,
        result: Result<Box<storage::SaveOutcome>, String>,
    },
    AnimationFrame(Instant),
    Dismiss,
    FontLoaded(Result<(), font::Error>),
}

pub(crate) struct UndoTrash {
    pub(crate) id: Uuid,
    pub(crate) title: String,
    pub(crate) expires_at: Instant,
}

pub(crate) struct App {
    pub(crate) loading: bool,
    pub(crate) library: Library,
    pub(crate) saved_hashes: HashMap<Uuid, String>,
    pub(crate) network_enabled: bool,
    pub(crate) paths: storage::Paths,
    pub(crate) view: View,
    pub(crate) sort: Sort,
    pub(crate) search: String,
    pub(crate) search_open: bool,
    pub(crate) add_form: Option<AddForm>,
    pub(crate) notice: Option<Notice>,
    pub(crate) images: HashMap<Uuid, ImageSlot>,
    pub(crate) offscreen_image_lru: VecDeque<Uuid>,
    pub(crate) offscreen_image_budget: usize,
    pub(crate) enriching: HashSet<Uuid>,
    pub(crate) preview_failed: HashSet<Uuid>,
    pub(crate) request_seq: u64,
    pub(crate) image_versions: HashMap<Uuid, u64>,
    pub(crate) preview_versions: HashMap<Uuid, u64>,
    pub(crate) save_versions: HashMap<Uuid, u64>,
    pub(crate) pending_saves: HashMap<Uuid, Bookmark>,
    pub(crate) enrich_semaphore: Arc<Semaphore>,
    pub(crate) hovered_card: Option<Uuid>,
    pub(crate) restricted_reveals: HashMap<Uuid, Animation<f32>>,
    pub(crate) dragging: Option<Uuid>,
    pub(crate) drag_over: Option<Uuid>,
    pub(crate) cursor: Option<Point>,
    pub(crate) pending_delete: Option<Uuid>,
    pub(crate) trash: Vec<storage::TrashItem>,
    pub(crate) trash_open: bool,
    pub(crate) undo_trash: Option<UndoTrash>,
    pub(crate) pending_trash_delete: Option<Uuid>,
    pub(crate) pending_empty_trash: bool,
    pub(crate) themes: Vec<Theme>,
    pub(crate) theme_index: usize,
    pub(crate) settings: Settings,
    pub(crate) update_support: UpdateSupport,
    pub(crate) update_state: UpdateState,
    pub(crate) update_check_seq: u64,
    pub(crate) show_settings: bool,
    pub(crate) sidebar_collapsed: bool,
    pub(crate) sidebar_animation: Animation<f32>,
    pub(crate) animation_now: Instant,
    pub(crate) collapsed_sections: HashSet<CollapsibleSection>,
    pub(crate) library_switch: Option<PathBuf>,
    pub(crate) library_switching: bool,
    pub(crate) exporting: bool,
    pub(crate) importing: bool,
    pub(crate) import_dialog: Option<ImportDialog>,
    pub(crate) visible_ids: Vec<Uuid>,
    pub(crate) visible_dirty: bool,
    pub(crate) feed_scroll_y: f32,
    pub(crate) feed_width: f32,
    pub(crate) feed_height: f32,
    pub(crate) instance_lock: Option<storage::InstanceLock>,
    pub(crate) restart_released_lock: bool,
}

impl App {
    #[cfg(test)]
    fn new() -> (Self, Task<Message>) {
        Self::with_instance_lock(None)
    }

    fn with_instance_lock(instance_lock: Option<storage::InstanceLock>) -> (Self, Task<Message>) {
        let paths = storage::default_paths();
        let settings = Settings::default();
        let themes = theme::catalog();
        let theme_index = theme::resolve_index(settings.theme_id, &settings.theme);
        let sidebar_collapsed = settings.sidebar_collapsed;
        let sidebar_animation = sidebar_animation(sidebar_collapsed);
        style::set_corner_radius(settings.corner_radius);

        let app = Self {
            loading: true,
            library: Library::new(),
            saved_hashes: HashMap::new(),
            network_enabled: false,
            paths: paths.clone(),
            view: View::All,
            sort: Sort::Custom,
            search: String::new(),
            search_open: false,
            add_form: None,
            notice: None,
            images: HashMap::new(),
            offscreen_image_lru: VecDeque::new(),
            offscreen_image_budget: OFFSCREEN_IMAGE_BUDGET,
            enriching: HashSet::new(),
            preview_failed: HashSet::new(),
            request_seq: 0,
            image_versions: HashMap::new(),
            preview_versions: HashMap::new(),
            save_versions: HashMap::new(),
            pending_saves: HashMap::new(),
            enrich_semaphore: Arc::new(Semaphore::new(ENRICH_CONCURRENCY)),
            hovered_card: None,
            restricted_reveals: HashMap::new(),
            dragging: None,
            drag_over: None,
            cursor: None,
            pending_delete: None,
            trash: Vec::new(),
            trash_open: false,
            undo_trash: None,
            pending_trash_delete: None,
            pending_empty_trash: false,
            themes,
            theme_index,
            settings,
            update_support: update::current_install_support(),
            update_state: UpdateState::Idle,
            update_check_seq: 0,
            show_settings: false,
            sidebar_collapsed,
            sidebar_animation,
            animation_now: Instant::now(),
            collapsed_sections: HashSet::new(),
            library_switch: None,
            library_switching: false,
            exporting: false,
            importing: false,
            import_dialog: None,
            visible_ids: Vec::new(),
            visible_dirty: true,
            feed_scroll_y: 0.0,
            feed_width: 0.0,
            feed_height: MIN_WINDOW_HEIGHT,
            instance_lock,
            restart_released_lock: false,
        };

        let startup = Task::perform(update::load_startup(paths), Message::LibraryLoaded);
        let font_task = font::load(LUCIDE_FONT_BYTES).map(Message::FontLoaded);
        (app, Task::batch([font_task, startup]))
    }

    pub(crate) fn active_theme(&self) -> &Theme {
        self.themes.get(self.theme_index).unwrap_or(&self.themes[0])
    }

    pub(crate) fn tones(&self) -> style::Tones {
        style::Tones::from_theme(self.active_theme())
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.dispatch(message)
    }

    fn subscription(&self) -> Subscription<Message> {
        if self.loading {
            return Subscription::none();
        }
        let keys = keyboard::listen()
            .with((
                self.add_form.is_some() || self.importing || self.import_dialog.is_some(),
                self.show_settings,
                self.trash_open,
            ))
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
                                Some(Message::Search(SearchMessage::Focused))
                            }
                            Key::Character(character)
                                if !modal_open
                                    && modifiers.command()
                                    && character.as_str().eq_ignore_ascii_case("l") =>
                            {
                                Some(Message::AddForm(AddFormMessage::Open))
                            }
                            Key::Character(character)
                                if search_enabled
                                    && !modifiers.command()
                                    && !modifiers.alt()
                                    && character.as_str() == "/" =>
                            {
                                Some(Message::Search(SearchMessage::Focused))
                            }
                            Key::Named(Named::Escape) => Some(Message::Dismiss),
                            _ => None,
                        }
                    }
                    _ => None,
                },
            );

        let mut subscriptions = vec![keys];
        if self.dragging.is_some() {
            subscriptions.push(iced::event::listen_with(drag_events));
        }
        if self.undo_trash.is_some() {
            subscriptions
                .push(time::every(StdDuration::from_millis(500)).map(|_| Message::UndoExpired));
        }
        if self.animations_active() {
            subscriptions.push(window::frames().map(Message::AnimationFrame));
        }
        Subscription::batch(subscriptions)
    }

    fn view(&self) -> Element<'_, Message> {
        views::view(self)
    }

    pub(crate) fn section_open(&self, section: CollapsibleSection) -> bool {
        !self.collapsed_sections.contains(&section)
    }

    pub(crate) fn sidebar_progress(&self) -> f32 {
        self.sidebar_animation
            .interpolate(self.animation_now)
            .clamp(0.0, 1.0)
    }

    pub(crate) fn animations_active(&self) -> bool {
        self.sidebar_animation.is_animating(self.animation_now)
            || self
                .restricted_reveals
                .values()
                .any(|animation| animation.is_animating(self.animation_now))
    }

    pub(crate) fn restricted_reveal_progress(&self, id: Uuid) -> f32 {
        self.restricted_reveals
            .get(&id)
            .map(|animation| animation.interpolate(self.animation_now).clamp(0.0, 1.0))
            .unwrap_or(0.0)
    }

    pub(crate) fn clear_hovered_card(&mut self) {
        self.hovered_card = None;
        self.restricted_reveals.clear();
    }

    pub(crate) fn clear_card_hover(&mut self, id: Uuid) {
        if self.hovered_card == Some(id) {
            self.hovered_card = None;
        }
        self.restricted_reveals.remove(&id);
    }

    pub(crate) fn toggle_section(&mut self, section: CollapsibleSection) {
        if !self.collapsed_sections.remove(&section) {
            self.collapsed_sections.insert(section);
        }
    }

    pub(crate) fn clear_drag(&mut self) {
        self.dragging = None;
        self.drag_over = None;
        self.cursor = None;
    }

    pub(crate) fn invalidate_visible(&mut self) {
        self.visible_dirty = true;
    }

    pub(crate) fn sync_visible(&mut self) {
        if self.visible_dirty {
            self.visible_ids = query::select_with_options(
                &self.library.bookmarks,
                &self.view,
                &self.search,
                self.sort,
                self.settings.hide_restricted_in_all,
            )
            .into_iter()
            .map(|bookmark| bookmark.id)
            .collect();
            self.visible_dirty = false;
        }
    }

    pub(crate) fn notice_for_sidebar(&self) -> Option<&str> {
        self.notice.as_ref().and_then(|notice| match notice {
            Notice::Sidebar(message) => Some(message.as_str()),
            _ => None,
        })
    }

    pub(crate) fn notice_for_add_form(&self) -> Option<&Notice> {
        self.notice.as_ref().and_then(|notice| match notice {
            Notice::AddForm(_) | Notice::AddFormStatus(_) => Some(notice),
            _ => None,
        })
    }

    pub(crate) fn notice_for_settings(&self) -> Option<&Notice> {
        self.notice.as_ref().and_then(|notice| match notice {
            Notice::SettingsSuccess(_) | Notice::SettingsError(_) => Some(notice),
            _ => None,
        })
    }

    pub(crate) fn clear_notice_for_add_form(&mut self) {
        if matches!(
            self.notice,
            Some(Notice::AddForm(_) | Notice::AddFormStatus(_))
        ) {
            self.notice = None;
        }
    }

    pub(crate) fn clear_settings_notice(&mut self) {
        if matches!(
            self.notice,
            Some(Notice::SettingsSuccess(_) | Notice::SettingsError(_))
        ) {
            self.notice = None;
        }
    }

    pub(crate) fn clear_non_sidebar_notice(&mut self) {
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| !matches!(notice, Notice::Sidebar(_)))
        {
            self.notice = None;
        }
    }

    pub(crate) fn set_sidebar_notice(&mut self, message: Option<String>) {
        if let Some(message) = message {
            self.notice = Some(Notice::Sidebar(message));
        } else if matches!(self.notice, Some(Notice::Sidebar(_))) {
            self.notice = None;
        }
    }
}

fn drag_events(
    event: iced::Event,
    _status: iced::event::Status,
    _window: window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::CursorMoved(position))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::Drop)
        }
        _ => None,
    }
}

pub(crate) fn read_only_message(bookmark: &Bookmark) -> String {
    format!(
        "This bookmark uses schema version {}; this app supports version {}. Update bkmrk to edit, refresh, star, or delete it.",
        bookmark.schema_version, CURRENT_SCHEMA_VERSION
    )
}

/// Add a normalized tag to a form's selected tags, enforcing the shared
/// eight-tag limit and deduplicating case-insensitively.
pub(crate) fn push_tag(tags: &mut Vec<String>, raw: &str) -> bool {
    let tag = normalize_tag(raw);
    if tag.is_empty() || tags.len() >= MAX_TAGS || tags.iter().any(|existing| existing == &tag) {
        return false;
    }
    tags.push(tag);
    true
}

/// Commit every comma-separated piece of a tag draft, returning whether any
/// new tag was added. Used for pasted lists and for the draft field itself.
pub(crate) fn commit_tags_draft(tags: &mut Vec<String>, draft: &str) -> bool {
    let mut changed = false;
    for part in draft.split(',') {
        changed |= push_tag(tags, part);
    }
    changed
}

/// Rank tag suggestions from built-in defaults and existing library tags.
///
/// Selected tags and tags no longer matching the current draft are omitted.
pub(crate) fn tag_suggestions(
    draft: &str,
    selected: &[String],
    existing: &[(String, usize)],
    limit: usize,
) -> Vec<String> {
    if limit == 0 || selected.len() >= MAX_TAGS {
        return Vec::new();
    }

    let selected: Vec<String> = selected
        .iter()
        .map(|tag| normalize_tag(tag))
        .filter(|tag| !tag.is_empty())
        .collect();
    let fragment = normalize_tag(draft);
    let mut seen: Vec<String> = Vec::new();
    let mut suggestions: Vec<String> = Vec::new();

    let candidates = DEFAULT_TAG_SUGGESTIONS
        .iter()
        .map(|tag| (*tag).to_string())
        .chain(existing.iter().map(|(tag, _)| tag.clone()));

    for candidate in candidates {
        let normalized = normalize_tag(&candidate);
        if normalized.is_empty()
            || selected.iter().any(|tag| tag == &normalized)
            || seen.iter().any(|tag| tag == &normalized)
        {
            continue;
        }
        if !fragment.is_empty() && !normalized.contains(&fragment) {
            continue;
        }
        seen.push(normalized.clone());
        suggestions.push(normalized);
        if suggestions.len() >= limit {
            break;
        }
    }

    suggestions
}

pub(crate) fn has_restricted_tag(tags: &[String]) -> bool {
    tags.iter().any(|tag| is_restricted_tag(tag))
}

pub(crate) fn compact_url(url: &str) -> String {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return String::from("local file");
    };
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    shorten(rest.trim_end_matches('/'), 42)
}

pub(crate) fn shorten(text: &str, limit: usize) -> String {
    let mut characters = text.chars();
    if characters.clone().count() <= limit {
        return text.to_string();
    }
    let mut output: String = characters.by_ref().take(limit.saturating_sub(1)).collect();
    output.push('…');
    output
}

pub(crate) fn bold() -> Font {
    Font {
        weight: font::Weight::Bold,
        ..Font::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_commit_with_normalization_deduplication_and_limit() {
        let mut tags = Vec::new();
        assert!(commit_tags_draft(
            &mut tags,
            " #Design , design, Web Dev, +18 ,, "
        ));
        assert_eq!(tags, vec!["design", "web-dev", "+18"]);
        assert!(!commit_tags_draft(&mut tags, "Design, WEB DEV"));
        for index in 0..MAX_TAGS + 2 {
            commit_tags_draft(&mut tags, &format!("tag-{index}"));
        }
        assert_eq!(tags.len(), MAX_TAGS);
        assert_eq!(tags[3], "tag-0");
        assert_eq!(tags[MAX_TAGS - 1], "tag-4");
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
    fn tag_suggestions_include_defaults_and_filter_existing_tags() {
        let existing = vec![
            (String::from("design"), 5),
            (String::from("reading"), 3),
            (String::from("web-dev"), 1),
        ];
        let none: Vec<String> = Vec::new();

        assert_eq!(
            tag_suggestions("", &none, &existing, TAG_SUGGESTION_LIMIT),
            vec![
                String::from("+18"),
                String::from("design"),
                String::from("reading"),
                String::from("web-dev"),
            ]
        );
        assert_eq!(
            tag_suggestions("des", &none, &existing, TAG_SUGGESTION_LIMIT),
            vec![String::from("design")]
        );
        assert_eq!(
            tag_suggestions("#De", &none, &existing, TAG_SUGGESTION_LIMIT),
            vec![String::from("design"), String::from("web-dev")]
        );
        assert_eq!(
            tag_suggestions(
                "",
                &[String::from("#Design")],
                &existing,
                TAG_SUGGESTION_LIMIT
            ),
            vec![
                String::from("+18"),
                String::from("reading"),
                String::from("web-dev"),
            ]
        );
        assert_eq!(
            tag_suggestions("", &none, &existing, 2),
            vec![String::from("+18"), String::from("design")]
        );
        assert_eq!(
            tag_suggestions("", &[String::from("+18")], &existing, TAG_SUGGESTION_LIMIT),
            vec![
                String::from("design"),
                String::from("reading"),
                String::from("web-dev"),
            ]
        );
        let full: Vec<String> = (0..MAX_TAGS).map(|index| format!("t{index}")).collect();
        assert!(tag_suggestions("", &full, &existing, TAG_SUGGESTION_LIMIT).is_empty());
    }

    #[test]
    fn only_visible_and_nearby_cards_schedule_image_loads() {
        use crate::feed_window::{ROW_PITCH, visible_ids_in_window};

        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.visible_dirty = false;
        app.library = Library::new();
        for index in 0..60 {
            app.library
                .add_url(&format!("https://images.example.com/photo-{index}.png"))
                .unwrap();
        }
        app.visible_ids = app
            .library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.id)
            .collect();
        let _ = app.handle_feed_resized(1200.0, 700.0);
        let _ = app.schedule_visible_images();

        let columns = 3;
        let expected = visible_ids_in_window(&app.visible_ids, columns, 0.0, 700.0);
        assert!(!expected.is_empty());
        assert!(expected.len() < app.visible_ids.len());
        assert_eq!(app.images.len(), expected.len());
        for id in &expected {
            assert!(matches!(app.images.get(id), Some(ImageSlot::Loading)));
        }
        for id in &app.visible_ids {
            if !expected.contains(id) {
                assert!(!app.images.contains_key(id));
            }
        }

        let handle = Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
        let blurred = Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        for (index, id) in expected.iter().enumerate() {
            app.images.insert(
                *id,
                ImageSlot::Ready {
                    handle: handle.clone(),
                    blurred: blurred.clone(),
                    width: 100,
                    height: 100,
                },
            );
            app.image_versions.insert(*id, index as u64 + 1);
        }

        let offset = ROW_PITCH * 12.0 + 30.0;
        app.hovered_card = Some(app.visible_ids[0]);
        let pending_id = app.visible_ids[1];
        app.pending_delete = Some(pending_id);
        let _ = app.dispatch(Message::FeedScrolled {
            offset_y: offset,
            width: 1200.0,
            height: 700.0,
        });

        let scrolled = visible_ids_in_window(&app.visible_ids, columns, offset, 700.0);
        assert!(!scrolled.is_empty());
        let new_ids = scrolled.iter().filter(|id| !expected.contains(id)).count();
        assert_eq!(app.images.len(), expected.len() + new_ids);
        assert!(!scrolled.contains(&app.visible_ids[0]));
        for id in &expected {
            assert!(
                matches!(app.images.get(id), Some(ImageSlot::Ready { .. })),
                "offscreen ready handles remain in the LRU"
            );
            assert!(app.image_versions.contains_key(id));
            assert!(app.offscreen_image_lru.contains(id));
        }
        for id in &scrolled {
            if expected.contains(id) {
                assert!(matches!(app.images.get(id), Some(ImageSlot::Ready { .. })));
            } else {
                assert!(matches!(app.images.get(id), Some(ImageSlot::Loading)));
            }
        }
        assert_eq!(app.hovered_card, None);
        assert_eq!(app.pending_delete, Some(pending_id));
    }

    #[test]
    fn scrolling_keeps_offscreen_ready_handles_in_lru_and_reuses_them() {
        use crate::feed_window::{ROW_PITCH, visible_ids_in_window};

        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.visible_dirty = false;
        app.library = Library::new();
        for index in 0..60 {
            app.library
                .add_url(&format!("https://images.example.com/photo-{index}.png"))
                .unwrap();
        }
        app.visible_ids = app
            .library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.id)
            .collect();
        let _ = app.handle_feed_resized(1200.0, 700.0);

        let columns = 3;
        let initial = visible_ids_in_window(&app.visible_ids, columns, 0.0, 700.0);
        let offset = ROW_PITCH * 12.0 + 30.0;
        let scrolled = visible_ids_in_window(&app.visible_ids, columns, offset, 700.0);
        let old_id = initial[0];
        let kept_id = scrolled
            .iter()
            .copied()
            .find(|id| !initial.contains(id))
            .expect("scrolled window moves past the first row");
        let old_handle = Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
        let old_handle_id = old_handle.id();
        let kept_handle = Handle::from_rgba(1, 1, vec![0, 255, 0, 255]);
        let kept_handle_id = kept_handle.id();
        let blurred = Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        for id in &initial {
            app.images.insert(
                *id,
                ImageSlot::Ready {
                    handle: old_handle.clone(),
                    blurred: blurred.clone(),
                    width: 100,
                    height: 100,
                },
            );
        }
        app.images.insert(
            kept_id,
            ImageSlot::Ready {
                handle: kept_handle,
                blurred,
                width: 100,
                height: 100,
            },
        );
        app.image_versions.insert(old_id, 7);
        app.image_versions.insert(kept_id, 8);

        let _ = app.dispatch(Message::FeedScrolled {
            offset_y: offset,
            width: 1200.0,
            height: 700.0,
        });

        match app.images.get(&old_id) {
            Some(ImageSlot::Ready { handle, .. }) => assert_eq!(handle.id(), old_handle_id),
            other => panic!("expected offscreen image to stay cached, got {other:?}"),
        }
        assert_eq!(app.image_versions.get(&old_id), Some(&7));
        assert!(app.offscreen_image_lru.contains(&old_id));
        match app.images.get(&kept_id) {
            Some(ImageSlot::Ready { handle, .. }) => assert_eq!(handle.id(), kept_handle_id),
            other => panic!("expected kept image to stay ready, got {other:?}"),
        }
        for id in &scrolled {
            if *id != kept_id && !initial.contains(id) {
                assert!(
                    matches!(app.images.get(id), Some(ImageSlot::Loading)),
                    "newly visible card should start loading"
                );
            }
        }

        let _ = app.dispatch(Message::FeedScrolled {
            offset_y: 0.0,
            width: 1200.0,
            height: 700.0,
        });
        match app.images.get(&old_id) {
            Some(ImageSlot::Ready { handle, .. }) => assert_eq!(handle.id(), old_handle_id),
            other => panic!("expected cached image to be reused, got {other:?}"),
        }
        assert!(!app.offscreen_image_lru.contains(&old_id));

        app.show_settings = true;
        let _ = app.schedule_visible_images();
        assert!(
            app.images
                .values()
                .any(|slot| matches!(slot, ImageSlot::Ready { .. })),
            "leaving the feed should cache decoded handles in the LRU"
        );
    }

    #[test]
    fn offscreen_image_lru_evicts_least_recently_used_beyond_budget() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let ids: Vec<Uuid> = (0..4)
            .map(|index| {
                app.library
                    .add_url(&format!("https://images.example.com/lru-{index}.png"))
                    .unwrap()
                    .id
            })
            .collect();
        let handle = Handle::from_rgba(4, 4, vec![0; 4 * 4 * 4]);
        let blurred = Handle::from_rgba(1, 1, vec![0; 4]);
        for (index, id) in ids[..3].iter().enumerate() {
            app.images.insert(
                *id,
                ImageSlot::Ready {
                    handle: handle.clone(),
                    blurred: blurred.clone(),
                    width: 4,
                    height: 4,
                },
            );
            app.image_versions.insert(*id, index as u64 + 1);
        }
        // Each slot is 68 bytes (64 for the handle plus 4 for the blur).
        app.offscreen_image_budget = 150;

        app.retain_images_in_window(&[ids[1], ids[2]]);
        assert_eq!(app.offscreen_image_lru, VecDeque::from([ids[0]]));
        app.retain_images_in_window(&[ids[2]]);
        assert_eq!(app.offscreen_image_lru, VecDeque::from([ids[0], ids[1]]));
        app.retain_images_in_window(&[]);
        assert_eq!(
            app.offscreen_image_lru,
            VecDeque::from([ids[1], ids[2]]),
            "the oldest offscreen handle should be evicted first"
        );
        assert!(!app.images.contains_key(&ids[0]));
        assert!(!app.image_versions.contains_key(&ids[0]));

        // Reusing ids[1] makes it most recent, so ids[2] becomes the next
        // eviction candidate when ids[3] joins the offscreen cache.
        app.retain_images_in_window(&[ids[1]]);
        assert_eq!(app.offscreen_image_lru, VecDeque::from([ids[2]]));
        app.retain_images_in_window(&[]);
        assert_eq!(app.offscreen_image_lru, VecDeque::from([ids[2], ids[1]]));
        app.images.insert(
            ids[3],
            ImageSlot::Ready {
                handle: handle.clone(),
                blurred,
                width: 4,
                height: 4,
            },
        );
        app.image_versions.insert(ids[3], 4);
        app.retain_images_in_window(&[]);
        assert_eq!(
            app.offscreen_image_lru,
            VecDeque::from([ids[1], ids[3]]),
            "LRU should evict ids[2], not the recently reused ids[1]"
        );
        assert!(!app.images.contains_key(&ids[2]));
        assert!(app.images.contains_key(&ids[1]));
        assert!(app.images.contains_key(&ids[3]));
    }

    #[test]
    fn offscreen_image_completion_persists_metadata_and_caches_handle() {
        use crate::feed_window::{ROW_PITCH, visible_ids_in_window};

        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.visible_dirty = false;
        app.library = Library::new();
        let target = app
            .library
            .add_local_image("media/offscreen.png", "offscreen.png");
        for index in 0..60 {
            app.library
                .add_url(&format!("https://images.example.com/photo-{index}.png"))
                .unwrap();
        }
        app.visible_ids = app
            .library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.id)
            .collect();
        let _ = app.handle_feed_resized(1200.0, 700.0);

        let columns = 3;
        let initial = visible_ids_in_window(&app.visible_ids, columns, 0.0, 700.0);
        let offset = ROW_PITCH * 12.0 + 30.0;
        let scrolled = visible_ids_in_window(&app.visible_ids, columns, offset, 700.0);
        assert!(initial.contains(&target.id));
        assert!(!scrolled.contains(&target.id));

        app.image_versions.insert(target.id, 42);
        app.images.insert(target.id, ImageSlot::Loading);
        let _ = app.dispatch(Message::FeedScrolled {
            offset_y: offset,
            width: 1200.0,
            height: 700.0,
        });
        assert!(matches!(
            app.images.get(&target.id),
            Some(ImageSlot::Loading)
        ));

        let loaded = crate::loader::LoadedBookmarkImage {
            image: crate::loader::LoadedImage {
                handle: Handle::from_rgba(2, 3, vec![0; 2 * 3 * 4]),
                blurred: Handle::from_rgba(1, 1, vec![0; 4]),
                width: 1200,
                height: 800,
            },
            preview_hash: Some(String::from("cached-hash.jpg")),
        };
        let _ = app.dispatch(Message::ImageLoaded {
            id: target.id,
            version: 42,
            result: Ok(loaded),
            manual: false,
        });

        assert!(matches!(
            app.images.get(&target.id),
            Some(ImageSlot::Ready { .. })
        ));
        assert!(app.offscreen_image_lru.contains(&target.id));
        assert_eq!(app.image_versions.get(&target.id), Some(&42));
        let bookmark = app.library.find(target.id).unwrap();
        assert_eq!(bookmark.meta.as_deref(), Some("1200 × 800"));
        assert_eq!(bookmark.preview_hash.as_deref(), Some("cached-hash.jpg"));
    }

    #[test]
    fn logs_folder_open_failure_shows_settings_error() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;

        let _ = app.dispatch(Message::Settings(SettingsMessage::LogsFolderOpened(Err(
            String::from("no file manager available"),
        ))));

        match app.notice.as_ref() {
            Some(Notice::SettingsError(message)) => {
                assert!(message.contains("Couldn't open the logs folder"));
                assert!(message.contains("no file manager available"));
            }
            other => panic!("expected a settings error notice, got {other:?}"),
        }
    }

    #[test]
    fn library_folder_open_failure_shows_settings_error() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;

        let _ = app.dispatch(Message::Settings(SettingsMessage::LibraryFolderOpened(
            Err(String::from("no file manager available")),
        )));

        match app.notice.as_ref() {
            Some(Notice::SettingsError(message)) => {
                assert!(message.contains("Couldn't open the library folder"));
                assert!(message.contains("no file manager available"));
            }
            other => panic!("expected a settings error notice, got {other:?}"),
        }
    }

    #[test]
    fn export_flow_reports_summary_and_resets_progress_on_cancel_or_finish() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;

        app.exporting = true;
        let _ = app.dispatch(Message::Settings(SettingsMessage::ExportDestinationPicked(
            None,
        )));
        assert!(!app.exporting);

        app.exporting = true;
        let path = PathBuf::from("/tmp/bkmrk-backup.zip");
        let _ = app.dispatch(Message::Settings(SettingsMessage::ExportFinished {
            path: path.clone(),
            result: Ok(storage::ExportSummary {
                bookmarks: 2,
                media: 1,
            }),
        }));
        assert!(!app.exporting);
        match app.notice.as_ref() {
            Some(Notice::SettingsSuccess(message)) => {
                assert!(message.contains("Exported 2 bookmarks and 1 image"));
                assert!(message.contains(&path.display().to_string()));
            }
            other => panic!("expected a settings success notice, got {other:?}"),
        }

        app.exporting = true;
        let _ = app.dispatch(Message::Settings(SettingsMessage::ExportFinished {
            path: PathBuf::new(),
            result: Err(String::from("disk full")),
        }));
        assert!(!app.exporting);
        match app.notice.as_ref() {
            Some(Notice::SettingsError(message)) => {
                assert!(message.contains("Couldn't export the library"));
                assert!(message.contains("disk full"));
            }
            other => panic!("expected a settings error notice, got {other:?}"),
        }
    }

    #[test]
    fn add_and_edit_warn_before_saving_a_duplicate_link() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let first = app
            .library
            .add_url("https://example.com/notes#intro")
            .unwrap();
        let second = app
            .library
            .add_url("https://twitter.com/jack/status/20?s=20")
            .unwrap();

        let mut add_form = AddForm::new();
        add_form.url_input = String::from("EXAMPLE.COM/notes?utm_source=mail");
        app.add_form = Some(add_form);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        assert_eq!(app.library.bookmarks.len(), 2);
        let warning = app
            .add_form
            .as_ref()
            .and_then(|form| form.duplicate.as_ref())
            .expect("duplicate warning");
        assert_eq!(warning.id, first.id);
        assert!(warning.title.contains("Example") || !warning.title.is_empty());
        assert_eq!(warning.url, first.url);

        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        assert_eq!(app.library.bookmarks.len(), 3);
        assert!(app.add_form.is_none());

        let mut edit_form = AddForm::new();
        edit_form.editing = Some(second.id);
        edit_form.url_input = second.url.clone();
        app.add_form = Some(edit_form);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        assert!(app.add_form.is_none(), "editing should exclude itself");

        let mut edit_duplicate = AddForm::new();
        edit_duplicate.editing = Some(first.id);
        edit_duplicate.url_input = String::from("https://mobile.twitter.com/jack/status/20#frag");
        app.add_form = Some(edit_duplicate);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        let warning = app
            .add_form
            .as_ref()
            .and_then(|form| form.duplicate.as_ref())
            .expect("edit duplicate warning");
        assert_eq!(warning.id, second.id);
        assert_eq!(app.library.bookmarks.len(), 3);
    }

    #[test]
    fn auto_previews_off_skips_metadata_but_loads_local_and_cached_images() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.network_enabled = true;
        app.settings.auto_previews = false;
        app.library = Library::new();
        let cache_dir = tempfile::tempdir().unwrap();
        app.paths.cache_dir = cache_dir.path().to_path_buf();
        std::fs::write(cache_dir.path().join("cached.png"), b"cached").unwrap();

        let local = app.library.add_local_image("media/local.png", "local.png");
        let cached = app
            .library
            .add_url("https://images.example.com/cached.png")
            .unwrap();
        app.library.set_preview_hash(cached.id, "cached.png");
        let remote = app
            .library
            .add_url("https://images.example.com/remote.png")
            .unwrap();
        app.visible_ids = vec![local.id, cached.id, remote.id];
        app.visible_dirty = false;
        let _ = app.handle_feed_resized(1200.0, 700.0);

        let _ = app.queue_library_loads();
        assert!(app.enriching.is_empty());
        assert!(app.preview_versions.is_empty());

        let _ = app.schedule_visible_images();
        assert!(matches!(
            app.images.get(&local.id),
            Some(ImageSlot::Loading)
        ));
        assert!(matches!(
            app.images.get(&cached.id),
            Some(ImageSlot::Loading)
        ));
        assert!(matches!(
            app.images.get(&remote.id),
            Some(ImageSlot::Deferred)
        ));

        app.images.clear();
        app.settings.auto_previews = true;
        let _ = app.schedule_visible_images();
        assert!(matches!(
            app.images.get(&remote.id),
            Some(ImageSlot::Loading)
        ));

        app.settings.auto_previews = false;
        let mut form = AddForm::new();
        form.url_input = String::from("https://example.com/new-article");
        app.add_form = Some(form);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        let added = app
            .library
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.url == "https://example.com/new-article")
            .expect("added bookmark");
        assert!(app.enriching.is_empty());
        assert!(!app.preview_versions.contains_key(&added.id));
    }

    #[test]
    fn manual_refresh_works_with_auto_previews_off_and_preserves_user_fields() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.network_enabled = true;
        app.settings.auto_previews = false;
        app.library = Library::new();
        let bookmark = app
            .library
            .add_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
            .unwrap();
        let id = bookmark.id;
        app.library.set_title(id, "My own title");
        app.library.set_tags(id, vec![String::from("video")]);
        app.library.set_favorite(id, true);
        app.library.set_preview_hash(id, "old.jpg");
        app.library.mark_previewed(id);
        app.preview_failed.insert(id);
        app.images.insert(id, ImageSlot::Failed);

        let mut form = AddForm::new();
        form.editing = Some(id);
        form.url_input = bookmark.url.clone();
        form.title_input = String::from("My own title");
        form.tags = vec![String::from("video")];
        form.favorite = true;
        app.add_form = Some(form);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::RefreshPreview));

        let reset = app.library.find(id).unwrap();
        assert_eq!(reset.title, "My own title");
        assert!(reset.title_is_custom);
        assert_eq!(reset.tags, vec!["video"]);
        assert!(reset.favorite);
        assert_eq!(reset.preview_hash, None);
        assert!(!reset.enriched);
        assert_eq!(reset.enrich_status, None);
        assert!(!app.preview_failed.contains(&id));
        assert!(!matches!(
            app.images.get(&id),
            Some(ImageSlot::Ready { .. } | ImageSlot::Failed)
        ));
        assert!(app.add_form.as_ref().unwrap().refreshing_preview);
        assert!(app.enriching.contains(&id));
        assert!(app.preview_versions.contains_key(&id));

        let version = *app.preview_versions.get(&id).unwrap();
        let _ = app.dispatch(Message::PreviewFetched {
            id,
            version,
            result: Ok(PreviewData {
                title: Some(String::from("Fresh title")),
                description: Some(String::from("Fresh description")),
                image_url: Some(String::from("https://example.com/fresh.jpg")),
                ..PreviewData::default()
            }),
            manual: true,
        });
        let refreshed = app.library.find(id).unwrap();
        assert_eq!(refreshed.title, "My own title");
        assert_eq!(refreshed.description, "Fresh description");
        assert_eq!(
            refreshed.image_url.as_deref(),
            Some("https://example.com/fresh.jpg")
        );
        assert!(app.add_form.as_ref().unwrap().refreshing_preview);
        let image_version = *app.image_versions.get(&id).unwrap();
        let loaded = crate::loader::LoadedBookmarkImage {
            image: crate::loader::LoadedImage {
                handle: Handle::from_rgba(1, 1, vec![255, 0, 0, 255]),
                blurred: Handle::from_rgba(1, 1, vec![255, 0, 0, 255]),
                width: 2,
                height: 3,
            },
            preview_hash: Some(String::from("fresh.jpg")),
        };
        let _ = app.dispatch(Message::ImageLoaded {
            id,
            version: image_version,
            result: Ok(loaded),
            manual: true,
        });
        let done = app.library.find(id).unwrap();
        assert_eq!(done.title, "My own title");
        assert_eq!(done.tags, vec!["video"]);
        assert!(done.favorite);
        assert_eq!(done.preview_hash.as_deref(), Some("fresh.jpg"));
        assert_eq!(
            done.enrich_status,
            Some(crate::core::bookmark::EnrichStatus::Done)
        );
        assert!(!app.add_form.as_ref().unwrap().refreshing_preview);
        assert!(matches!(
            app.notice,
            Some(Notice::AddFormStatus(ref message)) if message == "Preview refreshed."
        ));

        // A manually refreshed page can reveal an image that wasn't known before.
        let article = app
            .library
            .add_url("https://example.com/no-image-yet")
            .unwrap();
        assert_eq!(article.image_url, None);
        let mut article_form = AddForm::new();
        article_form.editing = Some(article.id);
        article_form.url_input = article.url.clone();
        app.add_form = Some(article_form);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::RefreshPreview));
        let article_version = *app.preview_versions.get(&article.id).unwrap();
        let _ = app.dispatch(Message::PreviewFetched {
            id: article.id,
            version: article_version,
            result: Ok(PreviewData {
                image_url: Some(String::from("https://example.com/now-with-image.png")),
                ..PreviewData::default()
            }),
            manual: true,
        });
        assert_eq!(
            app.library.find(article.id).unwrap().image_url.as_deref(),
            Some("https://example.com/now-with-image.png")
        );
        assert!(app.add_form.as_ref().unwrap().refreshing_preview);
        assert!(matches!(
            app.images.get(&article.id),
            Some(ImageSlot::Loading)
        ));
        let article_image_version = *app.image_versions.get(&article.id).unwrap();
        let loaded = crate::loader::LoadedBookmarkImage {
            image: crate::loader::LoadedImage {
                handle: Handle::from_rgba(1, 1, vec![255, 0, 0, 255]),
                blurred: Handle::from_rgba(1, 1, vec![255, 0, 0, 255]),
                width: 1,
                height: 1,
            },
            preview_hash: Some(String::from("now-with-image.png")),
        };
        let _ = app.dispatch(Message::ImageLoaded {
            id: article.id,
            version: article_image_version,
            result: Ok(loaded),
            manual: true,
        });
        assert!(!app.add_form.as_ref().unwrap().refreshing_preview);
        assert_eq!(
            app.library
                .find(article.id)
                .unwrap()
                .preview_hash
                .as_deref(),
            Some("now-with-image.png")
        );

        let read_only_id = app
            .library
            .add_url("https://example.com/read-only")
            .unwrap()
            .id;
        app.library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == read_only_id)
            .unwrap()
            .schema_version = CURRENT_SCHEMA_VERSION + 1;
        app.library.set_preview_hash(id, "keep.jpg");
        let mut edit = AddForm::new();
        edit.editing = Some(read_only_id);
        app.add_form = Some(edit);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::RefreshPreview));
        assert_eq!(
            app.library.find(id).unwrap().preview_hash.as_deref(),
            Some("keep.jpg")
        );
        assert!(!app.enriching.contains(&read_only_id));
        assert!(!app.preview_versions.contains_key(&read_only_id));
        assert!(matches!(app.notice, Some(Notice::AddForm(_))));
    }

    #[test]
    fn toggling_auto_previews_persists_and_pauses_or_resumes_work() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.network_enabled = true;
        app.library = Library::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        std::fs::create_dir_all(&app.paths.cache_dir).unwrap();
        std::fs::write(app.paths.cache_dir.join("cached.png"), b"cached").unwrap();
        app.settings.auto_previews = true;

        let article = app.library.add_url("https://example.com/article").unwrap();
        let remote = app
            .library
            .add_url("https://images.example.com/remote.png")
            .unwrap();
        let cached = app
            .library
            .add_url("https://images.example.com/cached.png")
            .unwrap();
        app.library.set_preview_hash(cached.id, "cached.png");
        app.visible_ids = vec![article.id, remote.id, cached.id];
        app.visible_dirty = false;
        app.enriching.insert(article.id);
        app.preview_versions.insert(article.id, 1);
        app.images.insert(remote.id, ImageSlot::Loading);
        app.image_versions.insert(remote.id, 2);
        app.images.insert(cached.id, ImageSlot::Loading);
        app.image_versions.insert(cached.id, 3);

        let _ = app.dispatch(Message::Settings(SettingsMessage::ToggleAutoPreviews(
            false,
        )));
        assert!(!app.settings.auto_previews);
        assert!(!storage::load_settings(&app.paths).unwrap().auto_previews);
        assert!(app.enriching.is_empty());
        assert!(app.preview_versions.is_empty());
        assert!(!app.image_versions.contains_key(&remote.id));
        assert!(!matches!(
            app.images.get(&remote.id),
            Some(ImageSlot::Loading | ImageSlot::Ready { .. })
        ));
        assert!(matches!(
            app.images.get(&cached.id),
            Some(ImageSlot::Loading)
        ));
        assert!(app.image_versions.contains_key(&cached.id));

        let _ = app.dispatch(Message::Settings(SettingsMessage::ToggleAutoPreviews(true)));
        assert!(app.settings.auto_previews);
        assert!(storage::load_settings(&app.paths).unwrap().auto_previews);
        assert!(app.enriching.contains(&article.id));
        assert!(app.preview_versions.contains_key(&article.id));
        assert!(matches!(
            app.images.get(&remote.id),
            Some(ImageSlot::Loading)
        ));
        assert!(app.image_versions.contains_key(&remote.id));
    }

    #[test]
    fn hiding_restricted_bookmarks_persists_and_keeps_search_exception() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        std::fs::create_dir_all(&app.paths.config_dir).unwrap();
        assert!(!app.settings.hide_restricted_in_all);

        let normal = app.library.add_url("https://example.com/normal").unwrap();
        let restricted = app
            .library
            .add_url("https://example.com/restricted")
            .unwrap();
        app.library
            .set_tags(restricted.id, vec![String::from("+18")]);
        app.invalidate_visible();
        app.sync_visible();
        assert_eq!(app.visible_ids.len(), 2);

        let _ = app.dispatch(Message::Settings(SettingsMessage::ToggleHideRestricted(
            true,
        )));
        assert!(app.settings.hide_restricted_in_all);
        assert!(
            storage::load_settings(&app.paths)
                .unwrap()
                .hide_restricted_in_all
        );
        assert_eq!(app.visible_ids, vec![normal.id]);

        let _ = app.dispatch(Message::Search(SearchMessage::Changed(String::from("+18"))));
        assert!(app.visible_ids.contains(&restricted.id));

        let _ = app.dispatch(Message::SelectView(View::Tag(String::from("+18"))));
        assert_eq!(app.visible_ids, vec![restricted.id]);
        assert!(app.settings.hide_restricted_in_all);
    }

    #[test]
    fn corner_radius_and_image_fit_persist_and_update_style_state() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        std::fs::create_dir_all(&app.paths.config_dir).unwrap();
        assert_eq!(
            app.settings.corner_radius,
            storage::Settings::default().corner_radius
        );
        assert_eq!(app.settings.image_fit, storage::ImageFit::Cover);

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetCornerRadius(7)));
        assert_eq!(app.settings.corner_radius, 7);
        assert_eq!(storage::load_settings(&app.paths).unwrap().corner_radius, 7);

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetCornerRadius(250)));
        assert_eq!(app.settings.corner_radius, tokens::MAX_CORNER_RADIUS);
        assert_eq!(
            storage::load_settings(&app.paths).unwrap().corner_radius,
            tokens::MAX_CORNER_RADIUS
        );

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetImageFit(
            storage::ImageFit::Contain,
        )));
        assert_eq!(app.settings.image_fit, storage::ImageFit::Contain);
        assert_eq!(
            storage::load_settings(&app.paths).unwrap().image_fit,
            storage::ImageFit::Contain
        );
    }

    #[test]
    fn adding_own_bookmark_removes_starter_shelf() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        let (library, note) = storage::load_or_seed(&app.paths);
        assert!(note.is_none());
        app.library = library;
        assert_eq!(app.library.starter_count(), 8);

        let mut form = AddForm::new();
        form.url_input = String::from("https://example.com/mine");
        app.add_form = Some(form);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));

        assert_eq!(app.library.starter_count(), 0);
        assert_eq!(app.library.bookmarks.len(), 1);
        assert!(!app.library.bookmarks[0].starter);
        assert_eq!(app.trash.len(), 8);
        assert!(app.add_form.is_none());
    }

    #[test]
    fn collapsible_sections_toggle_independently() {
        let (mut app, _startup_task) = App::new();
        assert!(app.section_open(CollapsibleSection::Tags));
        assert!(app.section_open(CollapsibleSection::Appearance));

        let _ = app.dispatch(Message::ToggleSection(CollapsibleSection::Tags));
        assert!(!app.section_open(CollapsibleSection::Tags));
        assert!(app.section_open(CollapsibleSection::Appearance));

        let _ = app.dispatch(Message::Settings(SettingsMessage::ToggleSection(
            CollapsibleSection::Appearance,
        )));
        assert!(!app.section_open(CollapsibleSection::Tags));
        assert!(!app.section_open(CollapsibleSection::Appearance));

        let _ = app.dispatch(Message::ToggleSection(CollapsibleSection::Tags));
        assert!(app.section_open(CollapsibleSection::Tags));
    }

    #[test]
    fn restricted_card_hover_reveals_gradually_and_covers_immediately_on_exit() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let bookmark = app
            .library
            .add_url("https://example.com/sensitive")
            .unwrap();
        let id = bookmark.id;
        app.library.set_tags(id, vec![String::from("+18")]);
        let plain = app.library.add_url("https://example.com/plain").unwrap();

        let _ = app.dispatch(Message::CardHovered(plain.id));
        assert!(!app.restricted_reveals.contains_key(&plain.id));

        let _ = app.dispatch(Message::CardHovered(id));
        let start = app.animation_now;
        assert!(app.animations_active());
        assert_eq!(app.restricted_reveal_progress(id), 0.0);

        let _ = app.dispatch(Message::AnimationFrame(
            start + StdDuration::from_millis(90),
        ));
        let middle = app.restricted_reveal_progress(id);
        assert!(middle > 0.0 && middle < 1.0, "middle was {middle}");

        let end = start + StdDuration::from_millis(500);
        let _ = app.dispatch(Message::AnimationFrame(end));
        assert!(!app.animations_active());
        assert!((app.restricted_reveal_progress(id) - 1.0).abs() < 0.001);
        assert!(app.restricted_reveals.contains_key(&id));

        let _ = app.dispatch(Message::CardUnhovered(id));
        assert_eq!(app.restricted_reveal_progress(id), 0.0);
        assert!(!app.restricted_reveals.contains_key(&id));
        assert!(!app.animations_active());
    }

    #[test]
    fn sidebar_toggle_animates_between_expanded_and_collapsed() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        std::fs::create_dir_all(&app.paths.config_dir).unwrap();
        app.sidebar_animation = sidebar_animation(false);
        app.animation_now = Instant::now();
        assert!((app.sidebar_progress() - 1.0).abs() < 0.001);

        let _ = app.dispatch(Message::Settings(SettingsMessage::ToggleSidebar));
        assert!(app.sidebar_collapsed);
        assert!(app.settings.sidebar_collapsed);
        let start = app.animation_now;
        assert!(app.sidebar_animation.is_animating(start));
        let _ = app.dispatch(Message::AnimationFrame(
            start + StdDuration::from_millis(110),
        ));
        let mid = app.sidebar_progress();
        assert!(mid > 0.0 && mid < 1.0, "mid progress was {mid}");
        let end = start + StdDuration::from_millis(400);
        let _ = app.dispatch(Message::AnimationFrame(end));
        assert!(!app.sidebar_animation.is_animating(end));
        assert!(app.sidebar_progress().abs() < 0.001);
        assert!(
            storage::load_settings(&app.paths)
                .unwrap()
                .sidebar_collapsed
        );

        app.sidebar_animation = sidebar_animation(true);
        app.animation_now = Instant::now();
        let _ = app.dispatch(Message::Settings(SettingsMessage::ToggleSidebar));
        assert!(!app.sidebar_collapsed);
        let start = app.animation_now;
        let _ = app.dispatch(Message::AnimationFrame(
            start + StdDuration::from_millis(110),
        ));
        assert!(app.sidebar_animation.is_animating(app.animation_now));
        assert!(app.sidebar_progress() > 0.0 && app.sidebar_progress() < 1.0);
        let end = start + StdDuration::from_millis(400);
        let _ = app.dispatch(Message::AnimationFrame(end));
        assert!(!app.sidebar_animation.is_animating(end));
        assert!((app.sidebar_progress() - 1.0).abs() < 0.001);
        assert!(
            !storage::load_settings(&app.paths)
                .unwrap()
                .sidebar_collapsed
        );
    }

    #[test]
    fn log_level_setting_persists_and_applies() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        std::fs::create_dir_all(&app.paths.config_dir).unwrap();
        assert_eq!(app.settings.log_level, storage::LogLevel::Info);

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetLogLevel(
            storage::LogLevel::Warn,
        )));
        assert_eq!(app.settings.log_level, storage::LogLevel::Warn);
        assert_eq!(
            storage::load_settings(&app.paths).unwrap().log_level,
            storage::LogLevel::Warn
        );

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetLogLevel(
            storage::LogLevel::Trace,
        )));
        assert_eq!(app.settings.log_level, storage::LogLevel::Trace);
        assert_eq!(
            storage::load_settings(&app.paths).unwrap().log_level,
            storage::LogLevel::Trace
        );
    }

    #[test]
    fn sidebar_style_setting_persists_detached_appearance() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        app.paths = storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        std::fs::create_dir_all(&app.paths.config_dir).unwrap();
        assert_eq!(app.settings.sidebar_style, storage::SidebarStyle::Attached);

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetSidebarStyle(
            storage::SidebarStyle::Detached,
        )));
        assert_eq!(app.settings.sidebar_style, storage::SidebarStyle::Detached);
        assert_eq!(
            storage::load_settings(&app.paths).unwrap().sidebar_style,
            storage::SidebarStyle::Detached
        );

        let _ = app.dispatch(Message::Settings(SettingsMessage::SetSidebarStyle(
            storage::SidebarStyle::Attached,
        )));
        assert_eq!(app.settings.sidebar_style, storage::SidebarStyle::Attached);
        assert_eq!(
            storage::load_settings(&app.paths).unwrap().sidebar_style,
            storage::SidebarStyle::Attached
        );
    }

    #[test]
    fn edits_preserve_position_and_leave_position_timestamp_unchanged() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let existing = app.library.add_url("https://example.com/existing").unwrap();
        let id = existing.id;

        let mut add = AddForm::new();
        add.url_input = String::from("https://example.com/new");
        app.add_form = Some(add);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        let added = app
            .library
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.url == "https://example.com/new")
            .expect("added bookmark")
            .clone();
        assert!(added.position < existing.position);

        let original_position = existing.position.clone();
        {
            let stored = app
                .library
                .bookmarks
                .iter_mut()
                .find(|bookmark| bookmark.id == id)
                .unwrap();
            stored.updated_at = String::from("2026-01-01T00:00:00.000Z");
            stored.position_updated_at = String::from("2026-01-02T00:00:00.000Z");
        }
        let mut edit = AddForm::new();
        edit.editing = Some(id);
        edit.url_input = existing.url.clone();
        edit.title_input = String::from("Edited title");
        edit.tags = existing.tags.clone();
        edit.favorite = existing.favorite;
        app.add_form = Some(edit);
        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        assert!(app.add_form.is_none());
        let stored = app.library.find(id).unwrap();
        assert_eq!(stored.title, "Edited title");
        assert_eq!(stored.position, original_position);
        assert_eq!(stored.position_updated_at, "2026-01-02T00:00:00.000Z");
        assert_ne!(stored.updated_at, "2026-01-01T00:00:00.000Z");
    }

    #[test]
    fn drag_events_track_cursor_and_left_button_release() {
        let moved = iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: Point::new(12.5, 34.0),
        });
        assert!(matches!(
            drag_events(
                moved,
                iced::event::Status::Ignored,
                window::Id::unique()
            ),
            Some(Message::CursorMoved(position)) if position == Point::new(12.5, 34.0)
        ));
        let left_release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        ));
        assert!(matches!(
            drag_events(
                left_release,
                iced::event::Status::Ignored,
                window::Id::unique()
            ),
            Some(Message::Drop)
        ));
        let right_release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Right,
        ));
        assert!(
            drag_events(
                right_release,
                iced::event::Status::Ignored,
                window::Id::unique()
            )
            .is_none()
        );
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

    #[test]
    fn tag_pill_editor_commits_adds_removes_and_submits_notes() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let mut form = AddForm::new();
        form.url_input = String::from("https://example.com/pills");
        app.add_form = Some(form);

        for character in "Design".chars() {
            let _ = app.dispatch(Message::AddForm(AddFormMessage::TagsEdited(
                text_editor::Action::Edit(text_editor::Edit::Insert(character)),
            )));
        }
        let _ = app.dispatch(Message::AddForm(AddFormMessage::TagsEdited(
            text_editor::Action::Edit(text_editor::Edit::Enter),
        )));
        let form = app.add_form.as_ref().unwrap();
        assert_eq!(form.tags, vec!["design"]);
        assert!(form.tag_draft.text().is_empty());
        assert!(app.add_form.is_some(), "non-empty draft only commits a tag");

        app.add_form.as_mut().unwrap().tag_draft =
            text_editor::Content::with_text("Web Dev, reading");
        let _ = app.dispatch(Message::AddForm(AddFormMessage::CommitTagDraft));
        assert_eq!(
            app.add_form.as_ref().unwrap().tags,
            vec!["design", "web-dev", "reading"]
        );

        app.add_form.as_mut().unwrap().tag_draft = text_editor::Content::with_text("de");
        let _ = app.dispatch(Message::AddForm(AddFormMessage::AddTag(String::from(
            "design",
        ))));
        let form = app.add_form.as_ref().unwrap();
        assert_eq!(form.tags, vec!["design", "web-dev", "reading"]);
        assert!(form.tag_draft.text().is_empty());

        let _ = app.dispatch(Message::AddForm(AddFormMessage::AddTag(String::from(
            "#Video",
        ))));
        assert_eq!(
            app.add_form.as_ref().unwrap().tags,
            vec!["design", "web-dev", "reading", "video"]
        );
        for index in 0..MAX_TAGS + 2 {
            let _ = app.dispatch(Message::AddForm(AddFormMessage::AddTag(format!(
                "extra-{index}"
            ))));
        }
        assert_eq!(app.add_form.as_ref().unwrap().tags.len(), MAX_TAGS);

        let _ = app.dispatch(Message::AddForm(AddFormMessage::RemoveTag(String::from(
            "web-dev",
        ))));
        assert!(
            !app.add_form
                .as_ref()
                .unwrap()
                .tags
                .contains(&String::from("web-dev"))
        );
        let _ = app.dispatch(Message::AddForm(AddFormMessage::TagsEdited(
            text_editor::Action::Edit(text_editor::Edit::Backspace),
        )));
        assert_eq!(app.add_form.as_ref().unwrap().tags.len(), MAX_TAGS - 2);

        app.add_form.as_mut().unwrap().tag_draft = text_editor::Content::with_text("abc");
        let _ = app.dispatch(Message::AddForm(AddFormMessage::TagsEdited(
            text_editor::Action::Move(text_editor::Motion::DocumentEnd),
        )));
        let before = app.add_form.as_ref().unwrap().tags.clone();
        let _ = app.dispatch(Message::AddForm(AddFormMessage::TagsEdited(
            text_editor::Action::Edit(text_editor::Edit::Backspace),
        )));
        let form = app.add_form.as_ref().unwrap();
        assert_eq!(form.tag_draft.text(), "ab");
        assert_eq!(form.tags, before);

        app.add_form.as_mut().unwrap().tag_draft = text_editor::Content::new();
        app.add_form.as_mut().unwrap().notes =
            text_editor::Content::with_text("Line one\nLine two");
        let _ = app.dispatch(Message::AddForm(AddFormMessage::TagsEdited(
            text_editor::Action::Edit(text_editor::Edit::Enter),
        )));
        assert!(app.add_form.is_none(), "Enter on an empty draft submits");
        let saved = app
            .library
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.url == "https://example.com/pills")
            .expect("saved bookmark");
        assert_eq!(saved.notes, "Line one\nLine two");
        assert_eq!(saved.tags, before);
    }

    #[test]
    fn edit_modal_round_trips_tags_and_notes_and_blocks_read_only_items() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let bookmark = app.library.add_url("https://example.com/editable").unwrap();
        let id = bookmark.id;
        app.library.set_tags(id, vec![String::from("old")]);
        app.library.set_notes(id, "Existing\nnote");
        app.library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == id)
            .unwrap()
            .extra
            .insert(String::from("future"), serde_json::json!({"keep": true}));

        let _ = app.dispatch(Message::AddForm(AddFormMessage::OpenEdit(id)));
        let form = app.add_form.as_ref().unwrap();
        assert_eq!(form.tags, vec!["old"]);
        assert_eq!(form.notes.text(), "Existing\nnote");

        let _ = app.dispatch(Message::AddForm(AddFormMessage::RemoveTag(String::from(
            "old",
        ))));
        app.add_form.as_mut().unwrap().tag_draft = text_editor::Content::with_text("New Tag");
        let _ = app.dispatch(Message::AddForm(AddFormMessage::CommitTagDraft));
        assert_eq!(app.add_form.as_ref().unwrap().tags, vec!["new-tag"]);

        let _ = app.dispatch(Message::AddForm(AddFormMessage::NotesEdited(
            text_editor::Action::SelectAll,
        )));
        let _ = app.dispatch(Message::AddForm(AddFormMessage::NotesEdited(
            text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(String::from(
                "Updated\nnotes",
            )))),
        )));
        assert_eq!(
            app.add_form.as_ref().unwrap().notes.text(),
            "Updated\nnotes"
        );

        let _ = app.dispatch(Message::AddForm(AddFormMessage::Submit));
        assert!(app.add_form.is_none());
        let saved = app.library.find(id).unwrap();
        assert_eq!(saved.tags, vec!["new-tag"]);
        assert_eq!(saved.notes, "Updated\nnotes");
        assert_eq!(
            saved.extra.get("future"),
            Some(&serde_json::json!({"keep": true}))
        );

        let read_only_id = app
            .library
            .add_url("https://example.com/future")
            .unwrap()
            .id;
        app.library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == read_only_id)
            .unwrap()
            .schema_version = CURRENT_SCHEMA_VERSION + 1;
        let _ = app.dispatch(Message::AddForm(AddFormMessage::OpenEdit(read_only_id)));
        assert!(app.add_form.is_none());
        assert!(matches!(app.notice, Some(Notice::Sidebar(_))));
        assert_eq!(app.library.find(read_only_id).unwrap().notes, "");
    }

    #[test]
    fn search_suggestions_apply_partial_tokens_and_keep_restricted_override() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let quiet = app.library.add_url("https://example.com/quiet").unwrap();
        app.library.set_title(quiet.id, "Quiet Software");
        app.library.set_tags(quiet.id, vec![String::from("design")]);
        app.library
            .set_notes(quiet.id, "Chapter notes about design");
        let restricted = app
            .library
            .add_url("https://example.com/restricted")
            .unwrap();
        app.library.set_tags(
            restricted.id,
            vec![String::from("+18"), String::from("design")],
        );
        app.settings.hide_restricted_in_all = true;
        app.invalidate_visible();
        app.sync_visible();
        assert_eq!(app.visible_ids, vec![quiet.id]);

        let suggestions = crate::core::query::search_suggestions(
            &app.library.bookmarks,
            &app.view,
            "",
            app.settings.hide_restricted_in_all,
            8,
        );
        assert!(
            suggestions
                .iter()
                .any(|suggestion| suggestion.value == "notes:chapter")
        );
        assert!(
            !suggestions
                .iter()
                .any(|suggestion| suggestion.value == "#+18")
        );

        let _ = app.dispatch(Message::Search(SearchMessage::Changed(String::from(
            "quiet tag:de",
        ))));
        let _ = app.dispatch(Message::Search(SearchMessage::ApplySuggestion(
            String::from("tag:design"),
        )));
        assert_eq!(app.search, "quiet tag:design");
        assert!(!app.search_open);
        assert_eq!(app.visible_ids, vec![quiet.id]);

        let _ = app.dispatch(Message::Search(SearchMessage::Changed(String::from("+18"))));
        assert_eq!(app.visible_ids.len(), 1);
        assert_eq!(app.visible_ids[0], restricted.id);
    }

    #[test]
    fn views_build_with_notes_tag_pills_and_overflowing_modal_content() {
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.library = Library::new();
        let bookmark = app
            .library
            .add_url("https://example.com/view-notes")
            .unwrap();
        app.library
            .set_notes(bookmark.id, "A private note\nwith two lines");
        app.library.set_tags(
            bookmark.id,
            (0..MAX_TAGS).map(|index| format!("tag-{index}")).collect(),
        );
        app.invalidate_visible();
        app.sync_visible();

        let mut form = AddForm::new();
        form.tags = bookmark.tags.clone();
        form.tag_draft = text_editor::Content::with_text("dra");
        form.notes = text_editor::Content::with_text("Line one\nLine two");
        app.add_form = Some(form);
        let _ = app.view();

        app.add_form = None;
        let _ = app.view();
    }
}
