//! The bookmark model shared by the library, classifier, and interface.

use std::collections::BTreeMap;

use fractional_index::FractionalIndex as Pos;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Item schema version written by this build.
pub const CURRENT_SCHEMA_VERSION: u32 = 3;

/// Placeholder description saved for X posts until a tweet preview fills it in.
pub const TWEET_FALLBACK_DESCRIPTION: &str = "Open on X to view this post.";

/// Whether a tag marks a bookmark as age-restricted (`+18` or `18+`).
pub fn is_restricted_tag(tag: &str) -> bool {
    tag.eq_ignore_ascii_case("+18") || tag.eq_ignore_ascii_case("18+")
}

fn default_schema_version() -> u32 {
    // Files written before schema versioning was introduced are version 1.
    1
}

fn default_position() -> Pos {
    Pos::default()
}

/// Outcome of the most recent background metadata fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnrichStatus {
    /// Metadata was fetched successfully (or the source needs no fetch).
    Done,
    /// The fetch failed and should be retried on a later launch.
    Failed,
}

/// The shape a saved link takes when it is unpacked in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A post on X / Twitter, rendered as an embed.
    Tweet,
    /// A direct image, rendered as a photo tile.
    Image,
    /// A manga, comic, or webtoon link.
    Manga,
    /// A video link.
    Video,
    /// A long-form article or essay.
    Article,
    /// Everything else: a plain saved link.
    Link,
}

impl Kind {
    /// Every kind in the order used by filters and the sidebar.
    pub const ALL: [Kind; 6] = [
        Kind::Tweet,
        Kind::Image,
        Kind::Manga,
        Kind::Video,
        Kind::Article,
        Kind::Link,
    ];

    /// A short label for a badge.
    pub const fn label(self) -> &'static str {
        match self {
            Kind::Tweet => "Tweet",
            Kind::Image => "Image",
            Kind::Manga => "Manga",
            Kind::Video => "Video",
            Kind::Article => "Article",
            Kind::Link => "Link",
        }
    }

    /// A plural label for navigation.
    pub const fn plural(self) -> &'static str {
        match self {
            Kind::Tweet => "Tweets",
            Kind::Image => "Images",
            Kind::Manga => "Manga",
            Kind::Video => "Videos",
            Kind::Article => "Articles",
            Kind::Link => "Links",
        }
    }

    /// A compact monogram used in badges where icons would go.
    pub const fn monogram(self) -> &'static str {
        match self {
            Kind::Tweet => "X",
            Kind::Image => "IMG",
            Kind::Manga => "M",
            Kind::Video => "▶",
            Kind::Article => "A",
            Kind::Link => "↗",
        }
    }

    /// A stable identifier for URLs and persisted filters.
    pub const fn slug(self) -> &'static str {
        match self {
            Kind::Tweet => "tweet",
            Kind::Image => "image",
            Kind::Manga => "manga",
            Kind::Video => "video",
            Kind::Article => "article",
            Kind::Link => "link",
        }
    }
}

