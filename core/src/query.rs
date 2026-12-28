//! Filtering, searching, sorting, and sidebar counts.

use std::collections::BTreeMap;

use crate::bookmark::{Bookmark, Kind, is_restricted_tag};

/// Which slice of the library is on screen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum View {
    /// Every bookmark.
    All,
    /// Only starred bookmarks.
    Favorites,
    /// Bookmark of one kind.
    Kind(Kind),
    /// Bookmark carrying a tag.
    Tag(String),
}

impl View {
    /// Heading shown above the feed.
    pub fn title(&self) -> String {
        match self {
            View::All => String::from("All bookmarks"),
            View::Favorites => String::from("Favorites"),
            View::Kind(Kind::Manga) => String::from("Manga"),
            View::Kind(kind) => kind.plural().to_string(),
            View::Tag(tag) => format!("Tagged #{tag}"),
        }
    }
}

/// Ordering for the visible feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// User-controlled manual order by fractional position, then id.
    Custom,
    /// Recently added first.
    Newest,
    /// Oldest first.
    Oldest,
    /// Alphabetical by title.
    Title,
    /// Grouped by kind, then alphabetical.
    Type,
}

impl Sort {
    /// Every sort option, in cycle order.
    pub const ALL: [Sort; 5] = [
        Sort::Custom,
        Sort::Newest,
        Sort::Oldest,
        Sort::Title,
        Sort::Type,
    ];

    /// Label for the sort button.
    pub const fn label(self) -> &'static str {
        match self {
            Sort::Custom => "Custom",
            Sort::Newest => "Newest",
            Sort::Oldest => "Oldest",
            Sort::Title => "A–Z",
            Sort::Type => "Type",
        }
    }

    /// The next option when cycling the sort button.
    pub const fn next(self) -> Self {
        match self {
            Sort::Custom => Sort::Newest,
            Sort::Newest => Sort::Oldest,
            Sort::Oldest => Sort::Title,
            Sort::Title => Sort::Type,
            Sort::Type => Sort::Custom,
        }
    }
}

/// All bookmarks matching a view and search query, in the requested order.
///
/// The search language supports plain words, `#tag` / `tag:value`,
/// `site:domain`, `type:kind`, `is:favorite`, and `"exact phrases"`.
pub fn select<'a>(
    bookmarks: &'a [Bookmark],
    view: &View,
    search: &str,
    sort: Sort,
) -> Vec<&'a Bookmark> {
    select_with_options(bookmarks, view, search, sort, false)
}

/// Like [`select`], with optional filtering for the All bookmarks view.
///
/// When `hide_restricted_in_all` is set, bookmarks tagged `+18` or `18+` are
/// omitted from [`View::All`] unless the search explicitly mentions the
/// restricted tag. Other views and sort orders are unaffected.
pub fn select_with_options<'a>(
    bookmarks: &'a [Bookmark],
    view: &View,
    search: &str,
    sort: Sort,
    hide_restricted_in_all: bool,
) -> Vec<&'a Bookmark> {
    let terms = parse_search(search);
    let hide_restricted = hide_restricted_in_all
        && matches!(view, View::All)
        && !search_mentions_restricted_tag(&terms);

    let mut visible: Vec<&Bookmark> = bookmarks
        .iter()
        .filter(|bookmark| matches_view(bookmark, view))
        .filter(|bookmark| {
            !hide_restricted || !bookmark.tags.iter().any(|tag| is_restricted_tag(tag))
        })
        .filter(|bookmark| matches_search(bookmark, &terms))
        .collect();

    visible.sort_by(|left, right| match sort {
        Sort::Custom => left
            .position
            .cmp(&right.position)
            .then_with(|| left.id.cmp(&right.id)),
        Sort::Newest => right
            .created_at
            .cmp(&left.created_at)
            .then_with(|| right.id.cmp(&left.id)),
        Sort::Oldest => left
            .created_at
            .cmp(&right.created_at)
            .then_with(|| left.id.cmp(&right.id)),
        Sort::Title => left
            .title
            .to_lowercase()
            .cmp(&right.title.to_lowercase())
            .then_with(|| left.id.cmp(&right.id)),
        Sort::Type => kind_rank(left.kind)
            .cmp(&kind_rank(right.kind))
            .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
            .then_with(|| left.id.cmp(&right.id)),
    });

    visible
}

