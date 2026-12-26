//! bkmrk — a bookmarks shelf that unpacks links into the right shape.
//!
//! The app is one iced TEA screen: a sidebar for views, a link composer, and a
//! responsive one-to-three-column feed of kind-aware cards (tweet embeds,
//! photo tiles, manga entries, video previews, and reading links).

pub use bkmrk_core as core;

mod loader;
mod storage;
mod style;
mod theme;
mod update;
mod views;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use iced::font::{self, Font};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::image::Handle;
use iced::{Element, Size, Subscription, Task, Theme, time, window};
use iced_fonts::LUCIDE_FONT_BYTES;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::core::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, PreviewData};
use crate::core::query::{self, Sort, View};
use crate::core::store::Library;
use crate::storage::Settings;
use crate::update::{
    AddFormMessage, LibrarySwitchMessage, SearchMessage, SettingsMessage, StartupData,
    SwitchedLibrary,
};

pub(crate) const CARD_HEIGHT: f32 = 396.0;
pub(crate) const CARD_MIN_WIDTH: f32 = 320.0;
pub(crate) const CARD_MAX_WIDTH: f32 = 440.0;
pub(crate) const CARD_GAP: f32 = 18.0;
pub(crate) const CARD_MAX_COLUMNS: usize = 3;
pub(crate) const SIDEBAR_WIDTH: f32 = 246.0;
pub(crate) const SIDEBAR_COLLAPSED_WIDTH: f32 = 76.0;
/// Keeps the expanded sidebar, main padding, and at least one minimum-width
/// card comfortably visible.
pub(crate) const MIN_WINDOW_WIDTH: f32 = 1040.0;
pub(crate) const MIN_WINDOW_HEIGHT: f32 = 700.0;
pub(crate) const IMAGE_PREVIEW_HEIGHT: f32 = 170.0;
pub(crate) const VIDEO_PREVIEW_HEIGHT: f32 = 152.0;
pub(crate) const URL_INPUT_ID: &str = "bkmrk-url-input";
pub(crate) const TAGS_INPUT_ID: &str = "bkmrk-tags-input";
pub(crate) const SEARCH_INPUT_ID: &str = "bkmrk-search-input";
pub(crate) const CONTROL_HEIGHT: f32 = 44.0;
pub(crate) const FIELD_LINE_HEIGHT: f32 = 20.0;
pub(crate) const FIELD_PADDING_Y: f32 = 12.0;
pub(crate) const FIELD_TEXT_SIZE: f32 = 14.0;
pub(crate) const TOOLBAR_TOP: f32 = 36.0;
pub(crate) const MODAL_WIDTH: f32 = 520.0;
pub(crate) const DROPDOWN_WIDTH: f32 = 640.0;
pub(crate) const DROPDOWN_OFFSET: f32 = CONTROL_HEIGHT + 8.0;
/// Maximum number of image/preview tasks allowed to run at once.
pub(crate) const ENRICH_CONCURRENCY: usize = 6;
/// Built-in tag suggestions shown even when the library has no matching tags.
pub(crate) const DEFAULT_TAG_SUGGESTIONS: &[&str] = &["+18"];
/// Maximum number of tag suggestion chips shown in the Add/Edit dialog.
pub(crate) const TAG_SUGGESTION_LIMIT: usize = 6;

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
            min_size: Some(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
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
    state.active_theme().clone()
}

