//! Parse rich previews from X / Twitter JSON and ordinary HTML pages.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use scraper::{Html, Selector};
use serde_json::Value;
use url::Url;

use crate::bookmark::PreviewData;

/// Parse the JSON returned by the public FxTwitter status or thread endpoint.
pub fn parse_tweet_json(body: &str) -> Result<PreviewData, String> {
    let root: Value = serde_json::from_str(body)
        .map_err(|_| String::from("X returned an unreadable preview."))?;

    if let Some(code) = root.get("code").and_then(Value::as_u64)
        && code != 200
    {
        return Err(tweet_error_message(&root));
    }

    let tweet = match root.get("status") {
        Some(status) if status.get("type").and_then(Value::as_str) == Some("tombstone") => {
            return Err(tweet_error_message(&root));
        }
        Some(status) if status.is_object() => status,
        _ => root
            .get("tweet")
            .ok_or_else(|| tweet_error_message(&root))?,
    };
    let author = tweet.get("author");

    let author_name = author
        .and_then(|author| author.get("name"))
        .and_then(Value::as_str)
        .map(clean_text)
        .filter(|name| !name.is_empty());
    let handle = author
        .and_then(|author| author.get("screen_name"))
        .and_then(Value::as_str)
        .map(|handle| handle.trim_start_matches('@').to_string())
        .filter(|handle| !handle.is_empty());
    let text = tweet
        .get("text")
        .and_then(Value::as_str)
        .map(clean_text)
        .filter(|text| !text.is_empty());

    let title = author_name
        .clone()
        .map(|name| format!("Post by {name}"))
        .or_else(|| handle.as_ref().map(|handle| format!("Post by @{handle}")))
        .or_else(|| Some(String::from("Post on X")));

    let published_at = tweet
        .get("created_timestamp")
        .and_then(Value::as_i64)
        .and_then(|timestamp| DateTime::<Utc>::from_timestamp(timestamp, 0))
        .map(|date| date.to_rfc3339_opts(SecondsFormat::Secs, true));

    let preview = PreviewData {
        title,
        description: text,
        site: Some(String::from("X / Twitter")),
        author: author_name,
        handle,
        image_url: tweet_media_image(tweet),
        published_at,
        meta: None,
        stats: tweet_stats(tweet),
    };

    Ok(preview)
}

fn tweet_error_message(root: &Value) -> String {
    root.get("message")
        .and_then(Value::as_str)
        .or_else(|| root.pointer("/status/message").and_then(Value::as_str))
        .or_else(|| root.pointer("/status/reason").and_then(Value::as_str))
        .filter(|message| !message.trim().is_empty())
        .unwrap_or("That post is unavailable.")
        .to_string()
}

fn tweet_media_image(tweet: &Value) -> Option<String> {
    tweet
        .get("media")
        .and_then(media_image)
        .or_else(|| {
            tweet.get("quote").and_then(|quote| {
                quote.get("media").and_then(media_image).or_else(|| {
                    quote
                        .pointer("/card/image/url")
                        .and_then(Value::as_str)
                        .and_then(image_url_candidate)
                })
            })
        })
        .or_else(|| {
            tweet
                .pointer("/card/image/url")
                .and_then(Value::as_str)
                .and_then(image_url_candidate)
        })
}

fn media_image(media: &Value) -> Option<String> {
    if let Some(items) = media.get("all").and_then(Value::as_array)
        && let Some(candidate) = items.iter().find_map(media_item_image)
    {
        return Some(candidate);
    }

    if let Some(candidate) = media.get("external").and_then(media_item_image) {
        return Some(candidate);
    }

    if let Some(broadcast) = media.get("broadcast")
        && let Some(thumbnail) = broadcast.get("thumbnail")
    {
        for key in ["x_large", "large", "medium", "small", "original"] {
            if let Some(candidate) = thumbnail
                .get(key)
                .and_then(|size| size.get("url"))
                .and_then(Value::as_str)
                .and_then(image_url_candidate)
            {
                return Some(candidate);
            }
        }
    }

    if let Some(candidate) = media.get("mosaic").and_then(media_item_image) {
        return Some(candidate);
    }

    for key in ["videos", "photos"] {
        if let Some(items) = media.get(key).and_then(Value::as_array)
            && let Some(candidate) = items.iter().find_map(media_item_image)
        {
            return Some(candidate);
        }
    }

    None
}

