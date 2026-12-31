//! The in-memory bookmark collection and its operations.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{DateTime, SecondsFormat, Utc};
use fractional_index::FractionalIndex as Pos;
use uuid::Uuid;

use crate::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, EnrichStatus, Kind, PreviewData};
use crate::classify::{self, AddError, humanize_slug};
use crate::netscape::NetscapeEntry;

/// Counts from planning a Netscape bookmark HTML import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// New bookmarks prepared for saving.
    pub imported: usize,
    /// Links already present in the library.
    pub duplicates_existing: usize,
    /// Repeated links within the imported file.
    pub duplicates_in_file: usize,
    /// Links that were blank, malformed, or had no `HREF`.
    pub invalid: usize,
    /// Unsupported schemes keyed by lower-case scheme name.
    pub unsupported: BTreeMap<String, usize>,
}

impl ImportSummary {
    /// Total duplicate links skipped.
    pub fn duplicates(&self) -> usize {
        self.duplicates_existing + self.duplicates_in_file
    }
}

/// The whole saved library.
#[derive(Debug, Clone, Default)]
pub struct Library {
    /// Saved bookmarks, in insertion order.
    pub bookmarks: Vec<Bookmark>,
}

/// Maximum number of tags stored per bookmark.
pub const MAX_TAGS: usize = 8;