#[derive(Clone)]
pub(crate) enum ImageSlot {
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
pub(crate) enum LibrarySwitchAction {
    OpenExisting,
    MoveToEmpty,
    MergeHere,
}

/// State for the Add/Edit bookmark dialog. Its presence encodes that the modal
/// is open; `editing` distinguishes editing an existing bookmark from adding.
pub(crate) struct AddForm {
    pub(crate) editing: Option<Uuid>,
    pub(crate) url_input: String,
    pub(crate) title_input: String,
    pub(crate) tags_input: String,
    pub(crate) favorite: bool,
    pub(crate) image: Option<PathBuf>,
}

impl AddForm {
    pub(crate) fn new() -> Self {
        Self {
            editing: None,
            url_input: String::new(),
            title_input: String::new(),
            tags_input: String::new(),
            favorite: false,
            image: None,
        }
    }
}

/// The single user-facing notification channel.
#[derive(Debug, Clone)]
pub(crate) enum Notice {
    Sidebar(String),
    AddForm(String),
    SettingsSuccess(String),
    SettingsError(String),
}

impl Notice {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Sidebar(message)
            | Self::AddForm(message)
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
    },
    ImageLoaded {
        id: Uuid,
        version: u64,
        result: Result<loader::LoadedBookmarkImage, String>,
    },
    RetryImage(Uuid),
    BookmarkSaved {
        id: Uuid,
        version: u64,
        result: Result<storage::SaveOutcome, String>,
    },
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
    pub(crate) enriching: HashSet<Uuid>,
    pub(crate) preview_failed: HashSet<Uuid>,
    pub(crate) request_seq: u64,
    pub(crate) image_versions: HashMap<Uuid, u64>,
    pub(crate) preview_versions: HashMap<Uuid, u64>,
    pub(crate) save_versions: HashMap<Uuid, u64>,
    pub(crate) pending_saves: HashMap<Uuid, Bookmark>,
    pub(crate) enrich_semaphore: Arc<Semaphore>,
    pub(crate) hovered_card: Option<Uuid>,
    pub(crate) pending_delete: Option<Uuid>,
    pub(crate) trash: Vec<storage::TrashItem>,
    pub(crate) trash_open: bool,
    pub(crate) undo_trash: Option<UndoTrash>,
    pub(crate) pending_trash_delete: Option<Uuid>,
    pub(crate) pending_empty_trash: bool,
    pub(crate) themes: Vec<Theme>,
    pub(crate) theme_index: usize,
    pub(crate) settings: Settings,
    pub(crate) show_settings: bool,
    pub(crate) sidebar_collapsed: bool,
    pub(crate) library_switch: Option<PathBuf>,
    pub(crate) library_switching: bool,
    pub(crate) visible_ids: Vec<Uuid>,
    pub(crate) visible_dirty: bool,
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let paths = storage::default_paths();
        let settings = Settings::default();
        let themes = theme::catalog();
        let theme_index = theme::resolve_index(settings.theme_id, &settings.theme);
        let sidebar_collapsed = settings.sidebar_collapsed;

        let app = Self {
            loading: true,
            library: Library::new(),
            saved_hashes: HashMap::new(),
            network_enabled: false,
            paths: paths.clone(),
            view: View::All,
            sort: Sort::Newest,
            search: String::new(),
            search_open: false,
            add_form: None,
            notice: None,
            images: HashMap::new(),
            enriching: HashSet::new(),
            preview_failed: HashSet::new(),
            request_seq: 0,
            image_versions: HashMap::new(),
            preview_versions: HashMap::new(),
            save_versions: HashMap::new(),
            pending_saves: HashMap::new(),
            enrich_semaphore: Arc::new(Semaphore::new(ENRICH_CONCURRENCY)),
            hovered_card: None,
            pending_delete: None,
            trash: Vec::new(),
            trash_open: false,
            undo_trash: None,
            pending_trash_delete: None,
            pending_empty_trash: false,
            themes,
            theme_index,
            settings,
            show_settings: false,
            sidebar_collapsed,
            library_switch: None,
            library_switching: false,
            visible_ids: Vec::new(),
            visible_dirty: true,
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
            .with((self.add_form.is_some(), self.show_settings, self.trash_open))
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
                                if modifiers.command()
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
        if self.undo_trash.is_some() {
            subscriptions
                .push(time::every(StdDuration::from_millis(500)).map(|_| Message::UndoExpired));
        }
        Subscription::batch(subscriptions)
    }

