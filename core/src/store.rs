//! The in-memory bookmark collection and its operations.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{DateTime, SecondsFormat, Utc};
use uuid::Uuid;

use crate::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, EnrichStatus, Kind, PreviewData};
use crate::classify::{self, AddError, humanize_slug};

/// The whole saved library.
#[derive(Debug, Clone, Default)]
pub struct Library {
    /// Saved bookmarks, in insertion order.
    pub bookmarks: Vec<Bookmark>,
}

impl Library {
    /// Create an empty library.
    pub fn new() -> Self {
        Self {
            bookmarks: Vec::new(),
        }
    }

    /// Classify and save a pasted link.
    pub fn add_url(&mut self, input: &str) -> Result<Bookmark, AddError> {
        let parsed = classify::classify(input)?;
        let id = Uuid::new_v4();
        let timestamp = now();
        let bookmark = Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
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
            preview_hash: None,
            tags: Vec::new(),
            favorite: false,
            created_at: timestamp.clone(),
            updated_at: timestamp,
            published_at: None,
            meta: parsed.meta,
            stats: None,
            enriched: parsed.kind == Kind::Image,
            enrich_status: (parsed.kind == Kind::Image).then_some(EnrichStatus::Done),
            title_is_custom: false,
            starter: false,
            extra: BTreeMap::new(),
        };
        self.bookmarks.push(bookmark.clone());
        Ok(bookmark)
    }

    /// Save a photo already stored in the library's media folder as an image bookmark.
    pub fn add_local_image(&mut self, media_path: &str, source_name: &str) -> Bookmark {
        let id = Uuid::new_v4();
        let timestamp = now();
        let title = local_image_title(Path::new(source_name));

        let bookmark = Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
            id,
            url: media_path.to_string(),
            kind: Kind::Image,
            title,
            description: String::from("Photo from your device."),
            site: String::from("Local file"),
            author: None,
            handle: None,
            image_url: None,
            local_image: Some(media_path.to_string()),
            preview_hash: None,
            tags: Vec::new(),
            favorite: false,
            created_at: timestamp.clone(),
            updated_at: timestamp,
            published_at: None,
            meta: None,
            stats: None,
            enriched: true,
            enrich_status: Some(EnrichStatus::Done),
            title_is_custom: false,
            starter: false,
            extra: BTreeMap::new(),
        };
        self.bookmarks.push(bookmark.clone());
        bookmark
    }

    /// Re-classify an existing bookmark from a new link, preserving user fields.
    pub fn replace_url(&mut self, id: Uuid, input: &str) -> Result<Option<Kind>, AddError> {
        let parsed = classify::classify(input)?;
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return Ok(None);
        };
        if bookmark.is_read_only() {
            return Ok(None);
        }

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
        bookmark.preview_hash = None;
        bookmark.published_at = None;
        bookmark.meta = parsed.meta;
        bookmark.stats = None;
        bookmark.enriched = parsed.kind == Kind::Image;
        bookmark.enrich_status = bookmark.enriched.then_some(EnrichStatus::Done);
        touch(bookmark);

        Ok(Some(parsed.kind))
    }

    /// Replace an existing bookmark's source with a photo already stored in `media/`.
    pub fn replace_local_image(
        &mut self,
        id: Uuid,
        media_path: &str,
        source_name: &str,
    ) -> Option<Kind> {
        let bookmark = self
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == id)?;
        if bookmark.is_read_only() {
            return None;
        }

        if !bookmark.title_is_custom {
            bookmark.title = local_image_title(Path::new(source_name));
        }
        bookmark.url = media_path.to_string();
        bookmark.kind = Kind::Image;
        bookmark.description = String::from("Photo from your device.");
        bookmark.site = String::from("Local file");
        bookmark.author = None;
        bookmark.handle = None;
        bookmark.image_url = None;
        bookmark.local_image = Some(media_path.to_string());
        bookmark.preview_hash = None;
        bookmark.published_at = None;
        bookmark.meta = None;
        bookmark.stats = None;
        bookmark.enriched = true;
        bookmark.enrich_status = Some(EnrichStatus::Done);
        touch(bookmark);

        Some(Kind::Image)
    }

    /// Insert a pre-built bookmark (used for the starter shelf).
    pub(crate) fn push_ready(&mut self, mut bookmark: Bookmark) -> Uuid {
        let id = Uuid::new_v4();
        bookmark.id = id;
        bookmark.starter = true;
        self.bookmarks.push(bookmark);
        id
    }

    /// Forget a bookmark.
    pub fn remove(&mut self, id: Uuid) -> Option<Bookmark> {
        let index = self
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.id == id && !bookmark.is_read_only())?;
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
            .partition(|bookmark| bookmark.starter && !bookmark.is_read_only());
        self.bookmarks = others;
        starters
    }

    /// Star or unstar a bookmark. Returns the new favorite state.
    pub fn toggle_favorite(&mut self, id: Uuid) -> Option<bool> {
        let bookmark = self
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == id)?;
        if bookmark.is_read_only() {
            return None;
        }
        bookmark.favorite = !bookmark.favorite;
        touch(bookmark);
        Some(bookmark.favorite)
    }

    /// Find one bookmark by id.
    pub fn find(&self, id: Uuid) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|bookmark| bookmark.id == id)
    }

    /// Find an existing bookmark whose canonical URL matches `input`.
    pub fn duplicate_of(
        &self,
        input: &str,
        excluding: Option<Uuid>,
    ) -> Result<Option<&Bookmark>, AddError> {
        let canonical = classify::canonical_url(input)?;
        Ok(self.duplicate_of_canonical(&canonical, excluding))
    }

    /// Find an existing bookmark matching an already-canonicalized URL.
    pub fn duplicate_of_canonical(
        &self,
        canonical: &str,
        excluding: Option<Uuid>,
    ) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|bookmark| {
            Some(bookmark.id) != excluding
                && bookmark.local_image.is_none()
                && (bookmark.url == canonical
                    || classify::canonical_url(&bookmark.url)
                        .is_ok_and(|existing| existing == canonical))
        })
    }

    /// Replace a bookmark's tags, normalising case and duplicates.
    pub fn set_tags(&mut self, id: Uuid, tags: Vec<String>) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() {
            return false;
        }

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
        touch(bookmark);
        true
    }

    /// Give a bookmark a user-chosen title that previews must not overwrite.
    pub fn set_title(&mut self, id: Uuid, title: &str) -> bool {
        let title = title.trim();
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if title.is_empty() || bookmark.is_read_only() {
            return false;
        }
        bookmark.title = title.to_string();
        bookmark.title_is_custom = true;
        touch(bookmark);
        true
    }

    /// Set a bookmark's favorite state explicitly.
    pub fn set_favorite(&mut self, id: Uuid, favorite: bool) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() {
            return false;
        }
        bookmark.favorite = favorite;
        touch(bookmark);
        true
    }

    /// Record the content-addressed preview filename, returning true when it changed.
    pub fn set_preview_hash(&mut self, id: Uuid, hash_name: &str) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() || bookmark.preview_hash.as_deref() == Some(hash_name) {
            return false;
        }
        bookmark.preview_hash = Some(hash_name.to_string());
        touch(bookmark);
        true
    }

    /// Clear failed or cached preview state before a manual refresh.
    pub fn reset_preview_for_refresh(&mut self, id: Uuid) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() {
            return false;
        }
        bookmark.preview_hash = None;
        if bookmark.kind != Kind::Image && bookmark.local_image.is_none() {
            bookmark.enriched = false;
            bookmark.enrich_status = None;
        }
        touch(bookmark);
        true
    }

    /// Merge fetched preview metadata into a bookmark.
    pub fn apply_preview(&mut self, id: Uuid, preview: PreviewData) {
        self.apply_preview_with_options(id, preview, false);
    }

    /// Replace stale preview metadata and image information after a manual refresh.
    pub fn apply_refreshed_preview(&mut self, id: Uuid, preview: PreviewData) {
        self.apply_preview_with_options(id, preview, true);
    }

    fn apply_preview_with_options(&mut self, id: Uuid, preview: PreviewData, refresh: bool) {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return;
        };
        if bookmark.is_read_only() {
            return;
        }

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
            && let Some(image_url) = preview.image_url.filter(|value| !value.trim().is_empty())
        {
            let replace_image = refresh || bookmark.image_url.is_none();
            if replace_image && bookmark.image_url.as_deref() != Some(image_url.as_str()) {
                bookmark.image_url = Some(image_url);
                bookmark.preview_hash = None;
            }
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
        bookmark.enrich_status = Some(EnrichStatus::Done);
        touch(bookmark);
    }

    /// Record a failed preview fetch so the bookmark can be retried later.
    pub fn mark_previewed(&mut self, id: Uuid) {
        if let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id)
            && !bookmark.is_read_only()
            && (bookmark.enriched || bookmark.enrich_status != Some(EnrichStatus::Failed))
        {
            bookmark.enriched = false;
            bookmark.enrich_status = Some(EnrichStatus::Failed);
            touch(bookmark);
        }
    }

    /// Replace a bookmark's short metadata, such as fresh image dimensions.
    pub fn set_meta(&mut self, id: Uuid, meta: &str) -> bool {
        let meta = meta.trim();
        if meta.is_empty() {
            return false;
        }
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() || bookmark.meta.as_deref() == Some(meta) {
            return false;
        }
        bookmark.meta = Some(meta.to_string());
        touch(bookmark);
        true
    }

    /// Fill in metadata (such as image dimensions) only when none is set yet.
    pub fn set_meta_if_missing(&mut self, id: Uuid, meta: &str) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() {
            return false;
        }
        if bookmark.meta.is_none() {
            bookmark.meta = Some(meta.to_string());
            touch(bookmark);
            true
        } else {
            false
        }
    }
}

