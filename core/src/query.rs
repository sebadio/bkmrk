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
/// The search language supports plain words, `"exact phrases"`, `#tag` /
/// `tag:value`, `site:domain`, `type:kind`, `is:favorite`, `notes:term`,
/// `has:notes`, and `-` exclusions for terms and operators.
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
    Notes(String),
    HasNotes,
    Negated(Box<Term>),
    Impossible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Lexeme {
    Word(String),
    Phrase(String),
    NegatedPhrase(String),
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

        let negated_phrase = characters[index] == '-' && characters.get(index + 1) == Some(&'"');
        if characters[index] == '"' || negated_phrase {
            if negated_phrase {
                index += 1;
            }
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
                lexemes.push(if negated_phrase {
                    Lexeme::NegatedPhrase(phrase)
                } else {
                    Lexeme::Phrase(phrase)
                });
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
            Lexeme::NegatedPhrase(phrase) => Term::Negated(Box::new(Term::Phrase(phrase))),
            Lexeme::Word(word) => parse_word(word),
        })
        .collect()
}

fn parse_word(word: String) -> Term {
    if let Some(rest) = word.strip_prefix('-')
        && !rest.is_empty()
    {
        return Term::Negated(Box::new(parse_word_body(rest.to_string())));
    }
    parse_word_body(word)
}

fn parse_word_body(word: String) -> Term {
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
    } else if let Some(value) = word.strip_prefix("notes:") {
        if value.is_empty() {
            Term::Text(word)
        } else {
            Term::Notes(value.to_string())
        }
    } else if let Some(value) = word.strip_prefix("has:") {
        match value {
            "notes" | "note" => Term::HasNotes,
            _ => Term::Impossible,
        }
    } else {
        Term::Text(word)
    }
}

fn search_mentions_restricted_tag(terms: &[Term]) -> bool {
    terms.iter().any(term_mentions_restricted_tag)
}

fn term_mentions_restricted_tag(term: &Term) -> bool {
    match term {
        Term::Text(value) | Term::Phrase(value) | Term::Tag(value) | Term::Notes(value) => {
            value == "+18" || value == "18+"
        }
        Term::Negated(inner) => term_mentions_restricted_tag(inner),
        _ => false,
    }
}

struct SearchText {
    haystack: String,
    normalized: String,
    notes: String,
    host: String,
    site: String,
}

impl SearchText {
    fn new(bookmark: &Bookmark) -> Self {
        let haystack = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            bookmark.title,
            bookmark.description,
            bookmark.notes,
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
        Self {
            haystack,
            normalized,
            notes: bookmark.notes.to_lowercase(),
            host: url_host(&bookmark.url),
            site: bookmark.site.to_lowercase(),
        }
    }
}

fn matches_search(bookmark: &Bookmark, terms: &[Term]) -> bool {
    if terms.is_empty() {
        return true;
    }

    let text = SearchText::new(bookmark);
    terms.iter().all(|term| matches_term(bookmark, &text, term))
}

fn matches_term(bookmark: &Bookmark, text: &SearchText, term: &Term) -> bool {
    match term {
        Term::Text(needle) => text.haystack.contains(needle),
        Term::Phrase(phrase) => text.normalized.contains(phrase),
        Term::Tag(tag) => bookmark
            .tags
            .iter()
            .any(|bookmark_tag| bookmark_tag.eq_ignore_ascii_case(tag)),
        Term::Site(value) => {
            text.host == *value
                || text.host.ends_with(&format!(".{value}"))
                || label_matches(&text.site, value)
        }
        Term::Kind(kind) => bookmark.kind == *kind,
        Term::Favorite => bookmark.favorite,
        Term::Notes(needle) => text.notes.contains(needle),
        Term::HasNotes => !bookmark.notes.trim().is_empty(),
        Term::Negated(inner) => !matches_term(bookmark, text, inner),
        Term::Impossible => false,
    }
}

fn label_matches(label: &str, value: &str) -> bool {
    label == value
        || label
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .any(|word| word.starts_with(value))
}