    fn view(&self) -> Element<'_, Message> {
        views::view(self)
    }

    pub(crate) fn invalidate_visible(&mut self) {
        self.visible_dirty = true;
    }

    pub(crate) fn sync_visible(&mut self) {
        if self.visible_dirty {
            self.visible_ids =
                query::select(&self.library.bookmarks, &self.view, &self.search, self.sort)
                    .into_iter()
                    .map(|bookmark| bookmark.id)
                    .collect();
            self.visible_dirty = false;
        }
    }

    pub(crate) fn visible(&self) -> Vec<&Bookmark> {
        self.visible_ids
            .iter()
            .filter_map(|id| self.library.find(*id))
            .collect()
    }

    pub(crate) fn notice_for_sidebar(&self) -> Option<&str> {
        self.notice.as_ref().and_then(|notice| match notice {
            Notice::Sidebar(message) => Some(message.as_str()),
            _ => None,
        })
    }

    pub(crate) fn notice_for_add_form(&self) -> Option<&str> {
        self.notice.as_ref().and_then(|notice| match notice {
            Notice::AddForm(message) => Some(message.as_str()),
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
        if matches!(self.notice, Some(Notice::AddForm(_))) {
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

pub(crate) fn read_only_message(bookmark: &Bookmark) -> String {
    format!(
        "This bookmark uses schema version {}; this app supports version {}. Update bkmrk to edit, refresh, star, or delete it.",
        bookmark.schema_version, CURRENT_SCHEMA_VERSION
    )
}

pub(crate) fn parse_tags(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_string)
        .collect()
}

/// Normalize a tag the same way `Library::set_tags` does before comparing it.
fn normalize_tag_for_match(tag: &str) -> String {
    tag.trim()
        .trim_start_matches('#')
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// The text after the last comma is the tag currently being typed.
pub(crate) fn active_tag_fragment(input: &str) -> &str {
    input.rsplit(',').next().unwrap_or("").trim()
}

/// Rank tag suggestions from built-in defaults and existing library tags.
///
/// Tags already present in the comma-separated input are omitted. When the
/// active fragment is non-empty, only suggestions containing it are returned.
pub(crate) fn tag_suggestions(
    input: &str,
    existing: &[(String, usize)],
    limit: usize,
) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }

    let selected: Vec<String> = parse_tags(input)
        .iter()
        .map(|tag| normalize_tag_for_match(tag))
        .filter(|tag| !tag.is_empty())
        .collect();
    let fragment = normalize_tag_for_match(active_tag_fragment(input));
    let mut seen: Vec<String> = Vec::new();
    let mut suggestions: Vec<String> = Vec::new();

    let candidates = DEFAULT_TAG_SUGGESTIONS
        .iter()
        .map(|tag| (*tag).to_string())
        .chain(existing.iter().map(|(tag, _)| tag.clone()));

    for candidate in candidates {
        let normalized = normalize_tag_for_match(&candidate);
        if normalized.is_empty()
            || selected.iter().any(|tag| tag == &normalized)
            || seen.iter().any(|tag| tag == &normalized)
        {
            continue;
        }
        if !fragment.is_empty() && !normalized.contains(&fragment) {
            continue;
        }
        seen.push(normalized);
        suggestions.push(candidate);
        if suggestions.len() >= limit {
            break;
        }
    }

    suggestions
}

/// Replace the active tag fragment with a suggestion, deduplicate existing
/// tags, and leave a trailing separator ready for the next tag.
pub(crate) fn apply_tag_suggestion(input: &str, suggestion: &str) -> String {
    let mut parts: Vec<&str> = input.split(',').collect();
    parts.pop();
    let mut tags: Vec<String> = Vec::new();
    for tag in parts {
        let tag = tag.trim();
        if tag.is_empty() {
            continue;
        }
        let normalized = normalize_tag_for_match(tag);
        if normalized.is_empty()
            || tags
                .iter()
                .any(|existing| normalize_tag_for_match(existing) == normalized)
        {
            continue;
        }
        tags.push(tag.to_string());
    }

    let normalized_suggestion = normalize_tag_for_match(suggestion);
    if !normalized_suggestion.is_empty()
        && !tags
            .iter()
            .any(|existing| normalize_tag_for_match(existing) == normalized_suggestion)
    {
        tags.push(suggestion.to_string());
    }

    format!("{}, ", tags.join(", "))
}

pub(crate) fn has_restricted_tag(tags: &[String]) -> bool {
    tags.iter()
        .any(|tag| tag.eq_ignore_ascii_case("+18") || tag.eq_ignore_ascii_case("18+"))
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
    fn tag_suggestions_include_defaults_and_filter_existing_tags() {
        let existing = vec![
            (String::from("design"), 5),
            (String::from("reading"), 3),
            (String::from("web-dev"), 1),
        ];

        assert_eq!(
            tag_suggestions("", &existing, TAG_SUGGESTION_LIMIT),
            vec![
                String::from("+18"),
                String::from("design"),
                String::from("reading"),
                String::from("web-dev"),
            ]
        );
        assert_eq!(
            tag_suggestions("des", &existing, TAG_SUGGESTION_LIMIT),
            vec![String::from("design")]
        );
        assert_eq!(
            tag_suggestions("design, re", &existing, TAG_SUGGESTION_LIMIT),
            vec![String::from("reading")]
        );
        assert_eq!(
            tag_suggestions("#Design, ", &existing, TAG_SUGGESTION_LIMIT),
            vec![
                String::from("+18"),
                String::from("reading"),
                String::from("web-dev"),
            ]
        );
        assert_eq!(
            tag_suggestions("", &existing, 2),
            vec![String::from("+18"), String::from("design")]
        );
        assert_eq!(
            tag_suggestions("+18, ", &existing, TAG_SUGGESTION_LIMIT),
            vec![
                String::from("design"),
                String::from("reading"),
                String::from("web-dev"),
            ]
        );
    }

    #[test]
    fn tag_suggestions_update_the_active_fragment_and_dedupe() {
        assert_eq!(apply_tag_suggestion("", "design"), "design, ");
        assert_eq!(apply_tag_suggestion("de", "design"), "design, ");
        assert_eq!(
            apply_tag_suggestion("design, ", "reading"),
            "design, reading, "
        );
        assert_eq!(
            apply_tag_suggestion("design, re", "reading"),
            "design, reading, "
        );
        assert_eq!(
            apply_tag_suggestion("design, design, ", "design"),
            "design, "
        );
        assert_eq!(apply_tag_suggestion("  ,  ", "+18"), "+18, ");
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
