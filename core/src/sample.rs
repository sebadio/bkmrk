//! A small starter shelf so a first launch feels alive and shows every card.

use std::path::Path;

use chrono::{Duration, SecondsFormat, Utc};

use crate::bookmark::{Bookmark, Kind};
use crate::store::Library;

/// Build the starter library, pointing local art at files in `asset_dir`.
pub fn starter(asset_dir: &Path) -> Library {
    let mut library = Library::new();
    let now = Utc::now();
    let artwork = |name: &str| asset_dir.join(name).to_string_lossy().into_owned();

    library.push_ready(Bookmark {
        id: 0,
        url: String::from("https://x.com/jack/status/20"),
        kind: Kind::Tweet,
        title: String::from("Post by jack"),
        description: String::from("just setting up my twttr"),
        site: String::from("X / Twitter"),
        author: Some(String::from("jack")),
        handle: Some(String::from("jack")),
        image_url: None,
        local_image: None,
        tags: vec![String::from("internet"), String::from("history")],
        favorite: true,
        created_at: timestamp(now - Duration::hours(2)),
        published_at: Some(String::from("2006-03-21T20:50:14Z")),
        meta: None,
        stats: Some(String::from(
            "324.5K likes · 125.2K reposts · 19.3K replies",
        )),
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: artwork("kyoto-dusk.png"),
        kind: Kind::Image,
        title: String::from("Kyoto at dusk"),
        description: String::from("A quiet lantern-lit lane in the hills."),
        site: String::from("Local file"),
        author: None,
        handle: None,
        image_url: None,
        local_image: Some(artwork("kyoto-dusk.png")),
        tags: vec![
            String::from("photo"),
            String::from("japan"),
            String::from("color"),
        ],
        favorite: true,
        created_at: timestamp(now - Duration::hours(7)),
        published_at: None,
        meta: None,
        stats: None,
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: artwork("tidal-garden.png"),
        kind: Kind::Image,
        title: String::from("Tidal garden"),
        description: String::from("A study in mint, deep sea, and slow curves."),
        site: String::from("Local file"),
        author: None,
        handle: None,
        image_url: None,
        local_image: Some(artwork("tidal-garden.png")),
        tags: vec![
            String::from("photo"),
            String::from("texture"),
            String::from("calm"),
        ],
        favorite: false,
        created_at: timestamp(now - Duration::days(1)),
        published_at: None,
        meta: None,
        stats: None,
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: String::from("https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95"),
        kind: Kind::Manga,
        title: String::from("Tower of God"),
        description: String::from(
            "Twenty-Fifth Bam climbs a mysterious tower to find the girl who once showed him the stars.",
        ),
        site: String::from("WEBTOON"),
        author: Some(String::from("SIU")),
        handle: None,
        image_url: None,
        local_image: Some(artwork("tower-of-god-cover.png")),
        tags: vec![
            String::from("webtoon"),
            String::from("fantasy"),
            String::from("to-read"),
        ],
        favorite: false,
        created_at: timestamp(now - Duration::days(2)),
        published_at: None,
        meta: Some(String::from("Fantasy · Webtoon")),
        stats: Some(String::from("Weekly · Ongoing")),
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: String::from(
            "https://mangadex.org/title/a1c7c817-4e59-43b7-9365-09675a149a6f/one-piece",
        ),
        kind: Kind::Manga,
        title: String::from("One Piece"),
        description: String::from(
            "Eiichiro Oda's grand voyage across the Grand Line — pirates, dreams, and a crew worth following.",
        ),
        site: String::from("MangaDex"),
        author: Some(String::from("Eiichiro Oda")),
        handle: None,
        image_url: None,
        local_image: Some(artwork("one-piece-cover.png")),
        tags: vec![String::from("manga"), String::from("adventure")],
        favorite: false,
        created_at: timestamp(now - Duration::days(3)),
        published_at: None,
        meta: Some(String::from("Adventure · Ongoing")),
        stats: Some(String::from("1,147 chapters")),
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: String::from("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
        kind: Kind::Video,
        title: String::from("Never Gonna Give You Up"),
        description: String::from("Rick Astley · Official video"),
        site: String::from("YouTube"),
        author: Some(String::from("Rick Astley")),
        handle: None,
        image_url: Some(String::from(
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
        )),
        local_image: None,
        tags: vec![String::from("music"), String::from("classic")],
        favorite: false,
        created_at: timestamp(now - Duration::days(2) - Duration::hours(4)),
        published_at: None,
        meta: None,
        stats: Some(String::from("3:33")),
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: String::from("https://stephango.com/quality-software"),
        kind: Kind::Article,
        title: String::from("Quality software deserves your hard-earned cash"),
        description: String::from(
            "Steph Ango on craft, ownership, and paying for tools that respect your time.",
        ),
        site: String::from("stephango.com"),
        author: Some(String::from("Steph Ango")),
        handle: None,
        image_url: None,
        local_image: None,
        tags: vec![
            String::from("design"),
            String::from("software"),
            String::from("reading"),
        ],
        favorite: true,
        created_at: timestamp(now - Duration::days(4)),
        published_at: None,
        meta: None,
        stats: Some(String::from("6 min read")),
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library.push_ready(Bookmark {
        id: 0,
        url: String::from("https://github.com/iced-rs/iced"),
        kind: Kind::Link,
        title: String::from("iced — A cross-platform GUI library for Rust"),
        description: String::from("Elm-inspired GUI library. This very app is built with it."),
        site: String::from("GitHub"),
        author: Some(String::from("iced-rs")),
        handle: None,
        image_url: None,
        local_image: None,
        tags: vec![
            String::from("rust"),
            String::from("gui"),
            String::from("iced"),
        ],
        favorite: false,
        created_at: timestamp(now - Duration::days(5)),
        published_at: None,
        meta: None,
        stats: None,
        enriched: true,
        title_is_custom: false,
        starter: true,
    });

    library
}

fn timestamp(value: chrono::DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}

const STARTER_URLS: [&str; 6] = [
    "https://x.com/jack/status/20",
    "https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95",
    "https://mangadex.org/title/a1c7c817-4e59-43b7-9365-09675a149a6f/one-piece",
    "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
    "https://stephango.com/quality-software",
    "https://github.com/iced-rs/iced",
];

const STARTER_ART: [&str; 4] = [
    "kyoto-dusk.png",
    "tidal-garden.png",
    "one-piece-cover.png",
    "tower-of-god-cover.png",
];

/// Whether a bookmark is one of the original starter entries.
pub fn is_known_starter(bookmark: &Bookmark) -> bool {
    if STARTER_URLS.contains(&bookmark.url.as_str()) {
        return true;
    }
    bookmark
        .local_image
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .is_some_and(|name| STARTER_ART.contains(&name))
}

/// Flag starter entries in libraries saved before the `starter` field existed.
pub fn mark_legacy_starters(library: &mut Library) -> usize {
    let mut marked = 0;
    for bookmark in &mut library.bookmarks {
        if !bookmark.starter && is_known_starter(bookmark) {
            bookmark.starter = true;
            marked += 1;
        }
    }
    marked
}