/// Extract a lower-case, `www.`-stripped host from a URL or local path.
pub fn url_host(url: &str) -> String {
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

/// One clickable search suggestion. `value` is inserted into the query, and
/// `detail` explains what the filter will match in the current context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSuggestion {
    /// Query token inserted when the suggestion is chosen.
    pub value: String,
    /// Short explanation with a contextual match count.
    pub detail: String,
}

/// Split a query into everything before the token currently being typed and
/// that trailing token. An open quote keeps the whole phrase together.
fn active_search_token(search: &str) -> (&str, &str) {
    if search.trim_end().len() < search.len() {
        return (search.trim_end(), "");
    }
    let mut start = 0;
    let mut started = false;
    let mut in_quote = false;
    for (index, character) in search.char_indices() {
        if in_quote {
            if character == '"' {
                in_quote = false;
            }
            continue;
        }
        if character.is_whitespace() {
            started = false;
            continue;
        }
        if !started {
            start = index;
            started = true;
        }
        if character == '"' {
            in_quote = true;
        }
    }
    (&search[..start], &search[start..])
}

/// Insert a suggestion by replacing only the token currently being typed.
/// Earlier query terms are preserved verbatim.
pub fn apply_search_suggestion(search: &str, suggestion: &str) -> String {
    let (prefix, _) = active_search_token(search);
    let prefix = prefix.trim_end();
    if prefix.is_empty() {
        suggestion.to_string()
    } else {
        format!("{prefix} {suggestion}")
    }
}

struct SuggestionContext {
    tags: Vec<(String, usize)>,
    sites: Vec<(String, usize)>,
    kinds: Vec<(Kind, usize)>,
    favorites: usize,
    noted: usize,
    note_terms: Vec<(String, usize)>,
}

impl SuggestionContext {
    fn from(bookmarks: &[&Bookmark]) -> Self {
        let mut tags: BTreeMap<String, usize> = BTreeMap::new();
        let mut sites: BTreeMap<String, usize> = BTreeMap::new();
        let mut kinds: BTreeMap<&'static str, (Kind, usize)> = BTreeMap::new();
        let mut note_terms: BTreeMap<String, usize> = BTreeMap::new();
        let mut favorites = 0;
        let mut noted = 0;

        for bookmark in bookmarks {
            for tag in &bookmark.tags {
                *tags.entry(tag.clone()).or_insert(0) += 1;
            }
            let host = url_host(&bookmark.url);
            if !host.is_empty() {
                *sites.entry(host).or_insert(0) += 1;
            }
            let entry = kinds
                .entry(bookmark.kind.slug())
                .or_insert((bookmark.kind, 0));
            entry.1 += 1;
            if bookmark.favorite {
                favorites += 1;
            }
            if !bookmark.notes.trim().is_empty() {
                noted += 1;
                let mut seen = BTreeMap::new();
                for word in bookmark
                    .notes
                    .split(|character: char| !character.is_alphanumeric())
                    .map(str::to_lowercase)
                    .filter(|word| word.chars().count() >= 3)
                {
                    if seen.insert(word.clone(), ()).is_none() {
                        *note_terms.entry(word).or_insert(0) += 1;
                    }
                }
            }
        }

        let sorted = |counts: BTreeMap<String, usize>| {
            let mut values: Vec<(String, usize)> = counts.into_iter().collect();
            values.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
            values
        };
        let mut kind_values: Vec<(Kind, usize)> = kinds.into_values().collect();
        kind_values.sort_by_key(|(kind, _)| kind_rank(*kind));

        Self {
            tags: sorted(tags),
            sites: sorted(sites),
            kinds: kind_values,
            favorites,
            noted,
            note_terms: sorted(note_terms),
        }
    }
}

