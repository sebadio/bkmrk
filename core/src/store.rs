//! The persisted bookmark collection and its operations.

use std::fs;
use std::io;
use std::path::Path;

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use crate::bookmark::{Bookmark, Kind, PreviewData};
use crate::classify::{self, AddError, humanize_slug};

/// The whole saved library.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    /// Saved bookmarks, in insertion order.
    pub bookmarks: Vec<Bookmark>,
    #[serde(default)]
    next_id: u64,
}

impl Default for Library {
    fn default() -> Self {
        Self::new()
    }
}

impl Library {
    /// Create an empty library.
    pub fn new() -> Self {
        Self {
            bookmarks: Vec::new(),
            next_id: 1,
        }
    }

    /// Classify and save a pasted link.
    pub fn add_url(&mut self, input: &str) -> Result<Bookmark, AddError> {
        let parsed = classify::classify(input)?;
        let id = self.allocate_id();
        let bookmark = Bookmark {
            id,
            url: parsed.url,
            kind: parsed.kind,
            title: parsed.title,
            description: parsed.description,
            site: parsed.site,
            author: parsed.author,
            handle: parsed.handle,
            image_url: parsed.image_url,
            local_image: None,
            tags: Vec::new(),
            favorite: false,
            created_at: now(),
            published_at: None,
            meta: parsed.meta,
            stats: None,
            enriched: parsed.kind == Kind::Image,
            title_is_custom: false,
            starter: false,
        };
        self.bookmarks.push(bookmark.clone());
        Ok(bookmark)
    }

    /// Save a photo from disk as an image bookmark.
    pub fn add_local_image(&mut self, path: &Path) -> Bookmark {
        let id = self.allocate_id();
        let path_string = path.to_string_lossy().into_owned();
        let title = local_image_title(path);

        let bookmark = Bookmark {
            id,
            url: path_string.clone(),
            kind: Kind::Image,
            title,
            description: String::from("Photo from your device."),
            site: String::from("Local file"),
            author: None,
            handle: None,
            image_url: None,
            local_image: Some(path_string),
            tags: Vec::new(),
            favorite: false,
            created_at: now(),
            published_at: None,
            meta: None,
            stats: None,
            enriched: true,
            title_is_custom: false,
            starter: false,
        };
        self.bookmarks.push(bookmark.clone());
        bookmark
    }

    /// Re-classify an existing bookmark from a new link, preserving user fields.
    pub fn replace_url(&mut self, id: u64, input: &str) -> Result<Option<Kind>, AddError> {
        let parsed = classify::classify(input)?;
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return Ok(None);
        };

        let custom_title = bookmark.title_is_custom.then(|| bookmark.title.clone());
        bookmark.url = parsed.url;
        bookmark.kind = parsed.kind;
        if let Some(title) = custom_title {
            bookmark.title = title;
        } else {
            bookmark.title = parsed.title;
        }
        bookmark.description = parsed.description;
        bookmark.site = parsed.site;
        bookmark.author = parsed.author;
        bookmark.handle = parsed.handle;
        bookmark.image_url = parsed.image_url;
        bookmark.local_image = None;
        bookmark.published_at = None;
        bookmark.meta = parsed.meta;
        bookmark.stats = None;
        bookmark.enriched = parsed.kind == Kind::Image;

