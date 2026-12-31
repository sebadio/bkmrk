//! A small starter shelf so a first launch feels alive and shows every card.

use std::collections::BTreeMap;

use chrono::{Duration, SecondsFormat, Utc};
use fractional_index::FractionalIndex as Pos;

use crate::bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, Kind};
use crate::store::Library;

/// Build the starter library. `media_path` maps a bundled artwork filename to
/// its library-relative path such as `media/<sha256>.png`.
pub fn starter<F>(media_path: F) -> Library
where
    F: Fn(&str) -> String,
{
    let mut library = Library::new();
    let now = Utc::now();
    let mut position_cursor = Pos::default();
    let mut next_position = || {
        let position = position_cursor.clone();
        position_cursor = Pos::new_after(&position);
        position
    };

    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: String::from("https://x.com/jack/status/20"),
        kind: Kind::Tweet,
        title: String::from("Post by jack"),
        description: String::from("just setting up my twttr"),
        notes: String::new(),
        site: String::from("X / Twitter"),
        author: Some(String::from("jack")),
        handle: Some(String::from("jack")),
        image_url: None,
        local_image: None,
        preview_hash: None,
        tags: vec![String::from("internet"), String::from("history")],
        favorite: true,
        position: next_position(),
        created_at: timestamp(now - Duration::hours(2)),
        updated_at: timestamp(now - Duration::hours(2)),
        position_updated_at: timestamp(now - Duration::hours(2)),
        published_at: Some(String::from("2006-03-21T20:50:14Z")),
        meta: None,
        stats: Some(String::from(
            "324.5K likes · 125.2K reposts · 19.3K replies",
        )),
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    let kyoto = media_path("kyoto-dusk.png");
    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: kyoto.clone(),
        kind: Kind::Image,
        title: String::from("Kyoto at dusk"),
        description: String::from("A quiet lantern-lit lane in the hills."),
        notes: String::new(),
        site: String::from("Local file"),
        author: None,
        handle: None,
        image_url: None,
        local_image: Some(kyoto),
        preview_hash: None,
        tags: vec![
            String::from("photo"),
            String::from("japan"),
            String::from("color"),
        ],
        favorite: true,
        position: next_position(),
        created_at: timestamp(now - Duration::hours(7)),
        updated_at: timestamp(now - Duration::hours(7)),
        position_updated_at: timestamp(now - Duration::hours(7)),
        published_at: None,
        meta: None,
        stats: None,
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    let tidal = media_path("tidal-garden.png");
    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: tidal.clone(),
        kind: Kind::Image,
        title: String::from("Tidal garden"),
        description: String::from("A study in mint, deep sea, and slow curves."),
        notes: String::new(),
        site: String::from("Local file"),
        author: None,
        handle: None,
        image_url: None,
        local_image: Some(tidal),
        preview_hash: None,
        tags: vec![
            String::from("photo"),
            String::from("texture"),
            String::from("calm"),
        ],
        favorite: false,
        position: next_position(),
        created_at: timestamp(now - Duration::days(1)),
        updated_at: timestamp(now - Duration::days(1)),
        position_updated_at: timestamp(now - Duration::days(1)),
        published_at: None,
        meta: None,
        stats: None,
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    let tower = media_path("tower-of-god-cover.png");
    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: String::from("https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95"),
        kind: Kind::Manga,
        title: String::from("Tower of God"),
        description: String::from(
            "Twenty-Fifth Bam climbs a mysterious tower to find the girl who once showed him the stars.",
        ),
        notes: String::new(),
        site: String::from("WEBTOON"),
        author: Some(String::from("SIU")),
        handle: None,
        image_url: None,
        local_image: Some(tower),
        preview_hash: None,
        tags: vec![
            String::from("webtoon"),
            String::from("fantasy"),
            String::from("to-read"),
        ],
        favorite: false,
        position: next_position(),
        created_at: timestamp(now - Duration::days(2)),
        updated_at: timestamp(now - Duration::days(2)),
        position_updated_at: timestamp(now - Duration::days(2)),
        published_at: None,
        meta: Some(String::from("Fantasy · Webtoon")),
        stats: Some(String::from("Weekly · Ongoing")),
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    let one_piece = media_path("one-piece-cover.png");
    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: String::from(
            "https://mangadex.org/title/a1c7c817-4e59-43b7-9365-09675a149a6f/one-piece",
        ),
        kind: Kind::Manga,
        title: String::from("One Piece"),
        description: String::from(
            "Eiichiro Oda's grand voyage across the Grand Line — pirates, dreams, and a crew worth following.",
        ),
        notes: String::new(),
        site: String::from("MangaDex"),
        author: Some(String::from("Eiichiro Oda")),
        handle: None,
        image_url: None,
        local_image: Some(one_piece),
        preview_hash: None,
        tags: vec![String::from("manga"), String::from("adventure")],
        favorite: false,
        position: next_position(),
        created_at: timestamp(now - Duration::days(3)),
        updated_at: timestamp(now - Duration::days(3)),
        position_updated_at: timestamp(now - Duration::days(3)),
        published_at: None,
        meta: Some(String::from("Adventure · Ongoing")),
        stats: Some(String::from("1,147 chapters")),
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: String::from("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
        kind: Kind::Video,
        title: String::from("Never Gonna Give You Up"),
        description: String::from("Rick Astley · Official video"),
        notes: String::new(),
        site: String::from("YouTube"),
        author: Some(String::from("Rick Astley")),
        handle: None,
        image_url: Some(String::from(
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
        )),
        local_image: None,
        preview_hash: None,
        tags: vec![String::from("music"), String::from("classic")],
        favorite: false,
        position: next_position(),
        created_at: timestamp(now - Duration::days(2) - Duration::hours(4)),
        updated_at: timestamp(now - Duration::days(2) - Duration::hours(4)),
        position_updated_at: timestamp(now - Duration::days(2) - Duration::hours(4)),
        published_at: None,
        meta: None,
        stats: Some(String::from("3:33")),
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: String::from("https://stephango.com/quality-software"),
        kind: Kind::Article,
        title: String::from("Quality software deserves your hard-earned cash"),
        description: String::from(
            "Steph Ango on craft, ownership, and paying for tools that respect your time.",
        ),
        notes: String::new(),
        site: String::from("stephango.com"),
        author: Some(String::from("Steph Ango")),
        handle: None,
        image_url: None,
        local_image: None,
        preview_hash: None,
        tags: vec![
            String::from("design"),
            String::from("software"),
            String::from("reading"),
        ],
        favorite: true,
        position: next_position(),
        created_at: timestamp(now - Duration::days(4)),
        updated_at: timestamp(now - Duration::days(4)),
        position_updated_at: timestamp(now - Duration::days(4)),
        published_at: None,
        meta: None,
        stats: Some(String::from("6 min read")),
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    library.push_ready(Bookmark {
        id: uuid::Uuid::nil(),
        url: String::from("https://github.com/iced-rs/iced"),
        kind: Kind::Link,
        title: String::from("iced — A cross-platform GUI library for Rust"),
        description: String::from("Elm-inspired GUI library. This very app is built with it."),
        notes: String::new(),
        site: String::from("GitHub"),
        author: Some(String::from("iced-rs")),
        handle: None,
        image_url: None,
        local_image: None,
        preview_hash: None,
        tags: vec![
            String::from("rust"),
            String::from("gui"),
            String::from("iced"),
        ],
        favorite: false,
        position: next_position(),
        created_at: timestamp(now - Duration::days(5)),
        updated_at: timestamp(now - Duration::days(5)),
        position_updated_at: timestamp(now - Duration::days(5)),
        published_at: None,
        meta: None,
        stats: None,
        enriched: true,
        enrich_status: Some(crate::bookmark::EnrichStatus::Done),
        title_is_custom: false,
        starter: true,
        schema_version: CURRENT_SCHEMA_VERSION,
        extra: BTreeMap::new(),
    });

    library
}

fn timestamp(value: chrono::DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}