/// One saved bookmark plus the metadata its card needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    /// On-disk schema version. Missing versions default to 1.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Stable local identifier.
    pub id: Uuid,
    /// The canonical link, or the library-relative media path for a local image.
    pub url: String,
    /// How the bookmark should be presented.
    pub kind: Kind,
    /// Card headline.
    pub title: String,
    /// Tweet body, article summary, or a short fallback line.
    pub description: String,
    /// Optional plain-text notes, including line breaks. Older files default to empty.
    #[serde(default)]
    pub notes: String,
    /// Human-readable source, such as "WEBTOON" or "GitHub".
    pub site: String,
    /// Author or creator, when the source exposes one.
    #[serde(default)]
    pub author: Option<String>,
    /// Social handle, without the leading `@`.
    #[serde(default)]
    pub handle: Option<String>,
    /// Remote preview image, loaded lazily by the interface.
    #[serde(default)]
    pub image_url: Option<String>,
    /// Library-relative media path for photos added from disk.
    #[serde(default)]
    pub local_image: Option<String>,
    /// Content-addressed cache filename for the remote preview, when cached.
    #[serde(default)]
    pub preview_hash: Option<String>,
    /// Lower-case, de-duplicated tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Starred for later.
    #[serde(default)]
    pub favorite: bool,
    /// Manual ordering key. Smaller keys sort first.
    #[serde(default = "default_position", with = "fractional_index::stringify")]
    pub position: Pos,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
    /// RFC 3339 last-modified timestamp for non-position fields.
    #[serde(default)]
    pub updated_at: String,
    /// RFC 3339 last-modified timestamp for the manual position only.
    #[serde(default)]
    pub position_updated_at: String,
    /// RFC 3339 publication timestamp, when known.
    #[serde(default)]
    pub published_at: Option<String>,
    /// Extra short detail, such as a chapter or genre line.
    #[serde(default)]
    pub meta: Option<String>,
    /// Compact engagement or reading-time summary.
    #[serde(default)]
    pub stats: Option<String>,
    /// Whether a metadata fetch has succeeded for this bookmark.
    ///
    /// Legacy files only have this boolean: `true` means complete, `false`
    /// means fetch. New files also record [`Bookmark::enrich_status`].
    #[serde(default)]
    pub enriched: bool,
    /// Outcome of the most recent fetch, used to retry failures. Older files
    /// have no status and keep their `enriched` behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrich_status: Option<EnrichStatus>,
    /// Whether the user supplied a custom title that previews must not overwrite.
    #[serde(default)]
    pub title_is_custom: bool,
    /// Whether this bookmark was planted as part of the starter shelf.
    #[serde(default)]
    pub starter: bool,
    /// Unknown top-level JSON fields, preserved for newer app versions.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Bookmark {
    /// Whether this item was written by a newer schema than this build understands.
    pub fn is_read_only(&self) -> bool {
        self.schema_version > CURRENT_SCHEMA_VERSION
    }

    /// Whether preview completion is recorded (success, including legacy files).
    pub fn preview_is_complete(&self) -> bool {
        matches!(self.enrich_status, Some(EnrichStatus::Done))
            || (self.enrich_status.is_none() && self.enriched)
    }

    /// Whether this bookmark should queue a background metadata fetch.
    pub fn needs_preview(&self) -> bool {
        !self.is_read_only()
            && self.kind != Kind::Image
            && (!self.preview_is_complete() || self.has_poisoned_x_fallback())
    }

    /// An older empty X page-shell preview could mark a tweet done without
    /// filling in either the post text or an image. Retry those once.
    fn has_poisoned_x_fallback(&self) -> bool {
        self.kind == Kind::Tweet
            && self.image_url.is_none()
            && self.description == TWEET_FALLBACK_DESCRIPTION
    }
}

/// Metadata learned asynchronously about a bookmark.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreviewData {
    /// Page or post headline.
    pub title: Option<String>,
    /// Post text or page description.
    pub description: Option<String>,
    /// Source name, if the preview page exposes one.
    pub site: Option<String>,
    /// Author's display name.
    pub author: Option<String>,
    /// Author's handle, without `@`.
    pub handle: Option<String>,
    /// Preview image URL.
    pub image_url: Option<String>,
    /// Publication date as RFC 3339.
    pub published_at: Option<String>,
    /// Extra short detail, such as chapter or reading time.
    pub meta: Option<String>,
    /// Compact engagement summary.
    pub stats: Option<String>,
}

impl PreviewData {
    /// True when no field carries information.
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.site.is_none()
            && self.author.is_none()
            && self.handle.is_none()
            && self.image_url.is_none()
            && self.published_at.is_none()
            && self.meta.is_none()
            && self.stats.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_default_to_empty_and_round_trip_with_unknown_fields() {
        let id = Uuid::new_v4();
        let raw = serde_json::json!({
            "schema_version": 2,
            "id": id,
            "url": "https://example.com/note",
            "kind": "link",
            "title": "Legacy",
            "description": "Older record",
            "site": "Example",
            "created_at": "2026-01-01T00:00:00.000Z",
            "future_field": {"nested": [1, 2, 3]}
        });
        let mut bookmark: Bookmark = serde_json::from_value(raw).unwrap();
        assert_eq!(bookmark.notes, "");
        assert_eq!(bookmark.schema_version, 2);
        assert!(!bookmark.is_read_only());
        assert_eq!(
            bookmark.extra.get("future_field"),
            Some(&serde_json::json!({"nested": [1, 2, 3]}))
        );

        bookmark.notes = String::from("First line\nSecond line");
        bookmark.schema_version = CURRENT_SCHEMA_VERSION;
        let saved = serde_json::to_value(&bookmark).unwrap();
        assert_eq!(saved["schema_version"], 3);
        assert_eq!(saved["notes"], "First line\nSecond line");
        assert_eq!(
            saved["future_field"],
            serde_json::json!({"nested": [1, 2, 3]})
        );

        let reloaded: Bookmark = serde_json::from_value(saved).unwrap();
        assert_eq!(reloaded.notes, "First line\nSecond line");
        assert_eq!(reloaded.extra, bookmark.extra);
    }
}
