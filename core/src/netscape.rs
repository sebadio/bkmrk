//! Parser for Netscape bookmark HTML exports (Chromium, Firefox, and friends).

use thiserror::Error;

/// One link extracted from a Netscape bookmark file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetscapeEntry {
    /// Decoded `HREF` value.
    pub url: String,
    /// Decoded visible link text, which may be empty.
    pub title: String,
    /// Enclosing folder names from outermost to innermost.
    pub folders: Vec<String>,
}

/// The links and ignored anchors found in a Netscape bookmark file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedNetscape {
    /// Anchors with an `HREF` attribute.
    pub entries: Vec<NetscapeEntry>,
    /// Anchors that had no `HREF` attribute.
    pub missing_href: usize,
}

/// Why a file could not be recognized as a Netscape bookmark export.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum NetscapeError {
    /// The document lacked the Netscape bookmark doctype marker.
    #[error("That file doesn't look like a Netscape/Chromium bookmarks HTML export")]
    NotNetscape,
}

/// Parse a Netscape bookmark HTML export.
///
/// The parser is deliberately tolerant of the unclosed `<DT>` and `<p>` tags
/// used by browser exports, while requiring the Netscape doctype so arbitrary
/// HTML files are not mistaken for bookmark exports.
pub fn parse(input: &str) -> Result<ParsedNetscape, NetscapeError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if !looks_like_netscape(input) {
        return Err(NetscapeError::NotNetscape);
    }

    let mut parsed = ParsedNetscape::default();
    let mut levels: Vec<Option<String>> = Vec::new();
    let mut pending_folder: Option<String> = None;
    let mut position = 0usize;

    while let Some(relative) = input[position..].find('<') {
        let tag_start = position + relative;
        if input[tag_start..].starts_with("<!--") {
            let Some(end) = input[tag_start + 4..].find("-->") else {
                break;
            };
            position = tag_start + 4 + end + 3;
            continue;
        }
        let Some(tag_end) = find_tag_end(input, tag_start) else {
            break;
        };
        let inner = &input[tag_start + 1..tag_end];
        let trimmed = inner.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
            position = tag_end + 1;
            continue;
        }

        let closing = trimmed.starts_with('/');
        let body = if closing {
            trimmed[1..].trim_start()
        } else {
            trimmed
        };
        let name_end = body
            .find(|character: char| character.is_whitespace() || character == '/')
            .unwrap_or(body.len());
        let name = body[..name_end].to_ascii_lowercase();
        let attributes = &body[name_end..];
        let mut next_position = tag_end + 1;

        if closing {
            if name == "dl" {
                levels.pop();
            }
        } else {
            match name.as_str() {
                "dl" => {
                    levels.push(pending_folder.take());
                }
                "h3" => {
                    if let Some(close_start) =
                        find_ascii_case_insensitive(input, tag_end + 1, "</h3>")
                    {
                        let title = decode_entities(&input[tag_end + 1..close_start]);
                        pending_folder = Some(title.trim().to_string());
                        next_position = close_start + "</h3>".len();
                    }
                }
                "a" => {
                    pending_folder = None;
                    let href =
                        attribute_value(attributes, "href").map(|value| decode_entities(&value));
                    let close = find_ascii_case_insensitive(input, tag_end + 1, "</a>");
                    let title = close
                        .map(|close_start| {
                            strip_tags_and_decode(&input[tag_end + 1..close_start])
                                .trim()
                                .to_string()
                        })
                        .unwrap_or_default();
                    if close.is_none() {
                        next_position = tag_end + 1;
                    } else if let Some(close_start) = close {
                        next_position = close_start + "</a>".len();
                    }

                    match href {
                        Some(url) if !url.trim().is_empty() => {
                            if close.is_some() {
                                parsed.entries.push(NetscapeEntry {
                                    url: url.trim().to_string(),
                                    title,
                                    folders: levels.iter().filter_map(Clone::clone).collect(),
                                });
                            }
                        }
                        Some(_) => parsed.missing_href += 1,
                        None => parsed.missing_href += 1,
                    }
                }
                _ => {}
            }
        }

        position = next_position.max(tag_end + 1);
    }

    Ok(parsed)
}

fn looks_like_netscape(input: &str) -> bool {
    let head: String = input
        .chars()
        .take(1024)
        .collect::<String>()
        .to_ascii_lowercase();
    head.contains("<!doctype") && head.contains("netscape-bookmark-file")
}

fn find_tag_end(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut index = start + 1;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(active) if byte == active => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(index),
            None => {}
        }
        index += 1;
    }
    None
}

fn find_ascii_case_insensitive(input: &str, start: usize, needle: &str) -> Option<usize> {
    let haystack = input.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || start >= haystack.len() {
        return None;
    }
    (start..=haystack.len().saturating_sub(needle.len()))
        .find(|&index| haystack[index..index + needle.len()].eq_ignore_ascii_case(needle))
}

