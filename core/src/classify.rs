//! Turn a pasted link into a typed bookmark with a useful fallback preview.

use std::sync::OnceLock;

use regex::Regex;
use thiserror::Error;
use url::Url;

use crate::bookmark::Kind;

/// Why a pasted link could not be saved.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum AddError {
    /// The input was blank.
    #[error("Paste a link first")]
    Empty,
    /// The input did not parse as a web URL.
    #[error("That doesn't look like a web link")]
    Invalid,
    /// Only web links can be saved as URL bookmarks.
    #[error("Only http and https links are supported")]
    UnsupportedScheme,
}

/// Everything classification can tell about a link before fetching anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLink {
    /// Canonical link (or the best canonical form we can derive).
    pub url: String,
    /// Detected presentation kind.
    pub kind: Kind,
    /// Headline shown until a richer preview arrives.
    pub title: String,
    /// Short fallback description.
    pub description: String,
    /// Human-readable source label.
    pub site: String,
    /// Author, when derivable from the URL alone.
    pub author: Option<String>,
    /// Social handle, when derivable from the URL alone.
    pub handle: Option<String>,
    /// Preview image, when derivable from the URL alone.
    pub image_url: Option<String>,
    /// Short detail such as a chapter number.
    pub meta: Option<String>,
}

/// Detect the kind of a pasted link and derive a fallback preview.
pub fn classify(input: &str) -> Result<ParsedLink, AddError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AddError::Empty);
    }

    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let mut url = Url::parse(&candidate).map_err(|_| AddError::Invalid)?;

    match url.scheme() {
        "http" | "https" => {}
        _ => return Err(AddError::UnsupportedScheme),
    }

    let host = url
        .host_str()
        .map(str::to_ascii_lowercase)
        .ok_or(AddError::Invalid)?;
    if host.is_empty() || (!host.contains('.') && host != "localhost") {
        return Err(AddError::Invalid);
    }

    url.set_fragment(None);

    if let Some((handle, status_id)) = parse_tweet_target(&url) {
        let canonical = match &handle {
            Some(handle) => format!("https://x.com/{handle}/status/{status_id}"),
            None => format!("https://x.com/i/status/{status_id}"),
        };
        let title = match &handle {
            Some(handle) => format!("Post by @{handle}"),
            None => String::from("Post on X"),
        };

        return Ok(ParsedLink {
            url: canonical,
            kind: Kind::Tweet,
            title,
            description: String::from("Open on X to view this post."),
            site: String::from("X / Twitter"),
            author: None,
            handle,
            image_url: None,
            meta: None,
        });
    }

    let site = site_label(&host);
    let path = url.path().to_string();

    if let Some(manga_site) = manga_site(&host, &path) {
        let (title, meta) = manga_title_and_meta(&url, host.as_str(), manga_site);
        return Ok(ParsedLink {
            url: url.to_string(),
            kind: Kind::Manga,
            title,
            description: format!("Manga link from {manga_site}."),
            site: manga_site.to_string(),
            author: None,
            handle: None,
            image_url: None,
            meta,
        });
    }

    if let Some(site) = video_site(&host) {
        let image_url = youtube_video_id(&url, &host)
            .map(|id| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
        return Ok(ParsedLink {
            url: url.to_string(),
            kind: Kind::Video,
            title: format!("Video on {site}"),
            description: format!("Video saved from {site}."),
            site: site.to_string(),
            author: None,
            handle: None,
            image_url,
            meta: None,
        });
    }

    if is_image_url(&url, &host) {
        let title = image_title_from_url(&url).unwrap_or_else(|| format!("Image from {site}"));
        return Ok(ParsedLink {
            url: url.to_string(),
            kind: Kind::Image,
            title,
            description: format!("Direct image from {site}."),
            site,
            author: None,
            handle: None,
            image_url: Some(url.to_string()),
            meta: None,
        });
    }

    if is_article(&url, &host) {
        let title = last_slug(&url)
            .and_then(humanize_slug)
            .unwrap_or_else(|| site.clone());
        return Ok(ParsedLink {
            url: url.to_string(),
            kind: Kind::Article,
            title,
            description: format!("Article from {site}."),
            site,
            author: None,
            handle: None,
            image_url: None,
            meta: None,
        });
    }

    Ok(ParsedLink {
        url: url.to_string(),
        kind: Kind::Link,
        title: site.clone(),
        description: format!("Saved link from {site}."),
        site,
        author: None,
        handle: None,
        image_url: None,
        meta: None,
    })
}

