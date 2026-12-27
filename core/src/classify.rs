//! Turn a pasted link into a typed bookmark with a useful fallback preview.

use std::sync::OnceLock;

use regex::Regex;
use thiserror::Error;
use url::Url;

use crate::bookmark::{Kind, TWEET_FALLBACK_DESCRIPTION};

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

const GLOBAL_TRACKING_PARAMS: &[&str] = &[
    "fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "twclid", "yclid", "igshid",
    "mc_cid", "mc_eid", "_hsenc", "_hsmi",
];

fn is_tracking_param(host: &str, key: &str) -> bool {
    if key.starts_with("utm_") || GLOBAL_TRACKING_PARAMS.contains(&key) {
        return true;
    }
    let on = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    };

    (key == "si" && (on("youtube.com") || on("youtu.be") || on("open.spotify.com")))
        || (matches!(key, "s" | "t") && (on("x.com") || on("twitter.com")))
        || (key == "igsh" && on("instagram.com"))
}

/// Remove tracking query parameters from a parsed URL while keeping any
/// meaningful parameters intact.
pub fn strip_tracking(url: &mut Url) {
    let Some(query) = url.query() else {
        return;
    };
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();

    let kept = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("");
            !is_tracking_param(&host, &key.to_ascii_lowercase())
        })
        .collect::<Vec<_>>()
        .join("&");

    url.set_query((!kept.is_empty()).then_some(kept.as_str()));
}