fn media_item_image(item: &Value) -> Option<String> {
    let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
    let candidate = match kind {
        "video" | "gif" | "animated_gif" => item.get("thumbnail_url").and_then(Value::as_str),
        "photo" => item
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| mosaic_jpeg(item)),
        "mosaic_photo" => mosaic_jpeg(item).or_else(|| item.get("url").and_then(Value::as_str)),
        _ => None,
    }?;
    image_url_candidate(candidate)
}

fn mosaic_jpeg(item: &Value) -> Option<&str> {
    item.pointer("/formats/jpeg").and_then(Value::as_str)
}

fn image_url_candidate(candidate: &str) -> Option<String> {
    let candidate = candidate.trim();
    let url = Url::parse(candidate).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if url
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("video.twimg.com"))
    {
        return None;
    }
    let path = url.path().to_ascii_lowercase();
    if [".mp4", ".m3u8", ".webm", ".mov", ".m4v"]
        .iter()
        .any(|extension| path.ends_with(extension))
    {
        return None;
    }
    Some(candidate.to_string())
}

fn tweet_stats(tweet: &Value) -> Option<String> {
    let likes = tweet.get("likes").and_then(Value::as_u64).unwrap_or(0);
    let reposts = tweet
        .get("reposts")
        .and_then(Value::as_u64)
        .or_else(|| tweet.get("retweets").and_then(Value::as_u64))
        .unwrap_or(0);
    let replies = tweet.get("replies").and_then(Value::as_u64).unwrap_or(0);

    let mut parts = Vec::new();
    if likes > 0 {
        parts.push(format!(
            "{} {}",
            compact_count(likes),
            if likes == 1 { "like" } else { "likes" }
        ));
    }
    if reposts > 0 {
        parts.push(format!(
            "{} {}",
            compact_count(reposts),
            if reposts == 1 { "repost" } else { "reposts" }
        ));
    }
    if replies > 0 {
        parts.push(format!(
            "{} {}",
            compact_count(replies),
            if replies == 1 { "reply" } else { "replies" }
        ));
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

fn compact_count(value: u64) -> String {
    if value >= 1_000_000 {
        let formatted = format!("{:.1}", value as f64 / 1_000_000.0);
        format!("{}M", formatted.trim_end_matches('0').trim_end_matches('.'))
    } else if value >= 1_000 {
        let formatted = format!("{:.1}", value as f64 / 1_000.0);
        format!("{}K", formatted.trim_end_matches('0').trim_end_matches('.'))
    } else {
        value.to_string()
    }
}

/// Extract Open Graph, Twitter Card, and `<title>` metadata from an HTML page.
pub fn parse_page_preview(body: &str, base_url: &str) -> PreviewData {
    let head = slice_head(body, RAW_PREVIEW_HTML_LIMIT);
    let document = Html::parse_document(head);
    let metas = meta_tags(&document);

    let title = first_meta(&metas, &["og:title", "twitter:title"])
        .or_else(|| title_tag(&document))
        .map(|text| clean_text(&text))
        .filter(|text| !text.is_empty())
        .map(|text| truncate_chars(&text, 140));

    let description = first_meta(
        &metas,
        &["og:description", "twitter:description", "description"],
    )
    .map(|text| clean_text(&text))
    .filter(|text| !text.is_empty())
    .map(|text| truncate_chars(&text, 260));

    let site = first_meta(&metas, &["og:site_name", "application-name"])
        .map(|text| clean_text(&text))
        .filter(|text| !text.is_empty())
        .map(|text| truncate_chars(&text, 48));

    let image_url = first_meta(
        &metas,
        &[
            "og:image",
            "og:image:secure_url",
            "og:image:url",
            "twitter:image",
            "twitter:image:src",
        ],
    )
    .and_then(|raw| resolve_url(base_url, &raw));

    let author = first_meta(&metas, &["author", "article:author", "og:article:author"])
        .map(|text| clean_text(&text))
        .filter(|text| !text.is_empty())
        .map(|text| truncate_chars(&text, 100));

    let published_at = first_meta(
        &metas,
        &[
            "article:published_time",
            "og:published_time",
            "date",
            "datepublished",
        ],
    )
    .and_then(|text| parse_published_at(&text));

    PreviewData {
        title,
        description,
        site,
        author,
        handle: None,
        image_url,
        published_at,
        meta: None,
        stats: None,
    }
}

fn parse_published_at(raw: &str) -> Option<String> {
    let text = clean_text(raw);
    if text.is_empty() {
        return None;
    }

    if let Ok(value) = DateTime::parse_from_rfc3339(&text) {
        return Some(format_timestamp(value.with_timezone(&Utc)));
    }
    if let Ok(value) = DateTime::parse_from_rfc2822(&text) {
        return Some(format_timestamp(value.with_timezone(&Utc)));
    }

    const DATETIME_FORMATS: &[&str] = &[
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
    ];
    for format in DATETIME_FORMATS {
        if let Ok(value) = NaiveDateTime::parse_from_str(&text, format) {
            return Some(format_timestamp(value.and_utc()));
        }
    }

    const DATE_FORMATS: &[&str] = &["%Y-%m-%d", "%Y/%m/%d"];
    for format in DATE_FORMATS {
        if let Ok(value) = NaiveDate::parse_from_str(&text, format)
            && let Some(value) = value.and_hms_opt(0, 0, 0)
        {
            return Some(format_timestamp(value.and_utc()));
        }
    }

    None
}

fn format_timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Maximum number of leading HTML bytes scanned for preview metadata.
const RAW_PREVIEW_HTML_LIMIT: usize = 2_000_000;

fn meta_tags(document: &Html) -> HashMap<String, String> {
    let selector = Selector::parse("meta").expect("invariant: meta selector is valid");
    let mut map = HashMap::new();

    for element in document.select(&selector) {
        let key = element
            .attr("property")
            .or_else(|| element.attr("name"))
            .or_else(|| element.attr("itemprop"));
        let content = element.attr("content");
        if let (Some(key), Some(content)) = (key, content) {
            let key = key.trim().to_ascii_lowercase();
            if !key.is_empty() {
                map.entry(key).or_insert_with(|| content.to_string());
            }
        }
    }

    map
}

fn title_tag(document: &Html) -> Option<String> {
    let selector = Selector::parse("title").expect("invariant: title selector is valid");
    document
        .select(&selector)
        .next()
        .map(|element| element.text().collect())
}

fn first_meta(map: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| map.get(*key).cloned())
}

fn resolve_url(base_url: &str, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let base = Url::parse(base_url).ok()?;
    let resolved = base.join(raw).ok()?;
    if matches!(resolved.scheme(), "http" | "https") {
        Some(resolved.to_string())
    } else {
        None
    }
}

fn clean_text(text: &str) -> String {
    let decoded = decode_entities(text);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn slice_head(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }

    let mut output = String::new();
    for word in text.split_whitespace() {
        let candidate_len =
            output.chars().count() + usize::from(!output.is_empty()) + word.chars().count();
        if candidate_len + 1 > limit {
            break;
        }
        if !output.is_empty() {
            output.push(' ');
        }
        output.push_str(word);
    }

    if output.is_empty() {
        output = text.chars().take(limit.saturating_sub(1)).collect();
    }
    output.push('…');
    output
}

fn decode_entities(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let after_ampersand = &rest[start + 1..];
        let Some(end) = after_ampersand.find(';') else {
            output.push('&');
            rest = after_ampersand;
            continue;
        };
        if end > 12 {
            output.push('&');
            rest = after_ampersand;
            continue;
        }
        let entity = &after_ampersand[..end];
        if let Some(decoded) = decode_entity(entity) {
            output.push_str(&decoded);
            rest = &after_ampersand[end + 1..];
        } else {
            output.push('&');
            rest = after_ampersand;
        }
    }

    output.push_str(rest);
    output
}