/// Extract the numeric status id from an X / Twitter post URL.
pub fn tweet_status_id(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    parse_tweet_target(&url).map(|(_, id)| id)
}

/// Strip a leading `www.` and lower-case a host.
pub fn bare_host(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

/// A friendly source name for a host.
pub fn site_label(host: &str) -> String {
    let bare = bare_host(host);
    let known = match bare {
        "github.com" => Some("GitHub"),
        "x.com" | "twitter.com" | "mobile.x.com" | "mobile.twitter.com" => Some("X / Twitter"),
        "youtube.com" | "m.youtube.com" | "youtu.be" => Some("YouTube"),
        "vimeo.com" => Some("Vimeo"),
        "twitch.tv" => Some("Twitch"),
        "tiktok.com" => Some("TikTok"),
        "reddit.com" | "old.reddit.com" => Some("Reddit"),
        "unsplash.com" | "images.unsplash.com" => Some("Unsplash"),
        "pexels.com" | "images.pexels.com" => Some("Pexels"),
        "imgur.com" | "i.imgur.com" => Some("Imgur"),
        "wikipedia.org" | "en.wikipedia.org" => Some("Wikipedia"),
        "medium.com" => Some("Medium"),
        "substack.com" => Some("Substack"),
        "dev.to" => Some("DEV"),
        "dribbble.com" => Some("Dribbble"),
        "behance.net" => Some("Behance"),
        "pinterest.com" => Some("Pinterest"),
        "instagram.com" => Some("Instagram"),
        "spotify.com" | "open.spotify.com" => Some("Spotify"),
        "bandcamp.com" => Some("Bandcamp"),
        "pixiv.net" => Some("Pixiv"),
        "artstation.com" => Some("ArtStation"),
        "goodreads.com" => Some("Goodreads"),
        "letterboxd.com" => Some("Letterboxd"),
        _ if bare.ends_with(".substack.com") => Some("Substack"),
        _ if bare.ends_with(".medium.com") => Some("Medium"),
        _ if bare.ends_with(".github.io") => Some("GitHub Pages"),
        _ => None,
    };

    known.map_or_else(|| bare.to_string(), str::to_string)
}

/// Turn a URL slug or filename into a readable headline.
pub fn humanize_slug(raw: &str) -> Option<String> {
    let without_extension = match raw.rsplit_once('.') {
        Some((base, extension))
            if !base.is_empty()
                && extension.len() <= 5
                && extension.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            base
        }
        _ => raw,
    };

    let cleaned: String = without_extension
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                ' '
            }
        })
        .collect();

    let words: Vec<&str> = cleaned
        .split_whitespace()
        .filter(|word| !looks_like_identifier(word))
        .take(12)
        .collect();

    if words.is_empty() {
        return None;
    }

    let mut title = String::new();
    for (index, word) in words.iter().enumerate() {
        let lower = word.to_ascii_lowercase();
        let is_stopword = matches!(
            lower.as_str(),
            "a" | "an" | "and" | "at" | "by" | "for" | "in" | "of" | "on" | "the" | "to" | "with"
        );
        if index > 0 {
            title.push(' ');
        }
        if index > 0 && is_stopword {
            title.push_str(&lower);
        } else {
            let mut characters = lower.chars();
            if let Some(first) = characters.next() {
                title.extend(first.to_uppercase());
                title.push_str(characters.as_str());
            }
        }
    }

    let title = truncate_at_word(&title, 72);
    if title.is_empty() { None } else { Some(title) }
}

fn looks_like_identifier(word: &str) -> bool {
    let digit_count = word.chars().filter(char::is_ascii_digit).count();
    let all_digits = digit_count == word.chars().count();
    (all_digits && word.len() >= 4) || (word.len() >= 8 && digit_count >= 2)
}

fn truncate_at_word(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }

    let mut output = String::new();
    for word in text.split_whitespace() {
        let candidate_len =
            output.chars().count() + usize::from(!output.is_empty()) + word.chars().count();
        if candidate_len > limit {
            break;
        }
        if !output.is_empty() {
            output.push(' ');
        }
        output.push_str(word);
    }

    if output.is_empty() {
        text.chars().take(limit).collect()
    } else {
        output
    }
}