fn matches_view(bookmark: &Bookmark, view: &View) -> bool {
    match view {
        View::All => true,
        View::Favorites => bookmark.favorite,
        View::Kind(kind) => bookmark.kind == *kind,
        View::Tag(tag) => bookmark
            .tags
            .iter()
            .any(|bookmark_tag| bookmark_tag.eq_ignore_ascii_case(tag)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    Text(String),
    Phrase(String),
    Tag(String),
    Site(String),
    Kind(Kind),
    Favorite,
    Impossible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Lexeme {
    Word(String),
    Phrase(String),
}

fn lex_search(search: &str) -> Vec<Lexeme> {
    let characters: Vec<char> = search.chars().collect();
    let mut lexemes = Vec::new();
    let mut index = 0;

    while index < characters.len() {
        while index < characters.len() && characters[index].is_whitespace() {
            index += 1;
        }
        if index >= characters.len() {
            break;
        }

        if characters[index] == '"' {
            index += 1;
            let mut phrase = String::new();
            while index < characters.len() && characters[index] != '"' {
                phrase.push(characters[index]);
                index += 1;
            }
            if index < characters.len() {
                index += 1;
            }
            let phrase = phrase.trim().to_lowercase();
            if !phrase.is_empty() {
                lexemes.push(Lexeme::Phrase(phrase));
            }
            continue;
        }

        let mut word = String::new();
        while index < characters.len()
            && !characters[index].is_whitespace()
            && characters[index] != '"'
        {
            word.push(characters[index]);
            index += 1;
        }
        if !word.is_empty() {
            lexemes.push(Lexeme::Word(word.to_lowercase()));
        } else {
            // Skip a stray quote that did not open a phrase.
            index += 1;
        }
    }

    lexemes
}

fn parse_kind(value: &str) -> Option<Kind> {
    match value {
        "tweet" | "tweets" => Some(Kind::Tweet),
        "image" | "images" | "photo" | "photos" => Some(Kind::Image),
        "manga" => Some(Kind::Manga),
        "video" | "videos" => Some(Kind::Video),
        "article" | "articles" => Some(Kind::Article),
        "link" | "links" => Some(Kind::Link),
        _ => None,
    }
}

fn parse_search(search: &str) -> Vec<Term> {
    lex_search(search)
        .into_iter()
        .map(|lexeme| match lexeme {
            Lexeme::Phrase(phrase) => Term::Phrase(phrase),
            Lexeme::Word(word) => {
                if let Some(tag) = word.strip_prefix('#') {
                    if tag.is_empty() {
                        Term::Text(word)
                    } else {
                        Term::Tag(tag.to_string())
                    }
                } else if let Some(tag) = word.strip_prefix("tag:") {
                    let tag = tag.trim_start_matches('#');
                    if tag.is_empty() {
                        Term::Text(word)
                    } else {
                        Term::Tag(tag.to_string())
                    }
                } else if let Some(site) = word.strip_prefix("site:") {
                    if site.is_empty() {
                        Term::Text(word)
                    } else {
                        Term::Site(site.trim_start_matches("www.").to_string())
                    }
                } else if let Some(kind) = word.strip_prefix("type:") {
                    parse_kind(kind).map(Term::Kind).unwrap_or(Term::Impossible)
                } else if let Some(value) = word.strip_prefix("is:") {
                    match value {
                        "favorite" | "favourite" | "fav" => Term::Favorite,
                        _ => Term::Impossible,
                    }
                } else {
                    Term::Text(word)
                }
            }
        })
        .collect()
}

fn search_mentions_restricted_tag(terms: &[Term]) -> bool {
    terms.iter().any(|term| match term {
        Term::Text(value) | Term::Phrase(value) | Term::Tag(value) => {
            value == "+18" || value == "18+"
        }
        _ => false,
    })
}

fn matches_search(bookmark: &Bookmark, terms: &[Term]) -> bool {
    if terms.is_empty() {
        return true;
    }

    let haystack = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        bookmark.title,
        bookmark.description,
        bookmark.site,
        bookmark.url,
        bookmark.author.as_deref().unwrap_or(""),
        bookmark.handle.as_deref().unwrap_or(""),
        bookmark.tags.join(" "),
        bookmark.meta.as_deref().unwrap_or(""),
        bookmark.stats.as_deref().unwrap_or(""),
    )
    .to_lowercase();
    let normalized = haystack.replace('\n', " ");
    let host = url_host(&bookmark.url);
    let site = bookmark.site.to_lowercase();

    terms.iter().all(|term| match term {
        Term::Text(needle) => haystack.contains(needle),
        Term::Phrase(phrase) => normalized.contains(phrase),
        Term::Tag(tag) => bookmark
            .tags
            .iter()
            .any(|bookmark_tag| bookmark_tag.eq_ignore_ascii_case(tag)),
        Term::Site(value) => {
            host == *value || host.ends_with(&format!(".{value}")) || label_matches(&site, value)
        }
        Term::Kind(kind) => bookmark.kind == *kind,
        Term::Favorite => bookmark.favorite,
        Term::Impossible => false,
    })
}

fn label_matches(label: &str, value: &str) -> bool {
    label == value
        || label
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .any(|word| word.starts_with(value))
}

fn url_host(url: &str) -> String {
    let without_scheme = url.split("://").nth(1).unwrap_or(url);
    without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_lowercase()
}

fn kind_rank(kind: Kind) -> usize {
    Kind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .unwrap_or(Kind::ALL.len())
}

/// Tag names with usage counts, most-used first.
pub fn tag_counts(bookmarks: &[Bookmark]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for bookmark in bookmarks {
        for tag in &bookmark.tags {
            *counts.entry(tag.clone()).or_insert(0) += 1;
        }
    }

    let mut tags: Vec<(String, usize)> = counts.into_iter().collect();
    tags.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    tags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Library;

    fn library() -> Library {
        let mut library = Library::new();
        let first = library.add_url("https://x.com/jack/status/20").unwrap();
        library.set_tags(first.id, vec![String::from("history")]);
        let second = library
            .add_url("https://example.com/blog/a-quiet-software")
            .unwrap();
        library.set_tags(second.id, vec![String::from("design")]);
        library.toggle_favorite(first.id);
        library
    }

    #[test]
    fn favorites_view_only_returns_starred_bookmarks() {
        let library = library();
        let visible = select(&library.bookmarks, &View::Favorites, "", Sort::Newest);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].kind, Kind::Tweet);
    }

    #[test]
    fn search_matches_tags_and_multiple_terms() {
        let library = library();
        let by_tag = select(&library.bookmarks, &View::All, "#design", Sort::Newest);
        assert_eq!(by_tag.len(), 1);
        assert_eq!(by_tag[0].title, "A Quiet Software");

        let by_words = select(&library.bookmarks, &View::All, "quiet design", Sort::Newest);
        assert_eq!(by_words.len(), 1);
    }

    #[test]
    fn title_sort_is_case_insensitive() {
        let library = library();
        let visible = select(&library.bookmarks, &View::All, "", Sort::Title);
        assert_eq!(visible[0].title, "A Quiet Software");
        assert_eq!(visible[1].title, "Post by @jack");
    }

    #[test]
    fn tag_counts_are_ordered_by_frequency_then_name() {
        let library = library();
        let counts = tag_counts(&library.bookmarks);
        assert_eq!(
            counts,
            vec![(String::from("design"), 1), (String::from("history"), 1)]
        );
    }

    #[test]
    fn search_understands_filter_operators() {
        let library = library();
        let by_operator = select(&library.bookmarks, &View::All, "tag:design", Sort::Newest);
        assert_eq!(by_operator.len(), 1);
        assert_eq!(by_operator[0].title, "A Quiet Software");

        let by_site = select(&library.bookmarks, &View::All, "site:x.com", Sort::Newest);
        assert_eq!(by_site.len(), 1);
        assert_eq!(by_site[0].kind, Kind::Tweet);

        let by_kind = select(&library.bookmarks, &View::All, "type:article", Sort::Newest);
        assert_eq!(by_kind.len(), 1);
        assert_eq!(by_kind[0].kind, Kind::Article);

        let favorites = select(&library.bookmarks, &View::All, "is:favorite", Sort::Newest);
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].kind, Kind::Tweet);

        let impossible = select(&library.bookmarks, &View::All, "type:unknown", Sort::Newest);
        assert!(impossible.is_empty());
    }

    #[test]
    fn quoted_phrases_match_in_order() {
        let library = library();
        let exact = select(
            &library.bookmarks,
            &View::All,
            "\"quiet software\"",
            Sort::Newest,
        );
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].title, "A Quiet Software");

        let reversed = select(
            &library.bookmarks,
            &View::All,
            "\"software quiet\"",
            Sort::Newest,
        );
        assert!(reversed.is_empty());
    }

    #[test]
    fn operators_combine_with_plain_terms() {
        let library = library();
        let combined = select(
            &library.bookmarks,
            &View::All,
            "is:favorite history",
            Sort::Newest,
        );
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].kind, Kind::Tweet);
    }

    #[test]
    fn site_label_matching_is_word_prefix_or_exact() {
        let mut library = library();
        let labeled = library.add_url("https://example.com/news/launch").unwrap();
        library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == labeled.id)
            .unwrap()
            .site = String::from("The Digital Times");
        let github = library.add_url("https://github.com/iced-rs/iced").unwrap();

        let digital = select(&library.bookmarks, &View::All, "site:dig", Sort::Newest);
        assert_eq!(digital.len(), 1);
        assert_eq!(digital[0].id, labeled.id);

        let mid_word = select(&library.bookmarks, &View::All, "site:ital", Sort::Newest);
        assert!(mid_word.is_empty());

        let git = select(&library.bookmarks, &View::All, "site:git", Sort::Newest);
        assert_eq!(git.len(), 1);
        assert_eq!(git[0].id, github.id);

        let host = select(
            &library.bookmarks,
            &View::All,
            "site:github.com",
            Sort::Newest,
        );
        assert_eq!(host.len(), 1);
        assert_eq!(host[0].id, github.id);

        let unknown = select(
            &library.bookmarks,
            &View::All,
            "site:missing.example",
            Sort::Newest,
        );
        assert!(unknown.is_empty());
    }

    #[test]
    fn impossible_terms_match_nothing() {
        let library = library();
        for query in [
            "is:missing",
            "type:bogus",
            "is:favorite type:video",
            "site:missing.example",
        ] {
            let visible = select(&library.bookmarks, &View::All, query, Sort::Newest);
            assert!(visible.is_empty(), "{query}");
        }
    }

    #[test]
    fn oldest_and_type_sorts_use_timestamps_kinds_and_titles() {
        let mut library = Library::new();
        let article_z = library
            .add_url("https://example.com/blog/zeta-article")
            .unwrap();
        let tweet = library.add_url("https://x.com/jack/status/20").unwrap();
        let link = library.add_url("https://example.com/plain").unwrap();
        let article_a = library
            .add_url("https://example.com/blog/alpha-article")
            .unwrap();

        for (id, title, created_at) in [
            (&article_z, "Zeta Article", "2024-01-02T00:00:00.000Z"),
            (&tweet, "Beta Tweet", "2024-01-01T00:00:00.000Z"),
            (&link, "Alpha Link", "2024-01-03T00:00:00.000Z"),
            (&article_a, "Alpha Article", "2024-01-04T00:00:00.000Z"),
        ] {
            let bookmark = library
                .bookmarks
                .iter_mut()
                .find(|bookmark| bookmark.id == id.id)
                .unwrap();
            bookmark.title = String::from(title);
            bookmark.created_at = String::from(created_at);
        }

        let oldest = select(&library.bookmarks, &View::All, "", Sort::Oldest);
        let oldest_titles: Vec<&str> = oldest
            .iter()
            .map(|bookmark| bookmark.title.as_str())
            .collect();
        assert_eq!(
            oldest_titles,
            vec!["Beta Tweet", "Zeta Article", "Alpha Link", "Alpha Article"]
        );

        let by_type = select(&library.bookmarks, &View::All, "", Sort::Type);
        let type_titles: Vec<(&str, Kind)> = by_type
            .iter()
            .map(|bookmark| (bookmark.title.as_str(), bookmark.kind))
            .collect();
        assert_eq!(
            type_titles,
            vec![
                ("Beta Tweet", Kind::Tweet),
                ("Alpha Article", Kind::Article),
                ("Zeta Article", Kind::Article),
                ("Alpha Link", Kind::Link),
            ]
        );
    }

    #[test]
    fn hiding_restricted_only_filters_all_view_until_restricted_is_searched() {
        let mut library = library();
        let restricted = library.add_url("https://example.com/restricted").unwrap();
        library.set_tags(
            restricted.id,
            vec![String::from("design"), String::from("+18")],
        );
        library.toggle_favorite(restricted.id);
        let restricted_alt = library
            .add_url("https://example.com/restricted-alt")
            .unwrap();
        library.set_tags(restricted_alt.id, vec![String::from("18+")]);

        let all = select_with_options(&library.bookmarks, &View::All, "", Sort::Title, true);
        let titles: Vec<&str> = all.iter().map(|bookmark| bookmark.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["A Quiet Software", "Post by @jack"],
            "restricted bookmarks stay hidden while ordering still applies"
        );

        for (query, expected_id) in [
            ("+18", restricted.id),
            ("#+18", restricted.id),
            ("tag:+18", restricted.id),
            ("18+", restricted_alt.id),
            ("\"18+\"", restricted_alt.id),
        ] {
            let visible =
                select_with_options(&library.bookmarks, &View::All, query, Sort::Title, true);
            assert!(
                visible.iter().any(|bookmark| bookmark.id == expected_id),
                "{query}"
            );
        }

        let combined = select_with_options(
            &library.bookmarks,
            &View::All,
            "design +18",
            Sort::Title,
            true,
        );
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].id, restricted.id);

        let favorites =
            select_with_options(&library.bookmarks, &View::Favorites, "", Sort::Title, true);
        assert_eq!(favorites.len(), 2);
        assert!(
            favorites
                .iter()
                .any(|bookmark| bookmark.id == restricted.id)
        );

        let tag = select_with_options(
            &library.bookmarks,
            &View::Tag(String::from("design")),
            "",
            Sort::Title,
            true,
        );
        assert_eq!(tag.len(), 2);
        assert!(tag.iter().any(|bookmark| bookmark.id == restricted.id));

        let kind = select_with_options(
            &library.bookmarks,
            &View::Kind(restricted.kind),
            "",
            Sort::Title,
            true,
        );
        assert!(kind.iter().any(|bookmark| bookmark.id == restricted.id));

        let unrestricted = select(&library.bookmarks, &View::All, "", Sort::Title);
        assert_eq!(unrestricted.len(), 4, "default behavior stays unchanged");
    }

    #[test]
    fn unterminated_quotes_are_treated_as_phrases() {
        assert_eq!(
            lex_search("\"quiet software"),
            vec![Lexeme::Phrase(String::from("quiet software"))]
        );
        let library = library();
        let visible = select(
            &library.bookmarks,
            &View::All,
            "\"quiet software",
            Sort::Newest,
        );
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].title, "A Quiet Software");
    }
}