/// Normalize a tag the same way everywhere: trim, drop a leading `#`, lower-case,
/// turn whitespace into hyphens, and collapse to an empty string when invalid.
pub fn normalize_tag(tag: &str) -> String {
    tag.trim()
        .trim_start_matches('#')
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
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
        let position = self.next_top_position();
        let bookmark = Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
            id,
            url: parsed.url,
            kind: parsed.kind,
            title: parsed.title,
            description: parsed.description,
            notes: String::new(),
            site: parsed.site,
            author: parsed.author,
            handle: parsed.handle,
            image_url: parsed.image_url,
            local_image: None,
            preview_hash: None,
            tags: Vec::new(),
            favorite: false,
            position,
            created_at: timestamp.clone(),
            updated_at: timestamp.clone(),
            position_updated_at: timestamp,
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

    /// Prepare an import from parsed Netscape bookmark HTML without mutating
    /// this library. The returned bookmarks are positioned after all existing
    /// items in source order and are ready to persist before committing.
    pub fn plan_netscape_import(
        &self,
        entries: &[NetscapeEntry],
        missing_href: usize,
    ) -> (Vec<Bookmark>, ImportSummary) {
        let mut staging = self.clone();
        let mut summary = ImportSummary {
            invalid: missing_href,
            ..ImportSummary::default()
        };
        let original_len = self.bookmarks.len();

        for entry in entries {
            if let Some(scheme) = unsupported_scheme(&entry.url) {
                *summary.unsupported.entry(scheme).or_default() += 1;
                continue;
            }
            let parsed = match classify::classify(&entry.url) {
                Ok(parsed) => parsed,
                Err(AddError::UnsupportedScheme) => {
                    let scheme = url::Url::parse(entry.url.trim())
                        .map(|url| url.scheme().to_ascii_lowercase())
                        .unwrap_or_else(|_| String::from("unknown"));
                    *summary.unsupported.entry(scheme).or_default() += 1;
                    continue;
                }
                Err(_) => {
                    summary.invalid += 1;
                    continue;
                }
            };

            if self.duplicate_of_canonical(&parsed.url, None).is_some() {
                summary.duplicates_existing += 1;
                continue;
            }
            if staging.duplicate_of_canonical(&parsed.url, None).is_some() {
                summary.duplicates_in_file += 1;
                continue;
            }

            let bookmark = match staging.add_url(&entry.url) {
                Ok(bookmark) => bookmark,
                Err(_) => {
                    summary.invalid += 1;
                    continue;
                }
            };
            let title = entry.title.trim();
            if !title.is_empty() {
                staging.set_title(bookmark.id, title);
            }
            let tags = folder_tags(&entry.folders);
            if !tags.is_empty() {
                staging.set_tags(bookmark.id, tags);
            }
        }

        let last_position = self
            .bookmarks
            .iter()
            .max_by(|left, right| {
                left.position
                    .cmp(&right.position)
                    .then_with(|| left.id.cmp(&right.id))
            })
            .map(|bookmark| bookmark.position.clone());
        let mut cursor = last_position;
        for bookmark in staging.bookmarks.iter_mut().skip(original_len) {
            let position = match &cursor {
                Some(previous) => Pos::new_after(previous),
                None => Pos::default(),
            };
            bookmark.position = position.clone();
            bookmark.position_updated_at = bookmark.updated_at.clone();
            cursor = Some(position);
        }

        let imported = staging.bookmarks[original_len..].to_vec();
        summary.imported = imported.len();
        (imported, summary)
    }

    /// Save a photo already stored in the library's media folder as an image bookmark.
    pub fn add_local_image(&mut self, media_path: &str, source_name: &str) -> Bookmark {
        let id = Uuid::new_v4();
        let timestamp = now();
        let position = self.next_top_position();
        let title = local_image_title(Path::new(source_name));

        let bookmark = Bookmark {
            schema_version: CURRENT_SCHEMA_VERSION,
            id,
            url: media_path.to_string(),
            kind: Kind::Image,
            title,
            description: String::from("Photo from your device."),
            notes: String::new(),
            site: String::from("Local file"),
            author: None,
            handle: None,
            image_url: None,
            local_image: Some(media_path.to_string()),
            preview_hash: None,
            tags: Vec::new(),
            favorite: false,
            position,
            created_at: timestamp.clone(),
            updated_at: timestamp.clone(),
            position_updated_at: timestamp,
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

    /// A position before every current bookmark, so new items appear on top.
    fn next_top_position(&self) -> Pos {
        let first = self.bookmarks.iter().min_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.id.cmp(&right.id))
        });
        position_between(None, first.map(|bookmark| &bookmark.position)).unwrap_or_default()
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
            let tag = normalize_tag(&tag);
            if !tag.is_empty() && !normalized.contains(&tag) {
                normalized.push(tag);
            }
            if normalized.len() >= MAX_TAGS {
                break;
            }
        }
        if bookmark.tags == normalized {
            return true;
        }
        bookmark.tags = normalized;
        touch(bookmark);
        true
    }

    /// Replace a bookmark's plain-text notes, preserving multiline content.
    /// Unchanged notes and read-only bookmarks do not touch timestamps.
    pub fn set_notes(&mut self, id: Uuid, notes: &str) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() {
            return false;
        }
        if bookmark.notes == notes {
            return true;
        }
        bookmark.notes = notes.to_string();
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
        if bookmark.title == title && bookmark.title_is_custom {
            return true;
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
        if bookmark.favorite != favorite {
            bookmark.favorite = favorite;
            touch(bookmark);
        }
        true
    }

    /// Set a bookmark's manual ordering key without changing its content timestamp.
    pub fn set_position(&mut self, id: Uuid, position: Pos) -> bool {
        let Some(bookmark) = self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id) else {
            return false;
        };
        if bookmark.is_read_only() || bookmark.position == position {
            return false;
        }
        bookmark.position = position;
        touch_position(bookmark);
        true
    }

    /// Ensure every bookmark has a strictly increasing position in Custom
    /// order, keeping any read-only bookmarks fixed. Returns the IDs whose
    /// positions changed.
    pub fn repair_positions(&mut self) -> Vec<Uuid> {
        self.bookmarks.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.id.cmp(&right.id))
        });
        repair_positions(&mut self.bookmarks)
    }

    /// Place a bookmark between two neighbors, re-keying one conflicting equal
    /// key first when there is no room for a new fractional index. Nothing is
    /// changed if a valid key cannot be produced.
    pub fn set_position_between(
        &mut self,
        id: Uuid,
        above: Option<Uuid>,
        below: Option<Uuid>,
    ) -> bool {
        let Some(target_index) = self.bookmarks.iter().position(|bookmark| bookmark.id == id)
        else {
            return false;
        };
        if self.bookmarks[target_index].is_read_only() {
            return false;
        }
        if above == Some(id) || below == Some(id) || above.is_some() && above == below {
            return false;
        }

        let above_index = match above {
            Some(above_id) => self
                .bookmarks
                .iter()
                .position(|bookmark| bookmark.id == above_id),
            None => None,
        };
        if above.is_some() && above_index.is_none() {
            return false;
        }
        let below_index = match below {
            Some(below_id) => self
                .bookmarks
                .iter()
                .position(|bookmark| bookmark.id == below_id),
            None => None,
        };
        if below.is_some() && below_index.is_none() {
            return false;
        }

        let above_pos = above_index.map(|index| self.bookmarks[index].position.clone());
        let below_pos = below_index.map(|index| self.bookmarks[index].position.clone());
        let mut neighbor_update: Option<(usize, Pos)> = None;
        let new_position = match position_between(above_pos.as_ref(), below_pos.as_ref()) {
            Some(position) => position,
            None => {
                // Equal or inverted adjacent keys leave no room for a key
                // between them. Re-key one conflict neighbor in memory before
                // committing either bookmark.
                let (Some(above_idx), Some(below_idx)) = (above_index, below_index) else {
                    return false;
                };
                if !self.bookmarks[below_idx].is_read_only() {
                    let rekeyed = Pos::new_after(above_pos.as_ref().expect("above index resolved"));
                    let Some(position) = position_between(above_pos.as_ref(), Some(&rekeyed))
                    else {
                        return false;
                    };
                    neighbor_update = Some((below_idx, rekeyed));
                    position
                } else if !self.bookmarks[above_idx].is_read_only() {
                    let rekeyed =
                        Pos::new_before(below_pos.as_ref().expect("below index resolved"));
                    let Some(position) = position_between(above_pos.as_ref(), Some(&rekeyed))
                    else {
                        return false;
                    };
                    neighbor_update = Some((above_idx, rekeyed));
                    position
                } else {
                    return false;
                }
            }
        };

        let target_changed = self.bookmarks[target_index].position != new_position;
        if !target_changed && neighbor_update.is_none() {
            return false;
        }
        if let Some((index, position)) = neighbor_update {
            self.bookmarks[index].position = position;
            touch_position(&mut self.bookmarks[index]);
        }
        if target_changed {
            let target = &mut self.bookmarks[target_index];
            target.position = new_position;
            touch_position(target);
        }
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
///
/// Content fields follow `updated_at`; the manual position and its separate
/// timestamp follow `position_updated_at`; tags are unioned. Each choice is
/// associative so repeated conflict copies merge in any order.
pub fn merge_conflict(left: &Bookmark, right: &Bookmark) -> Bookmark {
    let right_content_wins = later_wins(
        parse_timestamp(&left.updated_at),
        parse_timestamp(&right.updated_at),
        || canonical_content(right).cmp(&canonical_content(left)),
    );
    let right_position_wins =
        later_wins(position_timestamp(left), position_timestamp(right), || {
            right
                .position
                .cmp(&left.position)
                .then_with(|| right.position_updated_at.cmp(&left.position_updated_at))
        });

    let mut merged = if right_content_wins {
        right.clone()
    } else {
        left.clone()
    };
    let position_source = if right_position_wins { right } else { left };
    merged.position = position_source.position.clone();
    merged.position_updated_at = position_source.position_updated_at.clone();

    let mut tags = BTreeSet::new();
    tags.extend(left.tags.iter().cloned());
    tags.extend(right.tags.iter().cloned());
    merged.tags = tags.into_iter().collect();
    merged
}

fn later_wins(
    left_time: Option<DateTime<Utc>>,
    right_time: Option<DateTime<Utc>>,
    tie_break: impl FnOnce() -> Ordering,
) -> bool {
    match (left_time, right_time) {
        (Some(left_time), Some(right_time)) => match right_time.cmp(&left_time) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => tie_break() == Ordering::Greater,
        },
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (None, None) => tie_break() == Ordering::Greater,
    }
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|timestamp| timestamp.with_timezone(&Utc))
}