fn parse_tweet_target(url: &Url) -> Option<(Option<String>, String)> {
    let host = bare_host(url.host_str()?);
    if !matches!(
        host,
        "x.com"
            | "twitter.com"
            | "mobile.x.com"
            | "mobile.twitter.com"
            | "vxtwitter.com"
            | "fxtwitter.com"
            | "fixvx.com"
    ) {
        return None;
    }

    let segments: Vec<&str> = url
        .path_segments()?
        .filter(|segment| !segment.is_empty())
        .collect();
    let marker = segments
        .iter()
        .position(|segment| matches!(*segment, "status" | "statuses"))?;
    let status_id = segments.get(marker + 1)?;
    if status_id.is_empty()
        || !status_id
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        return None;
    }

    let handle = segments.first().and_then(|first| {
        let first = first.to_ascii_lowercase();
        let reserved = matches!(
            first.as_str(),
            "i" | "web" | "intent" | "share" | "home" | "hashtag" | "search" | "status"
        );
        if reserved
            || !first
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
        {
            None
        } else {
            Some(first)
        }
    });

    Some((handle, status_id.to_string()))
}

fn manga_site<'a>(host: &str, path: &str) -> Option<&'a str> {
    let bare = bare_host(host);
    match bare {
        "mangadex.org" | "mangadex.to" => Some("MangaDex"),
        "mangaplus.shueisha.co.jp" => Some("MANGA Plus"),
        "viz.com" => Some("VIZ"),
        "shonenjump.com" => Some("Shonen Jump"),
        "webtoons.com" | "m.webtoons.com" => Some("WEBTOON"),
        "tapas.io" => Some("Tapas"),
        "comikey.com" => Some("Comikey"),
        "bookwalker.jp" | "global.bookwalker.jp" => Some("BookWalker"),
        "kodansha.us" => Some("Kodansha"),
        "yenpress.com" => Some("Yen Press"),
        "sevenseasentertainment.com" => Some("Seven Seas"),
        "mangakakalot.com" => Some("MangaKakalot"),
        "manganato.com" => Some("Manganato"),
        "mangapark.com" | "mangapark.net" => Some("MangaPark"),
        "mangareader.net" => Some("MangaReader"),
        "mangabat.com" => Some("MangaBat"),
        "mangasee123.com" => Some("MangaSee"),
        "asuracomic.net" | "asurascans.com" => Some("Asura Scans"),
        "reaperscans.com" => Some("Reaper Scans"),
        "flamescans.org" => Some("Flame Scans"),
        "shonenjumpplus.com" => Some("Shonen Jump+"),
        "tonarinoyj.jp" => Some("Tonari no Young Jump"),
        "youngjump.jp" => Some("Young Jump"),
        "pixiv.net" if path.starts_with("/comic/") => Some("Pixiv Comic"),
        _ if bare == "crunchyroll.com" && path.starts_with("/manga") => Some("Crunchyroll Manga"),
        _ if path.starts_with("/manga/") || path.starts_with("/comics/") => Some("Manga"),
        _ => None,
    }
}

fn manga_title_and_meta(url: &Url, host: &str, site: &str) -> (String, Option<String>) {
    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
        .unwrap_or_default();
    let bare = bare_host(host);
    let lower_segments: Vec<String> = segments
        .iter()
        .map(|segment| segment.to_ascii_lowercase())
        .collect();

    let chapter = chapter_from_text(&lower_segments.join("/"));
    let mut meta = chapter.clone();

    let title = match bare {
        "mangadex.org" | "mangadex.to" => {
            let title_slug = lower_segments
                .iter()
                .position(|segment| segment == "title")
                .and_then(|index| segments.get(index + 2))
                .and_then(|slug| humanize_slug(slug));
            title_slug.unwrap_or_else(|| String::from("MangaDex title"))
        }
        "webtoons.com" | "m.webtoons.com" => {
            let episode_index = lower_segments
                .iter()
                .position(|segment| segment.starts_with("episode"));
            if let Some(index) = episode_index {
                let episode = lower_segments[index]
                    .strip_prefix("episode")
                    .map(|number| number.trim_matches(|c: char| !c.is_ascii_digit()))
                    .filter(|number| !number.is_empty())
                    .map(|number| format!("Episode {number}"));
                if episode.is_some() {
                    meta = episode;
                }
                segments
                    .get(index.saturating_sub(1))
                    .and_then(|slug| humanize_slug(slug))
                    .unwrap_or_else(|| String::from("WEBTOON"))
            } else {
                let list_index = lower_segments.iter().position(|segment| segment == "list");
                let slug = list_index
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| segments.get(index))
                    .and_then(|slug| humanize_slug(slug));
                if meta.is_none() {
                    let genre = list_index
                        .and_then(|index| index.checked_sub(2))
                        .and_then(|index| segments.get(index))
                        .and_then(|slug| humanize_slug(slug));
                    if let Some(genre) = genre {
                        meta = Some(format!("{genre} · Webtoon"));
                    }
                }
                slug.unwrap_or_else(|| String::from("WEBTOON"))
            }
        }
        "mangaplus.shueisha.co.jp" => {
            let id = lower_segments
                .iter()
                .position(|segment| segment == "titles")
                .and_then(|index| segments.get(index + 1));
            match id {
                Some(id) => format!("MANGA Plus title #{id}"),
                None => String::from("MANGA Plus"),
            }
        }
        "viz.com" => lower_segments
            .iter()
            .position(|segment| matches!(segment.as_str(), "chapters" | "manga"))
            .and_then(|index| segments.get(index + 1))
            .and_then(|slug| humanize_slug(slug))
            .unwrap_or_else(|| String::from("VIZ Manga")),
        _ => {
            let marker = lower_segments.iter().position(|segment| {
                matches!(
                    segment.as_str(),
                    "manga" | "series" | "title" | "comic" | "comics" | "read"
                )
            });
            let slug = marker
                .and_then(|index| segments.get(index + 1))
                .or_else(|| segments.last())
                .and_then(|slug| humanize_slug(slug));
            slug.unwrap_or_else(|| site.to_string())
        }
    };

    (title, meta)
}