fn decode_entity(entity: &str) -> Option<String> {
    let named = match entity {
        "amp" => Some("&"),
        "quot" => Some("\""),
        "apos" | "#39" => Some("'"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "nbsp" => Some(" "),
        "mdash" => Some("—"),
        "ndash" => Some("–"),
        "hellip" => Some("…"),
        "rsquo" | "#8217" => Some("’"),
        "lsquo" | "#8216" => Some("‘"),
        "rdquo" | "#8221" => Some("”"),
        "ldquo" | "#8220" => Some("“"),
        "copy" => Some("©"),
        _ => None,
    };
    if let Some(value) = named {
        return Some(value.to_string());
    }

    let encoded = entity.strip_prefix('#')?;
    let code = if let Some(hex) = encoded
        .strip_prefix('x')
        .or_else(|| encoded.strip_prefix('X'))
    {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        encoded.parse::<u32>().ok()?
    };
    char::from_u32(code).map(|character| character.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweet_json_becomes_an_embed_with_media_and_stats() {
        let json = r#"{
            "code": 200,
            "tweet": {
                "text": "A quiet studio morning &amp; a new sketch.",
                "author": {"name": "Mina", "screen_name": "minadraws"},
                "likes": 12400,
                "retweets": 1200,
                "replies": 48,
                "created_timestamp": 1700000000,
                "media": {"all": [{"type": "photo", "url": "https://pbs.twimg.com/media/example.jpg"}]}
            }
        }"#;

        let preview = parse_tweet_json(json).unwrap();
        assert_eq!(preview.title.as_deref(), Some("Post by Mina"));
        assert_eq!(
            preview.description.as_deref(),
            Some("A quiet studio morning & a new sketch.")
        );
        assert_eq!(preview.handle.as_deref(), Some("minadraws"));
        assert_eq!(
            preview.image_url.as_deref(),
            Some("https://pbs.twimg.com/media/example.jpg")
        );
        assert_eq!(
            preview.stats.as_deref(),
            Some("12.4K likes · 1.2K reposts · 48 replies")
        );
        assert!(preview.published_at.is_some());
    }

    #[test]
    fn tweet_v2_thread_payload_uses_video_thumbnail_and_reposts() {
        let json = serde_json::json!({
            "code": 200,
            "status": {
                "type": "status",
                "text": "A new animation.",
                "author": {"name": "Jakada", "screen_name": "jakada_ani"},
                "likes": 5939,
                "reposts": 570,
                "replies": 12,
                "created_timestamp": 1798402275,
                "media": {
                    "all": [{
                        "type": "video",
                        "url": "https://video.twimg.com/amplify_video/1/vid/avc1/3840x2160/clip.mp4?tag=29",
                        "thumbnail_url": "https://pbs.twimg.com/amplify_video_thumb/1/img/poster.jpg"
                    }]
                }
            },
            "thread": []
        })
        .to_string();

        let preview = parse_tweet_json(&json).unwrap();
        assert_eq!(preview.title.as_deref(), Some("Post by Jakada"));
        assert_eq!(preview.description.as_deref(), Some("A new animation."));
        assert_eq!(preview.handle.as_deref(), Some("jakada_ani"));
        assert_eq!(
            preview.image_url.as_deref(),
            Some("https://pbs.twimg.com/amplify_video_thumb/1/img/poster.jpg")
        );
        assert_eq!(
            preview.stats.as_deref(),
            Some("5.9K likes · 570 reposts · 12 replies")
        );
        assert!(preview.published_at.is_some());
    }

    #[test]
    fn tweet_video_fallbacks_never_use_video_container_urls() {
        let without_thumbnail = serde_json::json!({
            "code": 200,
            "status": {
                "type": "status",
                "media": {
                    "videos": [{
                        "type": "video",
                        "url": "https://video.twimg.com/amplify_video/1/vid/clip.mp4?tag=29"
                    }]
                }
            }
        })
        .to_string();
        assert_eq!(
            parse_tweet_json(&without_thumbnail).unwrap().image_url,
            None
        );

        let with_thumbnail = serde_json::json!({
            "code": 200,
            "status": {
                "type": "status",
                "media": {
                    "videos": [{
                        "type": "video",
                        "url": "https://video.twimg.com/amplify_video/1/vid/clip.mp4?tag=29",
                        "thumbnail_url": "https://pbs.twimg.com/amplify_video_thumb/1/img/poster.jpg"
                    }]
                }
            }
        })
        .to_string();
        assert_eq!(
            parse_tweet_json(&with_thumbnail)
                .unwrap()
                .image_url
                .as_deref(),
            Some("https://pbs.twimg.com/amplify_video_thumb/1/img/poster.jpg")
        );
    }

    #[test]
    fn tweet_media_fallbacks_cover_external_broadcast_mosaic_quote_and_card() {
        let image_for = |status: Value| {
            let body = serde_json::json!({"code": 200, "status": status}).to_string();
            parse_tweet_json(&body).unwrap().image_url
        };

        assert_eq!(
            image_for(serde_json::json!({
                "type": "status",
                "media": {
                    "external": {
                        "type": "video",
                        "url": "https://video.example.com/clip.mp4",
                        "thumbnail_url": "https://pbs.twimg.com/ext_tw_video_thumb/1.jpg"
                    }
                }
            }))
            .as_deref(),
            Some("https://pbs.twimg.com/ext_tw_video_thumb/1.jpg")
        );

        assert_eq!(
            image_for(serde_json::json!({
                "type": "status",
                "media": {
                    "broadcast": {
                        "thumbnail": {
                            "large": {"url": "https://pbs.twimg.com/broadcast/large.jpg"},
                            "original": {"url": "https://pbs.twimg.com/broadcast/original.jpg"}
                        }
                    }
                }
            }))
            .as_deref(),
            Some("https://pbs.twimg.com/broadcast/large.jpg")
        );

        assert_eq!(
            image_for(serde_json::json!({
                "type": "status",
                "media": {
                    "all": [{
                        "type": "mosaic_photo",
                        "formats": {
                            "jpeg": "https://pbs.twimg.com/media/mosaic.jpg",
                            "webp": "https://pbs.twimg.com/media/mosaic.webp"
                        }
                    }]
                }
            }))
            .as_deref(),
            Some("https://pbs.twimg.com/media/mosaic.jpg")
        );

        assert_eq!(
            image_for(serde_json::json!({
                "type": "status",
                "media": null,
                "quote": {
                    "media": {
                        "all": [{
                            "type": "video",
                            "url": "https://video.twimg.com/amplify_video/2/vid/clip.mp4",
                            "thumbnail_url": "https://pbs.twimg.com/amplify_video_thumb/2/img/poster.jpg"
                        }]
                    }
                }
            }))
            .as_deref(),
            Some("https://pbs.twimg.com/amplify_video_thumb/2/img/poster.jpg")
        );

        assert_eq!(
            image_for(serde_json::json!({
                "type": "status",
                "card": {
                    "image": {"url": "https://pbs.twimg.com/card_img/1.jpg"}
                }
            }))
            .as_deref(),
            Some("https://pbs.twimg.com/card_img/1.jpg")
        );
    }

    #[test]
    fn tweet_v2_tombstone_errors_use_status_message() {
        let json = serde_json::json!({
            "code": 404,
            "status": {
                "type": "tombstone",
                "reason": "unavailable",
                "message": "This post is unavailable"
            }
        })
        .to_string();
        assert_eq!(
            parse_tweet_json(&json).unwrap_err(),
            "This post is unavailable"
        );
    }

    #[test]
    fn html_previews_handle_shuffled_attributes_and_relative_images() {
        let html = r#"
            <html><head>
              <title>Fallback title</title>
              <meta content="A calm essay about tools." name="description">
              <meta content="/images/hero.png" property="og:image">
              <meta property="og:title" content="Tools that feel like home">
            </head></html>
        "#;

        let preview = parse_page_preview(html, "https://example.com/notes/tools");
        assert_eq!(preview.title.as_deref(), Some("Tools that feel like home"));
        assert_eq!(
            preview.description.as_deref(),
            Some("A calm essay about tools.")
        );
        assert_eq!(
            preview.image_url.as_deref(),
            Some("https://example.com/images/hero.png")
        );
    }

    #[test]
    fn text_entities_and_whitespace_are_cleaned() {
        let html = "<title>  One&nbsp;Piece &#8212; &quot;East Blue&quot;  </title>";
        let preview = parse_page_preview(html, "https://example.com/");
        assert_eq!(preview.title.as_deref(), Some("One Piece — \"East Blue\""));
    }

    #[test]
    fn metadata_deep_in_the_page_is_still_read() {
        let mut html = String::from("<html><head><title>Fallback</title>");
        html.push_str(&" ".repeat(900_000));
        html.push_str(
            r#"<meta property="og:title" content="Deep title"><meta property="og:image" content="https://example.com/deep.jpg"></head></html>"#,
        );

        let preview = parse_page_preview(&html, "https://example.com/watch");
        assert_eq!(preview.title.as_deref(), Some("Deep title"));
        assert_eq!(
            preview.image_url.as_deref(),
            Some("https://example.com/deep.jpg")
        );
    }

    #[test]
    fn html_meta_parsing_handles_angle_brackets_and_extracts_authors() {
        let html = r#"
            <html><head>
              <meta property="og:title" content="A > B &amp; C">
              <meta name="author" content="Ada Lovelace">
              <meta property="article:author" content="Grace Hopper">
              <meta property="og:image" content="https://example.com/cover.png">
            </head></html>
        "#;

        let preview = parse_page_preview(html, "https://example.com/posts/1");
        assert_eq!(preview.title.as_deref(), Some("A > B & C"));
        assert_eq!(preview.author.as_deref(), Some("Ada Lovelace"));
        assert_eq!(
            preview.image_url.as_deref(),
            Some("https://example.com/cover.png")
        );

        let fallback_author = parse_page_preview(
            r#"<meta property="article:author" content="Grace Hopper">"#,
            "https://example.com/posts/1",
        );
        assert_eq!(fallback_author.author.as_deref(), Some("Grace Hopper"));
    }

    #[test]
    fn og_image_after_the_first_two_megabytes_is_ignored() {
        let mut html = String::from(r#"<meta property="og:title" content="Head title">"#);
        html.push_str(&" ".repeat(2_000_000));
        html.push_str(r#"<meta property="og:image" content="https://example.com/late.png">"#);

        let preview = parse_page_preview(&html, "https://example.com/posts/1");
        assert_eq!(preview.title.as_deref(), Some("Head title"));
        assert_eq!(preview.image_url, None);
    }

    #[test]
    fn published_times_are_validated_and_normalized() {
        let html = r#"
            <html><head>
              <meta property="article:published_time" content="2024-05-06T07:08:09+02:00">
            </head></html>
        "#;
        let preview = parse_page_preview(html, "https://example.com/notes");
        assert_eq!(
            preview.published_at.as_deref(),
            Some("2024-05-06T05:08:09Z")
        );

        let date_only = parse_page_preview(
            r#"<meta property="date" content="2024-05-06">"#,
            "https://example.com/notes",
        );
        assert_eq!(
            date_only.published_at.as_deref(),
            Some("2024-05-06T00:00:00Z")
        );

        let rfc2822 = parse_page_preview(
            r#"<meta property="og:published_time" content="Mon, 06 May 2024 07:08:09 GMT">"#,
            "https://example.com/notes",
        );
        assert_eq!(
            rfc2822.published_at.as_deref(),
            Some("2024-05-06T07:08:09Z")
        );

        let invalid = parse_page_preview(
            r#"<meta property="article:published_time" content="last Tuesday afternoon">"#,
            "https://example.com/notes",
        );
        assert_eq!(invalid.published_at, None);
    }

    #[test]
    fn tweet_error_payloads_return_their_message() {
        assert_eq!(
            parse_tweet_json(r#"{"code":404,"message":"That post is unavailable."}"#).unwrap_err(),
            "That post is unavailable."
        );
        assert_eq!(
            parse_tweet_json(r#"{"code":401}"#).unwrap_err(),
            "That post is unavailable."
        );
    }

    #[test]
    fn decode_entities_handles_named_numeric_and_malformed_values() {
        assert_eq!(decode_entities("&amp;&lt;&gt;&quot;&apos;"), "&<>\"'");
        assert_eq!(decode_entities("&#8217;&#x2014;&#X1F600;"), "’—😀");
        assert_eq!(
            decode_entities("&unknown; &#xZZ; &;"),
            "&unknown; &#xZZ; &;"
        );
        assert_eq!(decode_entities("rock &amp roll"), "rock &amp roll");
        assert_eq!(decode_entities("a & b"), "a & b");
    }

    #[test]
    fn resolve_url_rejects_empty_invalid_and_non_http_values() {
        assert_eq!(resolve_url("https://example.com/posts/1", "  "), None);
        assert_eq!(
            resolve_url("https://example.com/posts/1", "javascript:alert(1)"),
            None
        );
        assert_eq!(
            resolve_url("https://example.com/", "ftp://example.com/image.png"),
            None
        );
        assert_eq!(resolve_url("not a base", "image.png"), None);
        assert_eq!(
            resolve_url("https://example.com/posts/1", "../image.png").as_deref(),
            Some("https://example.com/image.png")
        );
    }
}