/// Deterministically merge a Syncthing conflict copy into an existing bookmark.
pub fn merge_conflict(left: &Bookmark, right: &Bookmark) -> Bookmark {
    let right_wins = match (
        parse_timestamp(&left.updated_at),
        parse_timestamp(&right.updated_at),
    ) {
        (Some(left_time), Some(right_time)) => match right_time.cmp(&left_time) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => canonical(right) > canonical(left),
        },
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (None, None) => canonical(right) > canonical(left),
    };

    let mut merged = if right_wins {
        right.clone()
    } else {
        left.clone()
    };
    let mut tags = BTreeSet::new();
    tags.extend(left.tags.iter().cloned());
    tags.extend(right.tags.iter().cloned());
    merged.tags = tags.into_iter().collect();
    merged
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|timestamp| timestamp.with_timezone(&Utc))
}

fn canonical(bookmark: &Bookmark) -> String {
    // Ignore tags so merging is associative: the tag union must not change
    // which field set wins when two copies share the same timestamp.
    let mut comparable = bookmark.clone();
    comparable.tags.clear();
    serde_json::to_string(&comparable).unwrap_or_default()
}

fn touch(bookmark: &mut Bookmark) {
    bookmark.updated_at = now();
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn local_image_title(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(humanize_slug)
        .unwrap_or_else(|| String::from("Local image"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn starter() -> Library {
        crate::sample::starter(|name| format!("media/{name}"))
    }

    #[test]
    fn duplicate_detection_uses_canonical_urls_and_can_exclude_self() {
        let mut library = Library::new();
        let article = library
            .add_url("https://example.com/notes?utm_source=mail#intro")
            .unwrap();
        let tweet = library
            .add_url("https://twitter.com/jack/status/20?s=20")
            .unwrap();

        let duplicate = library
            .duplicate_of("EXAMPLE.COM/notes?fbclid=tracking", None)
            .unwrap()
            .unwrap();
        assert_eq!(duplicate.id, article.id);
        assert!(
            library
                .duplicate_of("https://example.com/notes", Some(article.id))
                .unwrap()
                .is_none()
        );

        let duplicate_tweet = library
            .duplicate_of("https://mobile.twitter.com/jack/status/20#frag", None)
            .unwrap()
            .unwrap();
        assert_eq!(duplicate_tweet.id, tweet.id);
        assert_eq!(duplicate_tweet.url, "https://x.com/jack/status/20");
        assert!(
            library
                .duplicate_of("https://example.com/other", None)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            library.duplicate_of("ftp://example.com/file", None),
            Err(AddError::UnsupportedScheme)
        );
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
    fn failed_previews_are_retried_while_successes_and_legacy_items_skip() {
        let mut library = Library::new();
        let bookmark = library
            .add_url("https://example.com/blog/fresh-notes")
            .unwrap();
        assert!(bookmark.enrich_status.is_none());
        assert!(bookmark.needs_preview());

        library.mark_previewed(bookmark.id);
        let failed = library.find(bookmark.id).unwrap();
        assert!(!failed.enriched);
        assert_eq!(failed.enrich_status, Some(EnrichStatus::Failed));
        assert!(failed.needs_preview());

        library.apply_preview(
            bookmark.id,
            PreviewData {
                title: Some(String::from("Fresh Notes")),
                description: None,
                site: None,
                author: None,
                handle: None,
                image_url: None,
                published_at: None,
                meta: None,
                stats: None,
            },
        );
        let done = library.find(bookmark.id).unwrap();
        assert!(done.enriched);
        assert_eq!(done.enrich_status, Some(EnrichStatus::Done));
        assert!(!done.needs_preview());

        library.mark_previewed(bookmark.id);
        let failed_again = library.find(bookmark.id).unwrap();
        assert!(!failed_again.enriched);
        assert_eq!(failed_again.enrich_status, Some(EnrichStatus::Failed));
        assert!(failed_again.needs_preview());

        let legacy = library
            .add_url("https://example.com/blog/legacy-notes")
            .unwrap();
        {
            let stored = library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == legacy.id)
                .unwrap();
            stored.enriched = true;
            stored.enrich_status = None;
        }
        let legacy = library.find(legacy.id).unwrap();
        assert!(legacy.preview_is_complete());
        assert!(!legacy.needs_preview());

        let pending = library
            .add_url("https://example.com/blog/pending-notes")
            .unwrap();
        assert!(pending.enrich_status.is_none());
        assert!(!pending.enriched);
        assert!(pending.needs_preview());

        let read_only = library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == pending.id)
            .unwrap();
        read_only.schema_version = CURRENT_SCHEMA_VERSION + 1;
        assert!(!read_only.needs_preview());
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
    fn mutations_assign_uuids_and_bump_updated_at() {
        let mut library = Library::new();
        let first = library.add_url("https://x.com/jack/status/20").unwrap();
        let second = library.add_url("https://example.com/next").unwrap();
        assert_ne!(first.id, second.id);
        assert!(!first.updated_at.is_empty());

        library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == first.id)
            .unwrap()
            .updated_at = String::from("2000-01-01T00:00:00.000Z");
        assert_eq!(library.toggle_favorite(first.id), Some(true));
        let stored = library.find(first.id).unwrap();
        assert!(stored.favorite);
        assert!(
            parse_timestamp(&stored.updated_at).unwrap()
                > parse_timestamp("2000-01-01T00:00:00Z").unwrap()
        );
    }

    #[test]
    fn preview_hash_is_recorded_only_when_it_changes() {
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/cover.png").unwrap();
        assert!(library.set_preview_hash(bookmark.id, "abc.png"));
        assert!(!library.set_preview_hash(bookmark.id, "abc.png"));
        assert_eq!(
            library.find(bookmark.id).unwrap().preview_hash.as_deref(),
            Some("abc.png")
        );
    }

    #[test]
    fn conflict_merge_prefers_newer_fields_and_unions_tags() {
        let mut library = Library::new();
        let base = library
            .add_url("https://example.com/blog/fresh-notes")
            .unwrap();
        let mut older = base.clone();
        older.title = String::from("Older title");
        older.tags = vec![String::from("zeta"), String::from("alpha")];
        older.updated_at = String::from("2026-01-01T00:00:00.000Z");

        let mut newer = base.clone();
        newer.title = String::from("Newer title");
        newer.tags = vec![String::from("beta"), String::from("alpha")];
        newer.updated_at = String::from("2026-02-01T00:00:00.000Z");

        let merged = merge_conflict(&older, &newer);
        assert_eq!(merged.title, "Newer title");
        assert_eq!(merged.tags, vec!["alpha", "beta", "zeta"]);
        assert_eq!(merged.updated_at, "2026-02-01T00:00:00.000Z");

        let reverse = merge_conflict(&newer, &older);
        assert_eq!(reverse, merged);
    }

    #[test]
    fn conflict_merge_tie_breaks_deterministically() {
        let mut library = Library::new();
        let first = library.add_url("https://example.com/notes").unwrap();
        let mut left = first.clone();
        left.title = String::from("Left");
        left.tags = vec![String::from("zulu")];
        left.updated_at = String::from("2026-01-01T00:00:00.000Z");
        let mut right = first.clone();
        right.title = String::from("Right");
        right.tags = vec![String::from("alpha")];
        right.updated_at = String::from("2026-01-01T00:00:00.000Z");
        let mut third = first.clone();
        third.title = String::from("Middle");
        third.tags = vec![String::from("mike")];
        third.updated_at = String::from("2026-01-01T00:00:00.000Z");

        let merged_a = merge_conflict(&left, &right);
        let merged_b = merge_conflict(&right, &left);
        assert_eq!(merged_a, merged_b);

        let folded_left = merge_conflict(&merge_conflict(&left, &right), &third);
        let folded_right = merge_conflict(&left, &merge_conflict(&right, &third));
        assert_eq!(folded_left, folded_right);
        assert_eq!(folded_left.tags, vec!["alpha", "mike", "zulu"]);
    }

    #[test]
    fn conflict_merge_keeps_winning_schema_and_unknown_fields() {
        let mut library = Library::new();
        let base = library
            .add_url("https://example.com/blog/fresh-notes")
            .unwrap();

        let mut older = base.clone();
        older.title = String::from("Older");
        older.updated_at = String::from("2026-01-01T00:00:00.000Z");
        older.schema_version = CURRENT_SCHEMA_VERSION;
        older.extra.insert(String::from("old_only"), json!("left"));

        let mut newer = base.clone();
        newer.title = String::from("Newer");
        newer.updated_at = String::from("2026-02-01T00:00:00.000Z");
        newer.schema_version = CURRENT_SCHEMA_VERSION + 1;
        newer
            .extra
            .insert(String::from("future"), json!({"nested": [1, 2, 3]}));

        let merged = merge_conflict(&older, &newer);
        assert_eq!(merged.title, "Newer");
        assert_eq!(merged.schema_version, CURRENT_SCHEMA_VERSION + 1);
        assert_eq!(
            merged.extra.get("future"),
            Some(&json!({"nested": [1, 2, 3]}))
        );
        assert!(!merged.extra.contains_key("old_only"));
        assert_eq!(merge_conflict(&newer, &older), merged);
    }

    #[test]
    fn newer_schema_items_reject_mutations() {
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/original").unwrap();
        let id = bookmark.id;
        let original_url = bookmark.url.clone();
        let stored = library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == id)
            .unwrap();
        stored.schema_version = CURRENT_SCHEMA_VERSION + 1;
        stored.enriched = false;
        let original_title = stored.title.clone();

        assert!(library.find(id).unwrap().is_read_only());
        assert_eq!(library.toggle_favorite(id), None);
        assert!(!library.set_title(id, "Changed"));
        assert!(!library.set_tags(id, vec![String::from("tag")]));
        assert!(!library.set_favorite(id, true));
        assert!(!library.set_preview_hash(id, "preview.png"));
        library.apply_preview(
            id,
            PreviewData {
                title: Some(String::from("Changed")),
                description: Some(String::from("Changed")),
                site: Some(String::from("Changed")),
                author: None,
                handle: None,
                image_url: Some(String::from("https://example.com/image.png")),
                published_at: None,
                meta: Some(String::from("Changed")),
                stats: None,
            },
        );
        library.mark_previewed(id);
        assert!(!library.set_meta_if_missing(id, "10 × 10"));
        assert!(
            library
                .replace_url(id, "https://example.com/changed")
                .unwrap()
                .is_none()
        );
        assert!(
            library
                .replace_local_image(id, "media/changed.png", "changed.png")
                .is_none()
        );
        assert!(library.remove(id).is_none());

        let stored = library.find(id).unwrap();
        assert_eq!(stored.title, original_title);
        assert_eq!(stored.url, original_url);
        assert!(!stored.favorite);
        assert!(stored.tags.is_empty());
        assert!(!stored.enriched);
        assert_eq!(stored.preview_hash, None);
        assert_eq!(stored.meta, None);
        assert_eq!(stored.image_url, None);
    }

    #[test]
    fn starter_bookmarks_are_removed_without_touching_saved_ones() {
        let mut library = starter();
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
    fn local_images_use_readable_filenames_as_titles_and_relative_media_paths() {
        let mut library = Library::new();
        let bookmark = library.add_local_image("media/abc123.png", "kyoto-dusk.png");
        assert_eq!(bookmark.kind, Kind::Image);
        assert_eq!(bookmark.title, "Kyoto Dusk");
        assert_eq!(bookmark.local_image.as_deref(), Some("media/abc123.png"));
        assert_eq!(bookmark.url, "media/abc123.png");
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
    fn manual_refresh_replaces_preview_but_preserves_user_fields() {
        let mut library = Library::new();
        let bookmark = library
            .add_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
            .unwrap();
        library.set_title(bookmark.id, "My own title");
        library.set_tags(bookmark.id, vec![String::from("video")]);
        library.set_favorite(bookmark.id, true);
        library.set_preview_hash(bookmark.id, "old.png");
        library.apply_preview(
            bookmark.id,
            PreviewData {
                title: Some(String::from("Old title")),
                description: Some(String::from("Old description")),
                image_url: None,
                ..PreviewData::default()
            },
        );
        library.mark_previewed(bookmark.id);

        assert!(library.reset_preview_for_refresh(bookmark.id));
        let reset = library.find(bookmark.id).unwrap();
        assert_eq!(reset.preview_hash, None);
        assert!(!reset.enriched);
        assert_eq!(reset.enrich_status, None);

        library.apply_refreshed_preview(
            bookmark.id,
            PreviewData {
                title: Some(String::from("Fresh title")),
                description: Some(String::from("Fresh description")),
                image_url: Some(String::from("https://example.com/fresh.png")),
                ..PreviewData::default()
            },
        );
        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.title, "My own title");
        assert!(stored.title_is_custom);
        assert_eq!(stored.tags, vec!["video"]);
        assert!(stored.favorite);
        assert_eq!(stored.description, "Fresh description");
        assert_eq!(
            stored.image_url.as_deref(),
            Some("https://example.com/fresh.png")
        );
        assert_eq!(stored.preview_hash, None);
        assert_eq!(stored.enrich_status, Some(EnrichStatus::Done));

        let stored = library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == bookmark.id)
            .unwrap();
        stored.schema_version = CURRENT_SCHEMA_VERSION + 1;
        assert!(!library.reset_preview_for_refresh(bookmark.id));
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
        library.set_preview_hash(bookmark.id, "old.png");
        library.set_tags(bookmark.id, vec![String::from("photo")]);

        let kind = library
            .replace_local_image(bookmark.id, "media/tidal.png", "tidal-garden.png")
            .unwrap();
        assert_eq!(kind, Kind::Image);

        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.kind, Kind::Image);
        assert_eq!(stored.url, "media/tidal.png");
        assert_eq!(stored.title, "Tidal Garden");
        assert_eq!(stored.local_image.as_deref(), Some("media/tidal.png"));
        assert_eq!(stored.preview_hash, None);
        assert_eq!(stored.site, "Local file");
        assert_eq!(stored.tags, vec!["photo"]);
        assert!(stored.enriched);
    }
}