fn position_timestamp(bookmark: &Bookmark) -> Option<DateTime<Utc>> {
    parse_timestamp(&bookmark.position_updated_at)
        .or_else(|| parse_timestamp(&bookmark.updated_at))
        .or_else(|| parse_timestamp(&bookmark.created_at))
}

fn canonical_content(bookmark: &Bookmark) -> String {
    // Ignore tags and position fields so each independently merged part stays
    // out of the tie-break and merging remains associative.
    let mut comparable = bookmark.clone();
    comparable.tags.clear();
    comparable.position = Pos::default();
    comparable.position_updated_at.clear();
    serde_json::to_string(&comparable).unwrap_or_default()
}

fn touch(bookmark: &mut Bookmark) {
    bookmark.updated_at = now();
}

fn touch_position(bookmark: &mut Bookmark) {
    bookmark.position_updated_at = now();
}

/// Ensure every item has a strictly increasing position in the supplied
/// Custom order. Read-only items are treated as fixed anchors; if their keys
/// make strict ordering impossible the whole repair is skipped. Returns the
/// IDs whose positions changed.
pub fn repair_positions(items: &mut [Bookmark]) -> Vec<Uuid> {
    if items
        .windows(2)
        .all(|window| window[0].position < window[1].position)
    {
        return Vec::new();
    }

    let fixed: Vec<Pos> = items
        .iter()
        .filter(|bookmark| bookmark.is_read_only())
        .map(|bookmark| bookmark.position.clone())
        .collect();
    if fixed.windows(2).any(|window| window[0] >= window[1]) {
        return Vec::new();
    }

    let mut planned: Vec<(usize, Pos)> = Vec::new();
    let mut cursor: Option<Pos> = None;
    let mut index = 0;
    while index < items.len() {
        if items[index].is_read_only() {
            cursor = Some(items[index].position.clone());
            index += 1;
            continue;
        }
        let start = index;
        while index < items.len() && !items[index].is_read_only() {
            index += 1;
        }
        let end = index;
        let right = (end < items.len()).then(|| items[end].position.clone());
        let left = cursor.clone();
        let mut positions = Vec::with_capacity(end - start);
        match (left.clone(), right) {
            (Some(left), Some(right)) => {
                if left >= right {
                    return Vec::new();
                }
                let mut previous = left;
                for _ in start..end {
                    let Some(position) = Pos::new_between(&previous, &right) else {
                        return Vec::new();
                    };
                    positions.push(position.clone());
                    previous = position;
                }
            }
            (None, Some(right)) => {
                let mut next = right;
                for _ in start..end {
                    let position = Pos::new_before(&next);
                    next = position.clone();
                    positions.push(position);
                }
                positions.reverse();
            }
            (Some(left), None) => {
                let mut previous = left;
                for _ in start..end {
                    let position = Pos::new_after(&previous);
                    previous = position.clone();
                    positions.push(position);
                }
            }
            (None, None) => {
                let mut previous = Pos::default();
                for offset in start..end {
                    if offset > start {
                        previous = Pos::new_after(&previous);
                    }
                    positions.push(previous.clone());
                }
            }
        }
        for (offset, position) in positions.into_iter().enumerate() {
            cursor = Some(position.clone());
            planned.push((start + offset, position));
        }
    }

    let mut changed = Vec::new();
    for (index, position) in planned {
        let bookmark = &mut items[index];
        if bookmark.position != position {
            bookmark.position = position;
            touch_position(bookmark);
            changed.push(bookmark.id);
        }
    }
    changed
}