fn chapter_from_text(text: &str) -> Option<String> {
    static CHAPTER: OnceLock<Regex> = OnceLock::new();
    let pattern = CHAPTER.get_or_init(|| {
        Regex::new(r"(?i)(?:chapter|chap|ch)[-_/ ]?(\d+(?:\.\d+)?)")
            .expect("invariant: chapter regex is valid")
    });
    pattern
        .captures(text)
        .and_then(|captures| captures.get(1))
        .map(|number| format!("Chapter {}", number.as_str()))
}

fn is_image_url(url: &Url, host: &str) -> bool {
    let path = url.path().to_ascii_lowercase();
    let extension = path
        .rsplit('/')
        .next()
        .and_then(|file| file.rsplit_once('.'))
        .map(|(_, extension)| extension);
    let has_image_extension = extension.is_some_and(|extension| {
        matches!(
            extension,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif"
        )
    });

    if has_image_extension {
        return true;
    }

    let bare = bare_host(host);
    let direct_host = matches!(
        bare,
        "images.unsplash.com"
            | "images.pexels.com"
            | "i.imgur.com"
            | "pbs.twimg.com"
            | "cdn.pixabay.com"
            | "media.giphy.com"
            | "media.tenor.com"
            | "i.redd.it"
            | "preview.redd.it"
            | "cdn.discordapp.com"
    );
    if direct_host && url.path().len() > 1 {
        return true;
    }

    url.query_pairs().any(|(key, value)| {
        matches!(key.as_ref(), "format" | "fm" | "ext")
            && matches!(
                value.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif"
            )
    })
}

fn image_title_from_url(url: &Url) -> Option<String> {
    let segment = url.path_segments()?.rfind(|segment| !segment.is_empty())?;
    let title = humanize_slug(segment)?;
    let generic = matches!(
        title.to_ascii_lowercase().as_str(),
        "photo" | "image" | "img" | "download" | "original" | "large" | "raw"
    );
    if generic { None } else { Some(title) }
}

fn video_site(host: &str) -> Option<&'static str> {
    let bare = bare_host(host);
    match bare {
        "youtube.com" | "m.youtube.com" | "youtu.be" => Some("YouTube"),
        "vimeo.com" => Some("Vimeo"),
        "twitch.tv" => Some("Twitch"),
        "tiktok.com" => Some("TikTok"),
        "bilibili.com" => Some("Bilibili"),
        "streamable.com" => Some("Streamable"),
        "rumble.com" => Some("Rumble"),
        _ => None,
    }
}

fn youtube_video_id(url: &Url, host: &str) -> Option<String> {
    let bare = bare_host(host);
    if bare == "youtu.be" {
        let id = url.path_segments()?.find(|segment| !segment.is_empty())?;
        return valid_video_id(id);
    }

    if bare != "youtube.com" && bare != "m.youtube.com" {
        return None;
    }

    if let Some(id) = url
        .query_pairs()
        .find(|(key, _)| key == "v")
        .map(|(_, value)| value.into_owned())
        .and_then(|value| valid_video_id(&value))
    {
        return Some(id);
    }

    let segments: Vec<&str> = url.path_segments()?.collect();
    match segments.as_slice() {
        ["shorts", id, ..] | ["embed", id, ..] | ["live", id, ..] | ["v", id, ..] => {
            valid_video_id(id)
        }
        _ => None,
    }
}