fn plural(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterKind {
    Tag,
    Site,
    Type,
    Favorite,
    HasNotes,
    Notes,
}

impl FilterKind {
    const ALL: [Self; 6] = [
        Self::Tag,
        Self::Site,
        Self::Type,
        Self::Favorite,
        Self::HasNotes,
        Self::Notes,
    ];

    const fn syntax(self) -> &'static str {
        match self {
            Self::Tag => "tag:",
            Self::Site => "site:",
            Self::Type => "type:",
            Self::Favorite => "is:",
            Self::HasNotes => "has:",
            Self::Notes => "notes:",
        }
    }

    fn parse_exact(token: &str) -> Option<(Self, &str)> {
        Self::ALL
            .iter()
            .find_map(|kind| token.strip_prefix(kind.syntax()).map(|rest| (*kind, rest)))
    }

    fn parse_prefix(token: &str) -> Option<Self> {
        if token.is_empty() {
            return None;
        }
        Self::ALL
            .into_iter()
            .find(|kind| kind.syntax().starts_with(token))
    }
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Exact { kind: FilterKind, needle: &'a str },
    Prefix(FilterKind),
    Plain(&'a str),
}

impl<'a> Scope<'a> {
    fn parse(token: &'a str) -> Self {
        if let Some((kind, needle)) = FilterKind::parse_exact(token) {
            Self::Exact { kind, needle }
        } else if let Some(kind) = FilterKind::parse_prefix(token) {
            Self::Prefix(kind)
        } else {
            Self::Plain(token)
        }
    }

    fn allows(self, kind: FilterKind) -> bool {
        match self {
            Self::Exact { kind: exact, .. } => exact == kind,
            Self::Prefix(prefix) => prefix == kind,
            Self::Plain(_) => true,
        }
    }

    fn matches_value(self, value: &str) -> bool {
        match self {
            Self::Exact { needle, .. } | Self::Plain(needle) => value.contains(needle),
            Self::Prefix(_) => true,
        }
    }

    fn matches_value_or_operator(self, value: &str, operator_form: &str) -> bool {
        match self {
            Self::Plain(needle) => value.contains(needle) || operator_form.contains(needle),
            other => other.matches_value(value),
        }
    }
}

struct Suggestions {
    items: Vec<SearchSuggestion>,
    limit: usize,
    negative: bool,
}

impl Suggestions {
    fn new(limit: usize, negative: bool) -> Self {
        Self {
            items: Vec::new(),
            limit,
            negative,
        }
    }

    fn is_full(&self) -> bool {
        self.items.len() >= self.limit
    }

    fn push(&mut self, value: String, subject: String) {
        let detail = if self.negative {
            format!("Exclude {subject}")
        } else {
            subject
        };
        self.push_with_detail(value, detail);
    }

    fn push_with_detail(&mut self, value: String, detail: String) {
        if self.is_full() || self.items.iter().any(|existing| existing.value == value) {
            return;
        }
        self.items.push(SearchSuggestion { value, detail });
    }
}

fn bookmarks(count: usize) -> String {
    plural(count, "bookmark", "bookmarks")
}

fn suggest_tags(
    out: &mut Suggestions,
    context: &SuggestionContext,
    scope: Scope<'_>,
    sign: &str,
    operator_form: bool,
) {
    for (tag, count) in &context.tags {
        if out.is_full() {
            break;
        }
        if !scope.matches_value_or_operator(tag, &format!("tag:{tag}")) {
            continue;
        }
        let value = if operator_form {
            format!("{sign}tag:{tag}")
        } else {
            format!("{sign}#{tag}")
        };
        out.push(value, format!("{} tagged {tag}", bookmarks(*count)));
    }
}

fn suggest_sites(out: &mut Suggestions, context: &SuggestionContext, scope: Scope<'_>, sign: &str) {
    for (host, count) in &context.sites {
        if out.is_full() {
            break;
        }
        if !scope.matches_value_or_operator(host, &format!("site:{host}")) {
            continue;
        }
        out.push(
            format!("{sign}site:{host}"),
            format!("{} from {host}", bookmarks(*count)),
        );
    }
}

fn suggest_kinds(out: &mut Suggestions, context: &SuggestionContext, scope: Scope<'_>, sign: &str) {
    for (kind, count) in &context.kinds {
        if out.is_full() {
            break;
        }
        let slug = kind.slug();
        let label = kind.plural().to_lowercase();
        let operator_form = format!("type:{slug}");
        if !scope.matches_value_or_operator(slug, &operator_form)
            && !scope.matches_value_or_operator(&label, &operator_form)
        {
            continue;
        }
        let singular = kind.label().to_lowercase();
        out.push(
            format!("{sign}type:{slug}"),
            plural(*count, &singular, &label),
        );
    }
}

fn suggest_favorite(
    out: &mut Suggestions,
    context: &SuggestionContext,
    view: &View,
    scope: Scope<'_>,
    sign: &str,
) {
    if context.favorites == 0
        || matches!(view, View::Favorites)
        || !scope.allows(FilterKind::Favorite)
        || !scope.matches_value("favorite")
    {
        return;
    }
    out.push(
        format!("{sign}is:favorite"),
        plural(context.favorites, "favorite", "favorites"),
    );
}

fn suggest_noted(out: &mut Suggestions, context: &SuggestionContext, scope: Scope<'_>, sign: &str) {
    if context.noted == 0 || !scope.allows(FilterKind::HasNotes) || !scope.matches_value("notes") {
        return;
    }
    out.push(
        format!("{sign}has:notes"),
        format!("{} with notes", bookmarks(context.noted)),
    );
}

fn suggest_note_terms(
    out: &mut Suggestions,
    context: &SuggestionContext,
    scope: Scope<'_>,
    sign: &str,
) {
    for (term, count) in &context.note_terms {
        if out.is_full() {
            break;
        }
        if !scope.matches_value_or_operator(term, &format!("notes:{term}")) {
            continue;
        }
        out.push(
            format!("{sign}notes:{term}"),
            format!("{} mentioning \"{term}\"", bookmarks(*count)),
        );
    }
}

fn quote_suggestion(raw_fragment: &str, negative: bool) -> Option<SearchSuggestion> {
    let trimmed = raw_fragment.trim_end();
    if trimmed.ends_with('"') && trimmed.len() > 2 {
        return None;
    }
    let quote_body = trimmed
        .trim()
        .trim_start_matches('-')
        .trim_start_matches('"');
    let value = if quote_body.is_empty() {
        if negative {
            String::from("-\"exact phrase\"")
        } else {
            String::from("\"exact phrase\"")
        }
    } else {
        format!("{trimmed}\"")
    };
    Some(SearchSuggestion {
        value,
        detail: String::from("Match these words in order"),
    })
}

/// Context-aware search suggestions based on the active view, completed query
/// terms, and the library's tags, sites, kinds, favorites, and notes.
///
/// Only the token at the end of `search` is treated as incomplete; applying a
/// suggestion replaces that token and preserves earlier terms.
pub fn search_suggestions(
    bookmarks: &[Bookmark],
    view: &View,
    search: &str,
    hide_restricted_in_all: bool,
    limit: usize,
) -> Vec<SearchSuggestion> {
    if limit == 0 {
        return Vec::new();
    }
    let (prefix, raw_fragment) = active_search_token(search);
    let context_bookmarks = select_with_options(
        bookmarks,
        view,
        prefix.trim_end(),
        Sort::Custom,
        hide_restricted_in_all,
    );
    let context = SuggestionContext::from(&context_bookmarks);
    let fragment = raw_fragment.trim().to_lowercase();
    let negative = fragment.starts_with('-');
    let core_fragment = fragment.strip_prefix('-').unwrap_or(&fragment);
    let sign = if negative { "-" } else { "" };

    if fragment.starts_with('"') || fragment.starts_with("-\"") {
        return quote_suggestion(raw_fragment, negative)
            .into_iter()
            .collect();
    }

    let mut out = Suggestions::new(limit, negative);
    if let Some(rest) = core_fragment.strip_prefix('#') {
        let scope = Scope::Exact {
            kind: FilterKind::Tag,
            needle: rest,
        };
        suggest_tags(&mut out, &context, scope, sign, false);
        return out.items;
    }

    let scope = Scope::parse(core_fragment);
    if scope.allows(FilterKind::Favorite) {
        suggest_favorite(&mut out, &context, view, scope, sign);
    }
    if !out.is_full() && scope.allows(FilterKind::HasNotes) {
        suggest_noted(&mut out, &context, scope, sign);
    }
    if !out.is_full() && scope.allows(FilterKind::Tag) {
        let operator_form = matches!(
            scope,
            Scope::Exact {
                kind: FilterKind::Tag,
                ..
            }
        );
        suggest_tags(&mut out, &context, scope, sign, operator_form);
    }
    if !out.is_full() && scope.allows(FilterKind::Site) {
        suggest_sites(&mut out, &context, scope, sign);
    }
    if !out.is_full() && scope.allows(FilterKind::Type) {
        suggest_kinds(&mut out, &context, scope, sign);
    }
    if !out.is_full() && scope.allows(FilterKind::Notes) {
        suggest_note_terms(&mut out, &context, scope, sign);
    }

    if fragment.is_empty() && !out.is_full() {
        out.push_with_detail(
            String::from("\"exact phrase\""),
            String::from("Match words in order"),
        );
    }

    out.items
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

    #[test]
    fn notes_are_searchable_with_plain_phrases_and_operator_filters() {
        let mut library = library();
        let article = library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.title == "A Quiet Software")
            .unwrap();
        article.notes = String::from("Read this again\nChapter two: slow interfaces");
        let article_id = article.id;
        let tweet_id = library
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.kind == Kind::Tweet)
            .unwrap()
            .id;

        let plain = select(&library.bookmarks, &View::All, "interfaces", Sort::Newest);
        assert_eq!(plain.len(), 1);
        assert_eq!(plain[0].id, article_id);

        let phrase = select(
            &library.bookmarks,
            &View::All,
            "\"slow interfaces\"",
            Sort::Newest,
        );
        assert_eq!(phrase.len(), 1);
        assert_eq!(phrase[0].id, article_id);

        let note_only = select(
            &library.bookmarks,
            &View::All,
            "notes:chapter",
            Sort::Newest,
        );
        assert_eq!(note_only.len(), 1);
        assert_eq!(note_only[0].id, article_id);

        assert!(
            select(&library.bookmarks, &View::All, "notes:quiet", Sort::Newest).is_empty(),
            "notes: only searches note text"
        );

        let with_notes = select(&library.bookmarks, &View::All, "has:notes", Sort::Newest);
        assert_eq!(with_notes.len(), 1);
        assert_eq!(with_notes[0].id, article_id);

        let without_notes = select(&library.bookmarks, &View::All, "-has:notes", Sort::Newest);
        assert_eq!(without_notes.len(), 1);
        assert_eq!(without_notes[0].id, tweet_id);
    }

    #[test]
    fn exclusions_work_for_operators_and_phrases() {
        let mut library = library();
        let article = library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.title == "A Quiet Software")
            .unwrap();
        article.notes = String::from("A quiet phrase to exclude");
        let article_id = article.id;

        let excluded_tag = select(&library.bookmarks, &View::All, "-tag:history", Sort::Newest);
        assert_eq!(excluded_tag.len(), 1);
        assert_eq!(excluded_tag[0].id, article_id);

        let excluded_site = select(&library.bookmarks, &View::All, "-site:x.com", Sort::Newest);
        assert_eq!(excluded_site.len(), 1);
        assert_eq!(excluded_site[0].id, article_id);

        let excluded_phrase = select(
            &library.bookmarks,
            &View::All,
            "quiet -\"exact phrase\"",
            Sort::Newest,
        );
        assert_eq!(excluded_phrase.len(), 1);
        assert_eq!(excluded_phrase[0].id, article_id);

        let both = select(
            &library.bookmarks,
            &View::All,
            "site:example.com -tag:history",
            Sort::Newest,
        );
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].id, article_id);

        let impossible_negated = select(
            &library.bookmarks,
            &View::All,
            "-type:unknown",
            Sort::Newest,
        );
        assert_eq!(impossible_negated.len(), 2);
    }

    #[test]
    fn search_suggestions_are_context_aware_and_count_matches() {
        let mut library = library();
        let article = library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.title == "A Quiet Software")
            .unwrap();
        article.notes = String::from("Chapter notes about slow interfaces");
        let all = search_suggestions(&library.bookmarks, &View::All, "", false, 16);
        assert!(all.iter().any(
            |suggestion| suggestion.value == "is:favorite" && suggestion.detail == "1 favorite"
        ));
        assert!(all.iter().any(|suggestion| suggestion.value == "#design"
            && suggestion.detail == "1 bookmark tagged design"));
        assert!(all.iter().any(|suggestion| suggestion.value == "site:x.com"
            && suggestion.detail == "1 bookmark from x.com"));
        assert!(all.iter().any(
            |suggestion| suggestion.value == "type:article" && suggestion.detail == "1 article"
        ));
        assert!(all.iter().any(|suggestion| suggestion.value == "has:notes"
            && suggestion.detail == "1 bookmark with notes"));
        assert!(
            all.iter()
                .any(|suggestion| suggestion.value == "notes:chapter")
        );
        assert!(
            all.iter()
                .any(|suggestion| suggestion.value == "\"exact phrase\"")
        );

        let favorites = search_suggestions(&library.bookmarks, &View::Favorites, "", false, 7);
        assert!(
            favorites
                .iter()
                .any(|suggestion| suggestion.value == "#history"),
            "favorites view narrows context to starred bookmarks"
        );
        assert!(
            !favorites
                .iter()
                .any(|suggestion| suggestion.value == "#design"),
            "tags outside the active view are omitted"
        );
        assert!(
            !favorites
                .iter()
                .any(|suggestion| suggestion.value == "is:favorite")
        );
    }

    #[test]
    fn search_suggestions_filter_operators_notes_and_exclusions() {
        let mut library = library();
        library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.title == "A Quiet Software")
            .unwrap()
            .notes = String::from("Chapter notes about slow interfaces");

        let tags = search_suggestions(&library.bookmarks, &View::All, "quiet tag:de", false, 7);
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].value, "tag:design");
        assert_eq!(tags[0].detail, "1 bookmark tagged design");

        let site = search_suggestions(&library.bookmarks, &View::All, "site:x", false, 7);
        assert!(
            site.iter()
                .any(|suggestion| suggestion.value == "site:x.com")
        );

        let kind = search_suggestions(&library.bookmarks, &View::All, "type:ma", false, 7);
        assert!(kind.is_empty());

        let kinds = search_suggestions(&library.bookmarks, &View::All, "type:art", false, 7);
        assert!(
            kinds
                .iter()
                .any(|suggestion| suggestion.value == "type:article")
        );

        let notes = search_suggestions(&library.bookmarks, &View::All, "notes:ch", false, 7);
        assert!(
            notes
                .iter()
                .any(|suggestion| suggestion.value == "notes:chapter")
        );

        let excluded = search_suggestions(&library.bookmarks, &View::All, "-tag:de", false, 7);
        assert_eq!(excluded.len(), 1);
        assert_eq!(excluded[0].value, "-tag:design");
        assert_eq!(excluded[0].detail, "Exclude 1 bookmark tagged design");

        let quote = search_suggestions(&library.bookmarks, &View::All, "quiet \"slow", false, 7);
        assert_eq!(quote.len(), 1);
        assert_eq!(quote[0].value, "\"slow\"");
        assert_eq!(quote[0].detail, "Match these words in order");
    }

    #[test]
    fn search_suggestions_guide_quotes_and_hide_restricted_tags() {
        let mut library = library();
        let restricted = library.add_url("https://example.com/restricted").unwrap();
        library.set_tags(
            restricted.id,
            vec![String::from("+18"), String::from("design")],
        );

        let hidden = search_suggestions(&library.bookmarks, &View::All, "", true, 16);
        assert!(!hidden.iter().any(|suggestion| suggestion.value == "#+18"));

        let visible = search_suggestions(&library.bookmarks, &View::All, "+18 ", true, 16);
        assert!(visible.iter().any(|suggestion| suggestion.value == "#+18"));

        let negated_quote = search_suggestions(&library.bookmarks, &View::All, "-\"", false, 7);
        assert_eq!(negated_quote.len(), 1);
        assert_eq!(negated_quote[0].value, "-\"exact phrase\"");

        let completed_quote = search_suggestions(
            &library.bookmarks,
            &View::All,
            "\"slow interfaces\"",
            false,
            7,
        );
        assert!(completed_quote.is_empty());
    }

    #[test]
    fn applying_search_suggestions_preserves_completed_terms() {
        assert_eq!(
            apply_search_suggestion("quiet tag:de", "tag:design"),
            "quiet tag:design"
        );
        assert_eq!(
            apply_search_suggestion("quiet ", "#design"),
            "quiet #design"
        );
        assert_eq!(apply_search_suggestion("", "is:favorite"), "is:favorite");
        assert_eq!(
            apply_search_suggestion("quiet -tag:de", "-tag:design"),
            "quiet -tag:design"
        );
        assert_eq!(
            apply_search_suggestion("quiet \"slow", "\"slow\""),
            "quiet \"slow\""
        );
    }

    #[test]
    fn search_suggestions_expand_bare_prefixes_negation_and_limits() {
        let mut library = library();
        library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.title == "A Quiet Software")
            .unwrap()
            .notes = String::from("Chapter notes");

        let tags = search_suggestions(&library.bookmarks, &View::All, "ta", false, 7);
        assert_eq!(
            tags.iter()
                .map(|suggestion| suggestion.value.as_str())
                .collect::<Vec<_>>(),
            vec!["#design", "#history"]
        );

        let negated = search_suggestions(&library.bookmarks, &View::All, "-ta", false, 7);
        assert_eq!(negated[0].value, "-#design");
        assert_eq!(negated[0].detail, "Exclude 1 bookmark tagged design");

        let sites = search_suggestions(&library.bookmarks, &View::All, "sit", false, 7);
        assert!(
            sites
                .iter()
                .all(|suggestion| suggestion.value.starts_with("site:"))
        );
        assert!(
            sites
                .iter()
                .any(|suggestion| suggestion.value == "site:x.com")
        );

        let kinds = search_suggestions(&library.bookmarks, &View::All, "ty", false, 7);
        assert!(
            kinds
                .iter()
                .all(|suggestion| suggestion.value.starts_with("type:"))
        );
        assert!(
            kinds
                .iter()
                .any(|suggestion| suggestion.value == "type:article")
        );

        let favorite = search_suggestions(&library.bookmarks, &View::All, "is", false, 7);
        assert_eq!(favorite.len(), 1);
        assert_eq!(favorite[0].value, "is:favorite");

        let noted = search_suggestions(&library.bookmarks, &View::All, "ha", false, 7);
        assert_eq!(noted.len(), 1);
        assert_eq!(noted[0].value, "has:notes");

        let notes = search_suggestions(&library.bookmarks, &View::All, "no", false, 7);
        assert!(
            notes
                .iter()
                .all(|suggestion| suggestion.value.starts_with("notes:"))
        );
        assert!(
            notes
                .iter()
                .any(|suggestion| suggestion.value == "notes:chapter")
        );

        let negated_notes = search_suggestions(&library.bookmarks, &View::All, "-no", false, 7);
        assert!(
            negated_notes
                .iter()
                .any(|suggestion| suggestion.value == "-notes:chapter"
                    && suggestion.detail == "Exclude 1 bookmark mentioning \"chapter\"")
        );

        let limited = search_suggestions(&library.bookmarks, &View::All, "", false, 2);
        assert_eq!(
            limited
                .iter()
                .map(|suggestion| suggestion.value.as_str())
                .collect::<Vec<_>>(),
            vec!["is:favorite", "has:notes"]
        );
        assert!(search_suggestions(&library.bookmarks, &View::All, "", false, 0).is_empty());
    }

    #[test]
    fn search_suggestions_match_plain_values_and_tag_shorthand() {
        let mut library = library();
        library
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.title == "A Quiet Software")
            .unwrap()
            .notes = String::from("Chapter notes");

        let tag = search_suggestions(&library.bookmarks, &View::All, "des", false, 7);
        assert_eq!(tag.len(), 1);
        assert_eq!(tag[0].value, "#design");
        assert_eq!(tag[0].detail, "1 bookmark tagged design");

        let shorthand = search_suggestions(&library.bookmarks, &View::All, "#de", false, 7);
        assert_eq!(shorthand.len(), 1);
        assert_eq!(shorthand[0].value, "#design");

        let site = search_suggestions(&library.bookmarks, &View::All, "example", false, 7);
        assert_eq!(site.len(), 1);
        assert_eq!(site[0].value, "site:example.com");

        let kind = search_suggestions(&library.bookmarks, &View::All, "art", false, 7);
        assert_eq!(kind.len(), 1);
        assert_eq!(kind[0].value, "type:article");

        let note = search_suggestions(&library.bookmarks, &View::All, "chap", false, 7);
        assert_eq!(note.len(), 1);
        assert_eq!(note[0].value, "notes:chapter");

        assert!(search_suggestions(&library.bookmarks, &View::All, "xyz", false, 7).is_empty());
    }
}