/// Compute a key between `above` (earlier) and `below` (later).
fn position_between(above: Option<&Pos>, below: Option<&Pos>) -> Option<Pos> {
    match (above, below) {
        (Some(a), Some(b)) => Pos::new_between(a, b),
        (Some(a), None) => Some(Pos::new_after(a)),
        (None, Some(b)) => Some(Pos::new_before(b)),
        (None, None) => Some(Pos::default()),
    }
}

fn unsupported_scheme(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let colon = trimmed.find(':')?;
    let prefix = &trimmed[..colon];
    if prefix.is_empty()
        || prefix.contains('.')
        || prefix.len() == 1
        || prefix.eq_ignore_ascii_case("localhost")
        || !prefix.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
    {
        return None;
    }
    let scheme = prefix.to_ascii_lowercase();
    (scheme != "http" && scheme != "https").then_some(scheme)
}

fn folder_tags(folders: &[String]) -> Vec<String> {
    folders
        .iter()
        .enumerate()
        .filter(|(index, name)| !(*index == 0 && is_browser_root_folder(name)))
        .map(|(_, name)| name.clone())
        .collect()
}

fn is_browser_root_folder(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "bookmarks bar"
            | "bookmarks toolbar"
            | "bookmarks menu"
            | "other bookmarks"
            | "mobile bookmarks"
            | "favorites bar"
            | "favorites"
    )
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
    use crate::bookmark::TWEET_FALLBACK_DESCRIPTION;
    use crate::query::{Sort, View, select};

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
    fn netscape_import_plans_titles_tags_duplicates_and_order() {
        let mut library = Library::new();
        let existing = library
            .add_url("https://example.com/existing?utm_source=mail")
            .unwrap();

        let entries = vec![
            NetscapeEntry {
                url: String::from("https://example.com/existing?fbclid=1"),
                title: String::from("Already here"),
                folders: vec![String::from("Bookmarks bar")],
            },
            NetscapeEntry {
                url: String::from("file:///tmp/local.html"),
                title: String::from("Local file"),
                folders: vec![String::from("Bookmarks bar")],
            },
            NetscapeEntry {
                url: String::from("javascript:alert(1)"),
                title: String::from("Bookmarklet"),
                folders: vec![String::from("Bookmarks bar")],
            },
            NetscapeEntry {
                url: String::from("not a url at all"),
                title: String::from("Bad"),
                folders: vec![String::from("Bookmarks bar")],
            },
            NetscapeEntry {
                url: String::from("https://example.com/first?utm_medium=test#frag"),
                title: String::from("  First  "),
                folders: vec![
                    String::from("Bookmarks bar"),
                    String::from("Home Stuff"),
                    String::from("Nested"),
                ],
            },
            NetscapeEntry {
                url: String::from("https://example.com/first"),
                title: String::from("Repeated in file"),
                folders: vec![String::from("Bookmarks bar")],
            },
            NetscapeEntry {
                url: String::from("https://example.com/second"),
                title: String::new(),
                folders: vec![String::from("Other bookmarks")],
            },
            NetscapeEntry {
                url: String::from("https://example.com/third"),
                title: String::from("Third"),
                folders: vec![
                    String::from("Bookmarks bar"),
                    String::from("One"),
                    String::from("Two"),
                    String::from("Three"),
                    String::from("Four"),
                    String::from("Five"),
                    String::from("Six"),
                    String::from("Seven"),
                    String::from("Eight"),
                    String::from("Nine"),
                ],
            },
        ];

        let (bookmarks, summary) = library.plan_netscape_import(&entries, 2);
        assert_eq!(summary.imported, 3);
        assert_eq!(summary.duplicates_existing, 1);
        assert_eq!(summary.duplicates(), 2);
        assert_eq!(summary.duplicates_in_file, 1);
        assert_eq!(summary.invalid, 3);
        assert_eq!(summary.unsupported.get("file"), Some(&1));
        assert_eq!(summary.unsupported.get("javascript"), Some(&1));
        assert_eq!(bookmarks.len(), 3);
        assert_eq!(bookmarks[0].url, "https://example.com/first");
        assert_eq!(bookmarks[0].title, "First");
        assert!(bookmarks[0].title_is_custom);
        assert_eq!(bookmarks[0].tags, vec!["home-stuff", "nested"]);
        assert_eq!(bookmarks[0].kind, Kind::Link);
        assert!(!bookmarks[1].title.is_empty());
        assert!(!bookmarks[1].title_is_custom);
        assert!(bookmarks[1].tags.is_empty());
        assert_eq!(bookmarks[2].tags.len(), 8);
        assert_eq!(bookmarks[2].tags[0], "one");
        assert_eq!(bookmarks[2].tags[7], "eight");

        assert!(bookmarks[0].position > existing.position);
        assert!(bookmarks[1].position > bookmarks[0].position);
        assert!(bookmarks[2].position > bookmarks[1].position);
        assert_eq!(library.bookmarks.len(), 1);
        assert_eq!(library.bookmarks[0].id, existing.id);
    }

    #[test]
    fn netscape_import_of_empty_entries_stays_empty() {
        let library = Library::new();
        let (bookmarks, summary) = library.plan_netscape_import(&[], 0);
        assert!(bookmarks.is_empty());
        assert_eq!(summary, ImportSummary::default());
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
    fn poisoned_x_page_fallbacks_are_retried_but_real_tweets_are_complete() {
        let mut library = Library::new();
        let poisoned = library
            .add_url("https://x.com/jakada_ani/status/2137280167672504497")
            .unwrap();
        assert_eq!(poisoned.description, TWEET_FALLBACK_DESCRIPTION);
        assert!(poisoned.needs_preview());

        library.apply_preview(
            poisoned.id,
            PreviewData {
                title: Some(String::from("X")),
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
        let stored = library.find(poisoned.id).unwrap();
        assert_eq!(stored.enrich_status, Some(EnrichStatus::Done));
        assert!(stored.needs_preview());

        library.apply_preview(
            poisoned.id,
            PreviewData {
                title: Some(String::from("Post by Jakada")),
                description: Some(String::from("A new animation.")),
                site: Some(String::from("X / Twitter")),
                author: Some(String::from("Jakada")),
                handle: Some(String::from("jakada_ani")),
                image_url: Some(String::from(
                    "https://pbs.twimg.com/amplify_video_thumb/1/img/poster.jpg",
                )),
                published_at: None,
                meta: None,
                stats: Some(String::from("5.9K likes · 570 reposts · 12 replies")),
            },
        );
        assert!(!library.find(poisoned.id).unwrap().needs_preview());

        let text_only = library.add_url("https://x.com/jack/status/20").unwrap();
        library.apply_preview(
            text_only.id,
            PreviewData {
                title: Some(String::from("Post by jack")),
                description: Some(String::from("just setting up my twttr")),
                site: Some(String::from("X / Twitter")),
                author: Some(String::from("jack")),
                handle: Some(String::from("jack")),
                image_url: None,
                published_at: None,
                meta: None,
                stats: None,
            },
        );
        assert!(!library.find(text_only.id).unwrap().needs_preview());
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
        assert!(!library.set_position(id, Pos::new_after(&Pos::default())));
        assert!(!library.set_position_between(id, None, None));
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

    #[test]
    fn new_bookmarks_place_on_top_and_custom_sort_breaks_ties_by_id() {
        use crate::query::{Sort, View, select};

        let mut library = Library::new();
        let first = library.add_url("https://example.com/first").unwrap();
        let second = library.add_url("https://example.com/second").unwrap();
        assert_eq!(first.position, Pos::default());
        assert!(second.position < first.position);

        let visible = select(&library.bookmarks, &View::All, "", Sort::Custom);
        assert_eq!(visible[0].id, second.id);
        assert_eq!(visible[1].id, first.id);

        let mut high_id = first.clone();
        high_id.id = Uuid::from_u128(2);
        high_id.position = Pos::default();
        let mut low_id = second.clone();
        low_id.id = Uuid::from_u128(1);
        low_id.position = Pos::default();
        let tied = [high_id, low_id];
        let ordered = select(&tied, &View::All, "", Sort::Custom);
        assert_eq!(ordered[0].id, Uuid::from_u128(1));
        assert_eq!(ordered[1].id, Uuid::from_u128(2));
    }

    #[test]
    fn moving_position_uses_its_own_timestamp_and_preserves_content_timestamp() {
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        let id = bookmark.id;
        {
            let stored = library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .unwrap();
            stored.updated_at = String::from("2026-01-01T00:00:00.000Z");
            stored.position_updated_at = String::from("2026-01-02T00:00:00.000Z");
        }
        let moved = Pos::new_after(&bookmark.position);
        assert!(library.set_position(id, moved.clone()));
        let stored = library.find(id).unwrap();
        assert_eq!(stored.position, moved);
        assert_eq!(stored.updated_at, "2026-01-01T00:00:00.000Z");
        assert!(
            parse_timestamp(&stored.position_updated_at).unwrap()
                > parse_timestamp("2026-01-02T00:00:00.000Z").unwrap()
        );

        let position_timestamp = stored.position_updated_at.clone();
        assert!(library.set_title(id, "New title"));
        let stored = library.find(id).unwrap();
        assert_ne!(stored.updated_at, "2026-01-01T00:00:00.000Z");
        assert_eq!(stored.position_updated_at, position_timestamp);

        {
            let stored = library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .unwrap();
            stored.updated_at = String::from("2026-01-03T00:00:00.000Z");
        }
        assert!(library.set_tags(id, vec![String::from("tag")]));
        let stored = library.find(id).unwrap();
        assert_ne!(stored.updated_at, "2026-01-03T00:00:00.000Z");
        assert_eq!(stored.position_updated_at, position_timestamp);

        let after_tags = stored.updated_at.clone();
        assert!(library.set_tags(id, vec![String::from("tag")]));
        assert_eq!(library.find(id).unwrap().updated_at, after_tags);
        assert_eq!(
            library.find(id).unwrap().position_updated_at,
            position_timestamp
        );

        {
            let stored = library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .unwrap();
            stored.updated_at = String::from("2026-01-04T00:00:00.000Z");
        }
        assert!(library.set_favorite(id, true));
        assert_ne!(
            library.find(id).unwrap().updated_at,
            "2026-01-04T00:00:00.000Z"
        );
        assert_eq!(
            library.find(id).unwrap().position_updated_at,
            position_timestamp
        );
        let after_favorite = library.find(id).unwrap().updated_at.clone();
        assert!(library.set_favorite(id, true));
        assert_eq!(library.find(id).unwrap().updated_at, after_favorite);
        assert_eq!(
            library.find(id).unwrap().position_updated_at,
            position_timestamp
        );
    }

    #[test]
    fn placing_between_equal_keys_reassigns_a_conflicting_key_first() {
        let mut library = Library::new();
        let above = library.add_url("https://example.com/above").unwrap();
        let below = library.add_url("https://example.com/below").unwrap();
        let target = library.add_url("https://example.com/target").unwrap();
        for id in [above.id, below.id] {
            let bookmark = library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .unwrap();
            bookmark.position = Pos::default();
            bookmark.updated_at = String::from("2026-01-01T00:00:00.000Z");
            bookmark.position_updated_at = String::from("2026-01-01T00:00:00.000Z");
        }
        let target_updated_at = library.find(target.id).unwrap().updated_at.clone();

        assert!(library.set_position_between(target.id, Some(above.id), Some(below.id)));
        let stored_above = library.find(above.id).unwrap();
        let stored_below = library.find(below.id).unwrap();
        let stored_target = library.find(target.id).unwrap();
        assert!(stored_above.position < stored_target.position);
        assert!(stored_target.position < stored_below.position);
        assert_ne!(stored_below.position, Pos::default());
        assert_ne!(stored_below.position_updated_at, "2026-01-01T00:00:00.000Z");
        assert_eq!(stored_below.updated_at, "2026-01-01T00:00:00.000Z");
        assert_eq!(stored_target.updated_at, target_updated_at);
    }

    #[test]
    fn repairing_duplicate_positions_keeps_custom_order_and_makes_keys_strict() {
        let mut library = Library::new();
        let mut ids = Vec::new();
        for index in 0..3 {
            let bookmark = library
                .add_url(&format!("https://example.com/{index}"))
                .unwrap();
            ids.push(bookmark.id);
        }
        for bookmark in &mut library.bookmarks {
            bookmark.position = Pos::default();
        }
        let expected: Vec<Uuid> = select(&library.bookmarks, &View::All, "", Sort::Custom)
            .into_iter()
            .map(|bookmark| bookmark.id)
            .collect();

        let changed = library.repair_positions();
        assert!(!changed.is_empty());
        assert!(library.bookmarks.len() == 3);
        let mut ordered = library.bookmarks.clone();
        ordered.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.id.cmp(&right.id))
        });
        assert!(
            ordered
                .windows(2)
                .all(|window| window[0].position < window[1].position)
        );
        let actual: Vec<Uuid> = select(&library.bookmarks, &View::All, "", Sort::Custom)
            .into_iter()
            .map(|bookmark| bookmark.id)
            .collect();
        assert_eq!(actual, expected);
        assert!(library.repair_positions().is_empty());
    }

    #[test]
    fn repairing_positions_does_not_rewrite_read_only_duplicate_anchors() {
        let mut library = Library::new();
        let first = library.add_url("https://example.com/first").unwrap();
        let second = library.add_url("https://example.com/second").unwrap();
        for bookmark in &mut library.bookmarks {
            bookmark.position = Pos::default();
            bookmark.schema_version = CURRENT_SCHEMA_VERSION + 1;
        }
        let before: Vec<Pos> = library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.position.clone())
            .collect();
        let changed = library.repair_positions();
        assert!(changed.is_empty());
        let after: Vec<Pos> = library
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.position.clone())
            .collect();
        assert_eq!(before, after);
        assert!(library.find(first.id).is_some());
        assert!(library.find(second.id).is_some());
    }

    #[test]
    fn conflict_merge_combines_content_and_position_winners_independently() {
        let mut library = Library::new();
        let base = library.add_url("https://example.com/notes").unwrap();
        let newer_position = Pos::from_string("7f80").unwrap();
        let older_position = Pos::from_string("8180").unwrap();

        let mut left = base.clone();
        left.title = String::from("Left content");
        left.tags = vec![String::from("zulu")];
        left.updated_at = String::from("2026-03-01T00:00:00.000Z");
        left.position = older_position.clone();
        left.position_updated_at = String::from("2026-01-01T00:00:00.000Z");

        let mut right = base.clone();
        right.title = String::from("Right content");
        right.tags = vec![String::from("alpha")];
        right.updated_at = String::from("2026-02-01T00:00:00.000Z");
        right.position = newer_position.clone();
        right.position_updated_at = String::from("2026-04-01T00:00:00.000Z");

        let merged = merge_conflict(&left, &right);
        assert_eq!(merged.title, "Left content");
        assert_eq!(merged.updated_at, "2026-03-01T00:00:00.000Z");
        assert_eq!(merged.position, newer_position);
        assert_eq!(merged.position_updated_at, "2026-04-01T00:00:00.000Z");
        assert_eq!(merged.tags, vec!["alpha", "zulu"]);
        assert_eq!(merge_conflict(&right, &left), merged);

        let mut third = base;
        third.title = String::from("Third content");
        third.updated_at = String::from("2026-02-15T00:00:00.000Z");
        third.position = Pos::from_string("8080").unwrap();
        third.position_updated_at = String::from("2026-02-01T00:00:00.000Z");
        assert_eq!(
            merge_conflict(&merge_conflict(&left, &right), &third),
            merge_conflict(&left, &merge_conflict(&right, &third))
        );
    }

    #[test]
    fn notes_are_plain_text_timestamped_and_protected_when_read_only() {
        let mut library = Library::new();
        let bookmark = library.add_url("https://example.com/notes").unwrap();
        assert_eq!(bookmark.notes, "");
        {
            let stored = library
                .bookmarks
                .iter_mut()
                .find(|candidate| candidate.id == bookmark.id)
                .unwrap();
            stored.updated_at = String::from("2000-01-01T00:00:00.000Z");
        }

        let changed = "Line one\nLine two with details";
        assert!(library.set_notes(bookmark.id, changed));
        let stored = library.find(bookmark.id).unwrap();
        assert_eq!(stored.notes, changed);
        let updated_at = stored.updated_at.clone();
        assert_ne!(updated_at, "2000-01-01T00:00:00.000Z");

        assert!(library.set_notes(bookmark.id, changed));
        assert_eq!(library.find(bookmark.id).unwrap().updated_at, updated_at);

        library
            .bookmarks
            .iter_mut()
            .find(|candidate| candidate.id == bookmark.id)
            .unwrap()
            .schema_version = CURRENT_SCHEMA_VERSION + 1;
        assert!(!library.set_notes(bookmark.id, "Should not change"));
        assert_eq!(library.find(bookmark.id).unwrap().notes, changed);
        assert_eq!(library.find(bookmark.id).unwrap().updated_at, updated_at);
    }

    #[test]
    fn conflict_merge_takes_notes_from_the_newer_content_winner() {
        let mut library = Library::new();
        let base = library.add_url("https://example.com/notes").unwrap();
        let mut older = base.clone();
        older.notes = String::from("Older note");
        older.updated_at = String::from("2026-01-01T00:00:00.000Z");
        let mut newer = base.clone();
        newer.notes = String::from("Newer note\nSecond line");
        newer.updated_at = String::from("2026-02-01T00:00:00.000Z");

        let merged = merge_conflict(&older, &newer);
        assert_eq!(merged.notes, "Newer note\nSecond line");
        assert_eq!(merge_conflict(&newer, &older), merged);

        let mut tied_left = base.clone();
        tied_left.notes = String::from("Left note");
        tied_left.updated_at = String::from("2026-03-01T00:00:00.000Z");
        let mut tied_right = base;
        tied_right.notes = String::from("Right note");
        tied_right.updated_at = String::from("2026-03-01T00:00:00.000Z");
        let a = merge_conflict(&tied_left, &tied_right);
        let b = merge_conflict(&tied_right, &tied_left);
        assert_eq!(a, b);
        assert!(a.notes == "Left note" || a.notes == "Right note");
    }
}