fn valid_video_id(candidate: &str) -> Option<String> {
    if candidate.len() == 11
        && candidate.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn is_article(url: &Url, host: &str) -> bool {
    let bare = bare_host(host);
    let known_host = matches!(
        bare,
        "wikipedia.org"
            | "en.wikipedia.org"
            | "nytimes.com"
            | "theverge.com"
            | "arstechnica.com"
            | "wired.com"
            | "theguardian.com"
            | "medium.com"
            | "substack.com"
            | "dev.to"
            | "hashnode.dev"
            | "css-tricks.com"
            | "smashingmagazine.com"
            | "stephango.com"
            | "paulgraham.com"
            | "every.to"
            | "aeon.co"
            | "longreads.com"
    ) || bare.ends_with(".substack.com")
        || bare.ends_with(".medium.com")
        || bare.starts_with("blog.");

    if known_host {
        return true;
    }

    let article_markers = [
        "blog", "article", "articles", "news", "essay", "essays", "post", "posts", "story",
        "stories", "guide", "guides", "read", "wiki",
    ];

    url.path_segments().is_some_and(|segments| {
        segments
            .filter(|segment| !segment.is_empty())
            .any(|segment| article_markers.contains(&segment.to_ascii_lowercase().as_str()))
    })
}

fn last_slug(url: &Url) -> Option<&str> {
    url.path_segments()?.rfind(|segment| {
        !segment.is_empty() && !segment.chars().all(|character| character.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_status_links_become_tweets_with_a_canonical_url() {
        let parsed = classify("https://twitter.com/jack/status/20?s=20").unwrap();
        assert_eq!(parsed.kind, Kind::Tweet);
        assert_eq!(parsed.handle.as_deref(), Some("jack"));
        assert_eq!(parsed.url, "https://x.com/jack/status/20");
        assert_eq!(parsed.site, "X / Twitter");
    }

    #[test]
    fn direct_image_links_become_images() {
        let parsed = classify("https://images.example.com/studio/kyoto-dusk.jpg?w=1200").unwrap();
        assert_eq!(parsed.kind, Kind::Image);
        assert_eq!(parsed.image_url.as_deref(), Some(parsed.url.as_str()));
        assert_eq!(parsed.title, "Kyoto Dusk");
    }

    #[test]
    fn mangadex_title_links_are_typed_and_readable() {
        let parsed =
            classify("https://mangadex.org/title/a1c7c817-4e59-43b7-9365-09675a149a6f/one-piece")
                .unwrap();
        assert_eq!(parsed.kind, Kind::Manga);
        assert_eq!(parsed.site, "MangaDex");
        assert_eq!(parsed.title, "One Piece");
    }

    #[test]
    fn webtoon_episode_links_capture_the_episode_number() {
        let parsed = classify(
            "https://www.webtoons.com/en/fantasy/tower-of-god/episode-12/viewer?title_no=95",
        )
        .unwrap();
        assert_eq!(parsed.kind, Kind::Manga);
        assert_eq!(parsed.title, "Tower of God");
        assert_eq!(parsed.meta.as_deref(), Some("Episode 12"));
    }

    #[test]
    fn youtube_links_become_video_cards_with_a_thumbnail() {
        let parsed = classify("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap();
        assert_eq!(parsed.kind, Kind::Video);
        assert_eq!(parsed.site, "YouTube");
        assert_eq!(
            parsed.image_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
    }

    #[test]
    fn scheme_less_inputs_are_assumed_to_be_https() {
        let parsed = classify("stephango.com/quality-software").unwrap();
        assert_eq!(parsed.url, "https://stephango.com/quality-software");
        assert_eq!(parsed.kind, Kind::Article);
        assert_eq!(parsed.title, "Quality Software");
    }

    #[test]
    fn empty_and_invalid_inputs_have_clear_errors() {
        assert_eq!(classify("   "), Err(AddError::Empty));
        assert_eq!(classify("not a link"), Err(AddError::Invalid));
        assert_eq!(
            classify("ftp://example.com/file.zip"),
            Err(AddError::UnsupportedScheme)
        );
    }
}