        Ok(Some(parsed.kind))
    }

    /// Replace an existing bookmark's source with a photo from disk.
    pub fn replace_local_image(&mut self, id: u64, path: &Path) -> Option<Kind> {
        let path_string = path.to_string_lossy().into_owned();
        let bookmark = self
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == id)?;

        if !bookmark.title_is_custom {
            bookmark.title = local_image_title(path);
        }
        bookmark.url = path_string.clone();
        bookmark.kind = Kind::Image;
        bookmark.description = String::from("Photo from your device.");
        bookmark.site = String::from("Local file");
        bookmark.author = None;
        bookmark.handle = None;
        bookmark.image_url = None;
        bookmark.local_image = Some(path_string);
        bookmark.published_at = None;
        bookmark.meta = None;
        bookmark.stats = None;
        bookmark.enriched = true;

        Some(Kind::Image)
    }

    /// Insert a pre-built bookmark (used for the starter shelf).
    pub(crate) fn push_ready(&mut self, mut bookmark: Bookmark) -> u64 {
        let id = self.allocate_id();
        bookmark.id = id;
        bookmark.starter = true;
        self.bookmarks.push(bookmark);
        id
    }

    /// Forget a bookmark.
    pub fn remove(&mut self, id: u64) -> Option<Bookmark> {
        let index = self
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.id == id)?;
        Some(self.bookmarks.remove(index))
    }

    /// How many bookmarks came from the starter shelf.
    pub fn starter_count(&self) -> usize {
        self.bookmarks
            .iter()
            .filter(|bookmark| bookmark.starter)
            .count()
    }

    /// Remove every starter-shelf bookmark, returning the removed entries.
    pub fn remove_starters(&mut self) -> Vec<Bookmark> {
        let (starters, others): (Vec<Bookmark>, Vec<Bookmark>) = self
            .bookmarks
            .drain(..)
            .partition(|bookmark| bookmark.starter);
        self.bookmarks = others;
        starters
    }

    /// Star or unstar a bookmark. Returns the new favorite state.
    pub fn toggle_favorite(&mut self, id: u64) -> Option<bool> {
        let bookmark = self
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == id)?;
        bookmark.favorite = !bookmark.favorite;
        Some(bookmark.favorite)
    }

    /// Find one bookmark by id.
    pub fn find(&self, id: u64) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|bookmark| bookmark.id == id)
    }

    /// Replace a bookmark's tags, normalising case and duplicates.
    pub fn set_tags(&mut self, id: u64, tags: Vec<String>) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };

        let mut normalized: Vec<String> = Vec::new();
        for tag in tags {
            let tag = tag
                .trim()
                .trim_start_matches('#')
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-");
            if !tag.is_empty() && !normalized.contains(&tag) {
                normalized.push(tag);
            }
            if normalized.len() >= 8 {
                break;
            }
        }
        bookmark.tags = normalized;
        true
    }

    /// Give a bookmark a user-chosen title that previews must not overwrite.
    pub fn set_title(&mut self, id: u64, title: &str) -> bool {
        let title = title.trim();
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if title.is_empty() {
            return false;
        }
        bookmark.title = title.to_string();
        bookmark.title_is_custom = true;
        true
    }

    /// Set a bookmark's favorite state explicitly.
    pub fn set_favorite(&mut self, id: u64, favorite: bool) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        bookmark.favorite = favorite;
        true
    }

    /// Merge fetched preview metadata into a bookmark.
    pub fn apply_preview(&mut self, id: u64, preview: PreviewData) {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return;
        };

        if !bookmark.title_is_custom
            && let Some(title) = preview.title.filter(|value| !value.trim().is_empty())
        {
            bookmark.title = title;
        }
        if let Some(description) = preview.description.filter(|value| !value.trim().is_empty()) {
            bookmark.description = description;
        }
        if let Some(site) = preview.site.filter(|value| !value.trim().is_empty()) {
            bookmark.site = site;
        }
        if let Some(author) = preview.author.filter(|value| !value.trim().is_empty()) {
            bookmark.author = Some(author);
        }
        if let Some(handle) = preview.handle.filter(|value| !value.trim().is_empty()) {
            bookmark.handle = Some(handle);
        }
        if bookmark.local_image.is_none()
            && bookmark.image_url.is_none()
            && let Some(image_url) = preview.image_url
        {
            bookmark.image_url = Some(image_url);
        }
        if let Some(published_at) = preview.published_at {
            bookmark.published_at = Some(published_at);
        }
        if let Some(meta) = preview.meta.filter(|value| !value.trim().is_empty()) {
            bookmark.meta = Some(meta);
        }
        if let Some(stats) = preview.stats.filter(|value| !value.trim().is_empty()) {
            bookmark.stats = Some(stats);
        }
        bookmark.enriched = true;
    }

    /// Mark a bookmark as attempted even when fetching its preview failed.
    pub fn mark_previewed(&mut self, id: u64) {
        if let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) {
            bookmark.enriched = true;
        }
    }

    /// Fill in metadata (such as image dimensions) only when none is set yet.
    pub fn set_meta_if_missing(&mut self, id: u64, meta: &str) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.meta.is_none() {
            bookmark.meta = Some(meta.to_string());
            true
        } else {
            false
        }
    }

    /// Read a library from disk. A missing file is not an error.
    pub fn load_from(path: &Path) -> io::Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let contents = fs::read_to_string(path)?;
        let mut library: Self = serde_json::from_str(&contents).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("could not parse library: {error}"),
            )
        })?;

        let highest_id = library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.id)
            .max()
            .unwrap_or(0);
        if library.next_id <= highest_id {
            library.next_id = highest_id + 1;
        }
        if !contents.contains("\"starter\"") {
            crate::sample::mark_legacy_starters(&mut library);
        }

        Ok(Some(library))
    }

    /// Write the library to disk, creating parent directories as needed.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, json)?;
        if fs::rename(&temporary, path).is_err() {
            let _ = fs::remove_file(path);
            fs::rename(&temporary, path)?;
        }
        Ok(())
    }

    fn allocate_id(&mut self) -> u64 {
        if self.next_id == 0 {
            self.next_id = self
                .bookmarks
                .iter()
                .map(|bookmark| bookmark.id)
                .max()
                .unwrap_or(0)
                + 1;
        }
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn local_image_title(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(humanize_slug)
        .unwrap_or_else(|| String::from("Local image"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bkmrk-{}-{name}.json", std::process::id()))
    }

    #[test]
    fn adding_tags_normalizes_hashes_case_and_duplicates() {
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        assert!(library.set_tags(
            bookmark.id,
            vec![
                String::from(" #Design "),
                String::from("design"),
                String::from("Web Dev"),
                String::from(""),
            ]
        ));
        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.tags, vec!["design", "web-dev"]);
    }

    #[test]
    fn preview_metadata_overrides_fallbacks_without_erasing_local_media() {
        let mut library = Library::new();
        let bookmark = library
            .add_url("https://example.com/blog/fresh-notes")
            .unwrap();
        library.apply_preview(
            bookmark.id,
            PreviewData {
                title: Some(String::from("Fresh Notes")),
                description: Some(String::from("A proper summary.")),
                site: Some(String::from("Example")),
                author: Some(String::from("Ada")),
                handle: None,
                image_url: Some(String::from("https://example.com/cover.png")),
                published_at: None,
                meta: Some(String::from("Essay")),
                stats: Some(String::from("3 min read")),
            },
        );

        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.title, "Fresh Notes");
        assert_eq!(stored.author.as_deref(), Some("Ada"));
        assert_eq!(stored.meta.as_deref(), Some("Essay"));
        assert_eq!(
            stored.image_url.as_deref(),
            Some("https://example.com/cover.png")
        );
        assert!(stored.enriched);
    }

    #[test]
    fn preview_keeps_a_classifier_thumbnail() {
        let mut library = Library::new();
        let bookmark = library
            .add_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
            .unwrap();
        assert_eq!(
            bookmark.image_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );

        library.apply_preview(
            bookmark.id,
            PreviewData {
                title: Some(String::from("A video title")),
                description: Some(String::from("A description.")),
                site: Some(String::from("YouTube")),
                author: None,
                handle: None,
                image_url: Some(String::from(
                    "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg",
                )),
                published_at: None,
                meta: None,
                stats: None,
            },
        );

        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.title, "A video title");
        assert_eq!(
            stored.image_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
    }

    #[test]
    fn libraries_round_trip_through_disk_and_keep_allocating_ids() {
        let path = scratch_file("round-trip");
        let mut library = Library::new();
        let first = library.add_url("https://x.com/jack/status/20").unwrap();
        library.toggle_favorite(first.id);
        library.save_to(&path).unwrap();

        let loaded = Library::load_from(&path).unwrap().unwrap();
        assert_eq!(loaded.bookmarks.len(), 1);
        assert!(loaded.bookmarks[0].favorite);
        assert!(
            Library::load_from(Path::new("/nonexistent/bkmrk/library.json"))
                .unwrap()
                .is_none()
        );

        let mut loaded = loaded;
        let second = loaded.add_url("https://example.com/next").unwrap();
        assert!(second.id > first.id);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn starter_bookmarks_are_removed_without_touching_saved_ones() {
        let mut library = crate::sample::starter(Path::new("/tmp/sample-art"));
        assert_eq!(library.starter_count(), 8);

        let saved = library.add_url("https://example.com/mine").unwrap();
        let removed = library.remove_starters();
        assert_eq!(removed.len(), 8);
        assert_eq!(library.starter_count(), 0);
        assert_eq!(library.bookmarks.len(), 1);
        assert_eq!(library.bookmarks[0].id, saved.id);
        assert!(!library.bookmarks[0].starter);
    }

    #[test]
    fn legacy_libraries_flag_known_starter_entries() {
        let mut library = Library::new();
        library
            .bookmarks
            .push(crate::sample::starter(Path::new("/tmp/sample-art")).bookmarks[0].clone());
        for bookmark in &mut library.bookmarks {
            bookmark.starter = false;
        }
        assert_eq!(crate::sample::mark_legacy_starters(&mut library), 1);
        assert_eq!(library.starter_count(), 1);
    }

    #[test]
    fn local_images_use_readable_filenames_as_titles() {
        let mut library = Library::new();
        let bookmark = library.add_local_image(Path::new("/tmp/kyoto-dusk.png"));
        assert_eq!(bookmark.kind, Kind::Image);
        assert_eq!(bookmark.title, "Kyoto Dusk");
        assert_eq!(bookmark.local_image.as_deref(), Some("/tmp/kyoto-dusk.png"));
    }

    #[test]
    fn custom_titles_survive_preview_enrichment() {
        let mut library = Library::new();
        let bookmark = library
            .add_url("https://example.com/blog/fresh-notes")
            .unwrap();
        assert!(library.set_title(bookmark.id, "  My own title  "));
        library.apply_preview(
            bookmark.id,
            PreviewData {
                title: Some(String::from("Page title")),
                description: Some(String::from("A proper summary.")),
                site: None,
                author: None,
                handle: None,
                image_url: None,
                published_at: None,
                meta: None,
                stats: None,
            },
        );

        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.title, "My own title");
        assert!(stored.title_is_custom);
        assert_eq!(stored.description, "A proper summary.");
    }

    #[test]
    fn replacing_a_link_reclassifies_it_and_keeps_user_fields() {
        let mut library = Library::new();
        let bookmark = library
            .add_url("https://example.com/blog/fresh-notes")
            .unwrap();
        library.set_title(bookmark.id, "My own title");
        library.set_tags(bookmark.id, vec![String::from("+18")]);
        library.set_favorite(bookmark.id, true);

        let kind = library
            .replace_url(bookmark.id, "https://x.com/jack/status/20")
            .unwrap()
            .unwrap();
        assert_eq!(kind, Kind::Tweet);

        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.id, bookmark.id);
        assert_eq!(stored.kind, Kind::Tweet);
        assert_eq!(stored.url, "https://x.com/jack/status/20");
        assert_eq!(stored.title, "My own title");
        assert!(stored.title_is_custom);
        assert_eq!(stored.tags, vec!["+18"]);
        assert!(stored.favorite);
        assert!(!stored.enriched);
    }

    #[test]
    fn replacing_with_a_local_image_resets_source_metadata() {
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        library.set_tags(bookmark.id, vec![String::from("photo")]);

        let kind = library
            .replace_local_image(bookmark.id, Path::new("/tmp/tidal-garden.png"))
            .unwrap();
        assert_eq!(kind, Kind::Image);

        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.kind, Kind::Image);
        assert_eq!(stored.url, "/tmp/tidal-garden.png");
        assert_eq!(stored.title, "Tidal Garden");
        assert_eq!(stored.local_image.as_deref(), Some("/tmp/tidal-garden.png"));
        assert_eq!(stored.site, "Local file");
        assert_eq!(stored.tags, vec!["photo"]);
        assert!(stored.enriched);
    }
}