/// Return the canonical form of a pasted link.
pub fn canonical_url(input: &str) -> Result<String, AddError> {
    classify(input).map(|parsed| parsed.url)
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
    validate_scheme(&url)?;

    let host = url
        .host_str()
        .map(str::to_ascii_lowercase)
        .ok_or(AddError::Invalid)?;
    if host.is_empty() || (!host.contains('.') && host != "localhost") {
        return Err(AddError::Invalid);
    }

    url.set_fragment(None);
    strip_tracking(&mut url);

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
            description: String::from(TWEET_FALLBACK_DESCRIPTION),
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

/// Verify that a stored URL still uses an allowed web scheme before opening it.
pub fn validate_web_url(input: &str) -> Result<(), AddError> {
    let url = Url::parse(input.trim()).map_err(|_| AddError::Invalid)?;
    validate_scheme(&url)
}

fn validate_scheme(url: &Url) -> Result<(), AddError> {
    match url.scheme() {
        "http" | "https" => Ok(()),
        _ => Err(AddError::UnsupportedScheme),
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostMatch {
    Exact(&'static str),
    /// Match the domain itself or any subdomain of it.
    Domain(&'static str),
    Prefix(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostKind {
    Video,
    DirectImage,
    Manga,
    Article,
}

struct HostRule {
    matcher: HostMatch,
    label: Option<&'static str>,
    kind: Option<HostKind>,
}

/// Single source of truth for known hosts, their display labels, and their
/// default kind hints. Path-qualified rules (such as Pixiv Comic) add to a
/// host's kind in the classifier below.
const HOST_RULES: &[HostRule] = &[
    HostRule {
        matcher: HostMatch::Domain("x.com"),
        label: Some("X / Twitter"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("twitter.com"),
        label: Some("X / Twitter"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("youtube.com"),
        label: Some("YouTube"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("youtube-nocookie.com"),
        label: Some("YouTube"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Exact("youtu.be"),
        label: Some("YouTube"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("vimeo.com"),
        label: Some("Vimeo"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("twitch.tv"),
        label: Some("Twitch"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("tiktok.com"),
        label: Some("TikTok"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("bilibili.com"),
        label: Some("Bilibili"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("streamable.com"),
        label: Some("Streamable"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("rumble.com"),
        label: Some("Rumble"),
        kind: Some(HostKind::Video),
    },
    HostRule {
        matcher: HostMatch::Domain("github.com"),
        label: Some("GitHub"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("github.io"),
        label: Some("GitHub Pages"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("reddit.com"),
        label: Some("Reddit"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("unsplash.com"),
        label: Some("Unsplash"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Exact("images.unsplash.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Domain("pexels.com"),
        label: Some("Pexels"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Exact("images.pexels.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Domain("imgur.com"),
        label: Some("Imgur"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Exact("i.imgur.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("pbs.twimg.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("cdn.pixabay.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("media.giphy.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("media.tenor.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("i.redd.it"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("preview.redd.it"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Exact("cdn.discordapp.com"),
        label: None,
        kind: Some(HostKind::DirectImage),
    },
    HostRule {
        matcher: HostMatch::Domain("wikipedia.org"),
        label: Some("Wikipedia"),
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("medium.com"),
        label: Some("Medium"),
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("substack.com"),
        label: Some("Substack"),
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("dev.to"),
        label: Some("DEV"),
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("dribbble.com"),
        label: Some("Dribbble"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("behance.net"),
        label: Some("Behance"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("pinterest.com"),
        label: Some("Pinterest"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("instagram.com"),
        label: Some("Instagram"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("spotify.com"),
        label: Some("Spotify"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("bandcamp.com"),
        label: Some("Bandcamp"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("pixiv.net"),
        label: Some("Pixiv"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("artstation.com"),
        label: Some("ArtStation"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("goodreads.com"),
        label: Some("Goodreads"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("letterboxd.com"),
        label: Some("Letterboxd"),
        kind: None,
    },
    HostRule {
        matcher: HostMatch::Domain("nytimes.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("theverge.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("arstechnica.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("wired.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("theguardian.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("hashnode.dev"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("css-tricks.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("smashingmagazine.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("stephango.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("paulgraham.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("every.to"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("aeon.co"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("longreads.com"),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Prefix("blog."),
        label: None,
        kind: Some(HostKind::Article),
    },
    HostRule {
        matcher: HostMatch::Domain("mangadex.org"),
        label: Some("MangaDex"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangadex.to"),
        label: Some("MangaDex"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangaplus.shueisha.co.jp"),
        label: Some("MANGA Plus"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("viz.com"),
        label: Some("VIZ"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("shonenjump.com"),
        label: Some("Shonen Jump"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("webtoons.com"),
        label: Some("WEBTOON"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("tapas.io"),
        label: Some("Tapas"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("comikey.com"),
        label: Some("Comikey"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("bookwalker.jp"),
        label: Some("BookWalker"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("kodansha.us"),
        label: Some("Kodansha"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("yenpress.com"),
        label: Some("Yen Press"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("sevenseasentertainment.com"),
        label: Some("Seven Seas"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangakakalot.com"),
        label: Some("MangaKakalot"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("manganato.com"),
        label: Some("Manganato"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangapark.com"),
        label: Some("MangaPark"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangapark.net"),
        label: Some("MangaPark"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangareader.net"),
        label: Some("MangaReader"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangabat.com"),
        label: Some("MangaBat"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("mangasee123.com"),
        label: Some("MangaSee"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("asuracomic.net"),
        label: Some("Asura Scans"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("asurascans.com"),
        label: Some("Asura Scans"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("reaperscans.com"),
        label: Some("Reaper Scans"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("flamescans.org"),
        label: Some("Flame Scans"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("shonenjumpplus.com"),
        label: Some("Shonen Jump+"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("tonarinoyj.jp"),
        label: Some("Tonari no Young Jump"),
        kind: Some(HostKind::Manga),
    },
    HostRule {
        matcher: HostMatch::Domain("youngjump.jp"),
        label: Some("Young Jump"),
        kind: Some(HostKind::Manga),
    },
];

fn host_matches(bare: &str, matcher: HostMatch) -> bool {
    match matcher {
        HostMatch::Exact(host) => bare == host,
        HostMatch::Domain(domain) => {
            bare == domain
                || bare
                    .strip_suffix(domain)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        }
        HostMatch::Prefix(prefix) => bare.starts_with(prefix),
    }
}

fn rule_for_kind(host: &str, kind: HostKind) -> Option<&'static HostRule> {
    let bare = bare_host(host);
    HOST_RULES
        .iter()
        .find(|rule| rule.kind == Some(kind) && host_matches(bare, rule.matcher))
}

fn host_has_kind(host: &str, kind: HostKind) -> bool {
    rule_for_kind(host, kind).is_some()
}

fn host_kind_label(host: &str, kind: HostKind) -> Option<&'static str> {
    rule_for_kind(host, kind).and_then(|rule| rule.label)
}

fn known_host(host: &str) -> bool {
    let bare = bare_host(host);
    HOST_RULES
        .iter()
        .any(|rule| host_matches(bare, rule.matcher))
}

/// A friendly source name for a host.
pub fn site_label(host: &str) -> String {
    let bare = bare_host(host);
    let known = HOST_RULES
        .iter()
        .filter(|rule| host_matches(bare, rule.matcher))
        .find_map(|rule| rule.label);

    known.map_or_else(|| bare.to_string(), str::to_string)
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
        {
            decoded.push(high * 16 + low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Turn a URL slug or filename into a readable headline.
pub fn humanize_slug(raw: &str) -> Option<String> {
    let decoded = percent_decode(raw);
    let without_extension = match decoded.rsplit_once('.') {
        Some((base, extension))
            if !base.is_empty()
                && extension.len() <= 5
                && extension.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            base
        }
        _ => decoded.as_str(),
    };

    let cleaned: String = without_extension
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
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
        let lower: String = word.chars().flat_map(char::to_lowercase).collect();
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
    let char_count = word.chars().count();
    let digit_count = word.chars().filter(char::is_ascii_digit).count();
    let all_digits = digit_count == char_count;
    (all_digits && char_count >= 4) || (char_count >= 8 && digit_count >= 2)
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

fn manga_site(host: &str, path: &str) -> Option<&'static str> {
    let bare = bare_host(host);
    if host_matches(bare, HostMatch::Domain("pixiv.net")) && path.starts_with("/comic/") {
        return Some("Pixiv Comic");
    }
    if host_matches(bare, HostMatch::Domain("crunchyroll.com")) && path.starts_with("/manga") {
        return Some("Crunchyroll Manga");
    }
    if let Some(label) = host_kind_label(host, HostKind::Manga) {
        return Some(label);
    }

    // Unknown hosts with a manga-shaped path are a heuristic fallback only:
    // known hosts from the unified table keep their video/article/image kind,
    // and the segment after `/manga/` or `/comics/` must look like a title or
    // chapter slug rather than a section, date, or other non-title segment.
    if known_host(host) {
        return None;
    }
    if manga_path_slug(path).is_some() {
        return Some("Manga");
    }
    None
}

fn manga_path_slug(path: &str) -> Option<&str> {
    for prefix in ["/manga/", "/comics/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let segment = rest.split('/').next().unwrap_or("");
            if looks_like_title_slug(segment) {
                return Some(segment);
            }
        }
    }
    None
}

fn looks_like_title_slug(segment: &str) -> bool {
    let decoded = percent_decode(segment);
    let count = decoded.chars().count();
    if !(2..=160).contains(&count) {
        return false;
    }
    if !decoded.chars().any(char::is_alphabetic) {
        return false;
    }
    if !decoded
        .chars()
        .all(|character| character.is_alphanumeric() || matches!(character, '-' | '_' | '.' | '\''))
    {
        return false;
    }
    let lower = decoded.to_lowercase();
    !matches!(
        lower.as_str(),
        "index"
            | "index.html"
            | "news"
            | "latest"
            | "articles"
            | "article"
            | "blog"
            | "posts"
            | "all"
            | "list"
            | "search"
            | "tag"
            | "tags"
            | "category"
            | "categories"
            | "manga"
            | "comics"
    )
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

    if host_has_kind(host, HostKind::DirectImage) && url.path().len() > 1 {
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
    host_kind_label(host, HostKind::Video)
}

fn youtube_video_id(url: &Url, host: &str) -> Option<String> {
    let bare = bare_host(host);
    if bare == "youtu.be" {
        let id = url.path_segments()?.find(|segment| !segment.is_empty())?;
        return valid_video_id(id);
    }

    let youtube_host = host_matches(bare, HostMatch::Domain("youtube.com"))
        || host_matches(bare, HostMatch::Domain("youtube-nocookie.com"));
    if !youtube_host {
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
    if host_has_kind(host, HostKind::Article) {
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
    fn tracking_parameters_are_stripped_but_meaningful_queries_remain() {
        let article = classify(
            "https://example.com/watch?v=abc123&utm_source=newsletter&UTM_MEDIUM=email&fbclid=xyz&gclid=123#top",
        )
        .unwrap();
        assert_eq!(article.url, "https://example.com/watch?v=abc123");

        let youtube =
            classify("https://www.youtube.com/watch?v=dQw4w9WgXcQ&si=share&t=42").unwrap();
        assert_eq!(
            youtube.url,
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42"
        );

        let spotify = classify("https://open.spotify.com/track/abc?si=share").unwrap();
        assert_eq!(spotify.url, "https://open.spotify.com/track/abc");

        let twitter = classify("https://twitter.com/jack/status/20?s=20&t=share").unwrap();
        assert_eq!(twitter.url, "https://x.com/jack/status/20");

        let instagram =
            classify("https://www.instagram.com/p/abc/?igsh=share&img_index=2").unwrap();
        assert_eq!(
            instagram.url,
            "https://www.instagram.com/p/abc/?img_index=2"
        );

        let non_x = classify("https://example.com/page?s=20&t=share&igsh=keep").unwrap();
        assert_eq!(non_x.url, "https://example.com/page?s=20&t=share&igsh=keep");

        let all_tracking =
            classify("https://example.com/page?utm_campaign=x&mc_cid=1&mc_eid=2&_hsenc=3&_hsmi=4")
                .unwrap();
        assert_eq!(all_tracking.url, "https://example.com/page");

        assert_eq!(
            canonical_url("EXAMPLE.COM/notes?utm_source=mail#frag").unwrap(),
            "https://example.com/notes"
        );
    }

    #[test]
    fn tracking_parameter_rules_cover_global_and_host_scoped_keys() {
        let global = [
            "utm_source",
            "UTM_CAMPAIGN",
            "fbclid",
            "gclid",
            "dclid",
            "gbraid",
            "wbraid",
            "msclkid",
            "twclid",
            "yclid",
            "igshid",
            "mc_cid",
            "mc_eid",
            "_hsenc",
            "_hsmi",
        ];
        for key in global {
            let input = format!("https://example.com/page?keep=1&{key}=tracking#frag");
            assert_eq!(
                classify(&input).unwrap().url,
                "https://example.com/page?keep=1",
                "{key} should be stripped"
            );
        }

        for (host, key) in [
            ("youtube.com", "si"),
            ("music.youtube.com", "si"),
            ("youtu.be", "si"),
            ("open.spotify.com", "si"),
            ("x.com", "s"),
            ("mobile.x.com", "s"),
            ("twitter.com", "t"),
            ("instagram.com", "igsh"),
        ] {
            let input = format!("https://{host}/item?keep=1&{key}=share");
            assert_eq!(
                classify(&input).unwrap().url,
                format!("https://{host}/item?keep=1"),
                "{key} should be stripped on {host}"
            );
        }

        for input in [
            "https://example.com/item?si=keep",
            "https://spotify.com/item?si=keep",
            "https://notx.com/item?s=keep",
            "https://x.com.evil.example/item?s=keep",
            "https://example.com/item?igsh=keep",
        ] {
            assert_eq!(classify(input).unwrap().url, input);
        }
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

    #[test]
    fn open_validation_rejects_non_web_schemes() {
        assert!(validate_web_url("https://example.com/notes").is_ok());
        assert!(validate_web_url("http://localhost:8080/").is_ok());
        assert_eq!(
            validate_web_url("file:///etc/passwd"),
            Err(AddError::UnsupportedScheme)
        );
        assert_eq!(
            validate_web_url("javascript:alert(1)"),
            Err(AddError::UnsupportedScheme)
        );
        assert_eq!(
            validate_web_url("ftp://example.com/file.zip"),
            Err(AddError::UnsupportedScheme)
        );
        assert_eq!(validate_web_url("not a link"), Err(AddError::Invalid));
    }

    #[test]
    fn humanize_slug_keeps_non_ascii_and_decodes_percent_encoding() {
        assert_eq!(humanize_slug("café").as_deref(), Some("Café"));
        assert_eq!(humanize_slug("caf%C3%A9").as_deref(), Some("Café"));
        assert_eq!(humanize_slug("進撃の巨人").as_deref(), Some("進撃の巨人"));
        assert_eq!(
            humanize_slug("%E9%80%B2%E6%92%83%E3%81%AE%E5%B7%A8%E4%BA%BA").as_deref(),
            Some("進撃の巨人")
        );
        assert_eq!(
            humanize_slug("caf%C3%A9-%E9%80%B2%E6%92%83-%C3%89t%C3%A9").as_deref(),
            Some("Café 進撃 Été")
        );
        assert_eq!(
            humanize_slug("進撃の巨人-第12話").as_deref(),
            Some("進撃の巨人 第12話")
        );
    }

    #[test]
    fn percent_encoded_paths_produce_readable_titles() {
        let article = classify("https://example.com/wiki/Caf%C3%A9").unwrap();
        assert_eq!(article.kind, Kind::Article);
        assert_eq!(article.title, "Café");

        let manga = classify(
            "https://mangadex.org/title/a1c7c817-4e59-43b7-9365-09675a149a6f/%E9%80%B2%E6%92%83%E3%81%AE%E5%B7%A8%E4%BA%BA",
        )
        .unwrap();
        assert_eq!(manga.kind, Kind::Manga);
        assert_eq!(manga.title, "進撃の巨人");
    }

    #[test]
    fn unified_host_table_covers_previously_missing_hosts() {
        assert_eq!(site_label("www.bilibili.com"), "Bilibili");
        assert_eq!(site_label("streamable.com"), "Streamable");
        assert_eq!(site_label("rumble.com"), "Rumble");
        assert_eq!(site_label("np.reddit.com"), "Reddit");
        assert_eq!(site_label("old.reddit.com"), "Reddit");
        assert_eq!(site_label("ja.wikipedia.org"), "Wikipedia");
        assert_eq!(site_label("music.youtube.com"), "YouTube");
        assert_eq!(site_label("www.youtube-nocookie.com"), "YouTube");
        assert_eq!(site_label("example.com"), "example.com");

        for (url, label) in [
            ("https://www.bilibili.com/video/BV1xx411c7mD", "Bilibili"),
            ("https://streamable.com/abc123", "Streamable"),
            ("https://rumble.com/v12345-example.html", "Rumble"),
            ("https://music.youtube.com/watch?v=dQw4w9WgXcQ", "YouTube"),
            (
                "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
                "YouTube",
            ),
        ] {
            let parsed = classify(url).unwrap();
            assert_eq!(parsed.kind, Kind::Video, "{url}");
            assert_eq!(parsed.site, label, "{url}");
        }

        let reddit = classify("https://np.reddit.com/r/rust/comments/abc/example").unwrap();
        assert_eq!(reddit.site, "Reddit");

        let wikipedia = classify("https://ja.wikipedia.org/wiki/Rust").unwrap();
        assert_eq!(wikipedia.kind, Kind::Article);
        assert_eq!(wikipedia.site, "Wikipedia");
    }

    #[test]
    fn manga_path_catchall_requires_an_unknown_host_and_title_slug() {
        let manga = classify("https://read.example.com/manga/one-piece").unwrap();
        assert_eq!(manga.kind, Kind::Manga);
        assert_eq!(manga.site, "Manga");
        assert_eq!(manga.title, "One Piece");

        let chapter = classify("https://read.example.com/manga/one-piece/chapter-12").unwrap();
        assert_eq!(chapter.kind, Kind::Manga);
        assert_eq!(chapter.meta.as_deref(), Some("Chapter 12"));

        let comics = classify("https://comics.example.com/comics/calvin-and-hobbes").unwrap();
        assert_eq!(comics.kind, Kind::Manga);

        let news = classify("https://www.theverge.com/manga/manga-boom").unwrap();
        assert_eq!(news.kind, Kind::Article);

        let dated = classify("https://news.example.com/manga/2024/05/story").unwrap();
        assert_ne!(dated.kind, Kind::Manga);

        let generic = classify("https://example.com/manga/latest/2024").unwrap();
        assert_ne!(generic.kind, Kind::Manga);

        let video = classify("https://www.youtube.com/manga/one-piece").unwrap();
        assert_eq!(video.kind, Kind::Video);
    }

    #[test]
    fn article_detection_uses_host_rules_and_path_markers() {
        let known = Url::parse("https://www.nytimes.com/2024/05/01/example").unwrap();
        assert!(is_article(&known, known.host_str().unwrap()));

        let blog = Url::parse("https://notes.somewhere.example/").unwrap();
        assert!(!is_article(&blog, blog.host_str().unwrap()));

        let marker = Url::parse("https://example.com/news/launch").unwrap();
        assert!(is_article(&marker, marker.host_str().unwrap()));

        let blog_host = Url::parse("https://blog.somewhere.example/notes").unwrap();
        assert!(is_article(&blog_host, blog_host.host_str().unwrap()));
    }

    #[test]
    fn image_url_query_parameters_classify_as_images() {
        for url in [
            "https://example.com/photo?format=jpg",
            "https://example.com/photo?fm=webp",
            "https://example.com/photo?ext=PNG",
        ] {
            let parsed = classify(url).unwrap();
            assert_eq!(parsed.kind, Kind::Image, "{url}");
        }

        let not_image = classify("https://example.com/photo?format=gif89a").unwrap();
        assert_ne!(not_image.kind, Kind::Image);

        let direct = Url::parse("https://images.unsplash.com/photo-abc").unwrap();
        assert!(is_image_url(&direct, "images.unsplash.com"));

        let empty_path = Url::parse("https://i.imgur.com").unwrap();
        assert!(!is_image_url(&empty_path, "i.imgur.com"));
    }

    #[test]
    fn reserved_and_invalid_tweet_handles_use_the_i_form() {
        for url in [
            "https://x.com/i/status/20",
            "https://twitter.com/web/status/20",
            "https://x.com/intent/status/20",
            "https://x.com/share/status/20",
            "https://x.com/not-valid/status/20",
        ] {
            let parsed = classify(url).unwrap();
            assert_eq!(parsed.kind, Kind::Tweet, "{url}");
            assert_eq!(parsed.handle, None, "{url}");
            assert_eq!(parsed.url, "https://x.com/i/status/20", "{url}");
            assert_eq!(parsed.title, "Post on X", "{url}");
        }

        let valid = classify("https://x.com/web_dev/status/20").unwrap();
        assert_eq!(valid.handle.as_deref(), Some("web_dev"));
        assert_eq!(valid.url, "https://x.com/web_dev/status/20");
    }
}