fn attribute_value(attributes: &str, wanted: &str) -> Option<String> {
    let bytes = attributes.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        while index < bytes.len() && (bytes[index].is_ascii_whitespace() || bytes[index] == b'/') {
            index += 1;
        }
        let name_start = index;
        while index < bytes.len() && !bytes[index].is_ascii_whitespace() && bytes[index] != b'=' {
            index += 1;
        }
        if index == name_start {
            index += 1;
            continue;
        }
        let name = &attributes[name_start..index];
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'=' {
            continue;
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            return name.eq_ignore_ascii_case(wanted).then(String::new);
        }
        let value = if bytes[index] == b'"' || bytes[index] == b'\'' {
            let quote = bytes[index];
            index += 1;
            let value_start = index;
            while index < bytes.len() && bytes[index] != quote {
                index += 1;
            }
            let value = &attributes[value_start..index];
            if index < bytes.len() {
                index += 1;
            }
            value
        } else {
            let value_start = index;
            while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            &attributes[value_start..index]
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value.to_string());
        }
    }
    None
}

fn strip_tags_and_decode(input: &str) -> String {
    let mut text = String::with_capacity(input.len());
    let mut position = 0usize;
    while let Some(relative) = input[position..].find('<') {
        let start = position + relative;
        text.push_str(&input[position..start]);
        let Some(end) = find_tag_end(input, start) else {
            position = input.len();
            break;
        };
        let tag = input[start + 1..end].trim().to_ascii_lowercase();
        if tag.starts_with("br") {
            text.push(' ');
        }
        position = end + 1;
    }
    text.push_str(&input[position..]);
    decode_entities(&text)
}

fn decode_entities(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        if let Some(semicolon) = after.find(';')
            && semicolon <= 12
            && let Some(decoded) = decode_entity(&after[..semicolon])
        {
            output.push_str(&decoded);
            rest = &after[semicolon + 1..];
            continue;
        }
        output.push('&');
        rest = after;
    }
    output.push_str(rest);
    output
}

fn decode_entity(entity: &str) -> Option<String> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        return u32::from_str_radix(hex, 16)
            .ok()
            .and_then(char::from_u32)
            .map(|character| character.to_string());
    }
    if let Some(decimal) = entity.strip_prefix('#') {
        return decimal
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|character| character.to_string());
    }
    match entity.to_ascii_lowercase().as_str() {
        "amp" => Some(String::from("&")),
        "lt" => Some(String::from("<")),
        "gt" => Some(String::from(">")),
        "quot" => Some(String::from("\"")),
        "apos" => Some(String::from("'")),
        "nbsp" => Some(String::from('\u{a0}')),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_folders_titles_and_entities() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<!-- comment -->
<DL><p>
    <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
        <DT><A HREF="https://example.com/a?x=1&amp;y=2" ADD_DATE="2">A &amp; B &#39;ok&#39;</A>
        <DT><H3>Nested &quot;Folder&quot;</H3>
        <DL><p>
            <DT><A HREF='https://example.com/b'>B &#x1F600;</A>
        </DL><p>
    </DL><p>
</DL><p>
"#;
        let parsed = parse(html).unwrap();
        assert_eq!(parsed.missing_href, 0);
        assert_eq!(
            parsed.entries,
            vec![
                NetscapeEntry {
                    url: String::from("https://example.com/a?x=1&y=2"),
                    title: String::from("A & B 'ok'"),
                    folders: vec![String::from("Bookmarks bar")],
                },
                NetscapeEntry {
                    url: String::from("https://example.com/b"),
                    title: String::from("B 😀"),
                    folders: vec![
                        String::from("Bookmarks bar"),
                        String::from("Nested \"Folder\""),
                    ],
                },
            ]
        );
    }

    #[test]
    fn counts_missing_href_and_keeps_empty_titles() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
    <DT><A>No link</A>
    <DT><A HREF="https://example.com/empty"></A>
</DL><p>
"#;
        let parsed = parse(html).unwrap();
        assert_eq!(parsed.missing_href, 1);
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].url, "https://example.com/empty");
        assert!(parsed.entries[0].title.is_empty());
    }

    #[test]
    fn rejects_html_that_is_not_a_netscape_bookmark_export() {
        assert_eq!(
            parse("<html><body><a href=\"https://example.com\">Link</a></body></html>"),
            Err(NetscapeError::NotNetscape)
        );
    }

    #[test]
    fn accepts_a_bom_and_empty_export() {
        let html = "\u{feff}<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n</DL><p>\n";
        let parsed = parse(html).unwrap();
        assert_eq!(parsed, ParsedNetscape::default());
    }
}
