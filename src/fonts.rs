//! Restrict the global text font database to families the application can
//! actually use.
//!
//! cosmic-text memory-maps every system font it loads into its cache. Its
//! fallback iterator eventually tries every face in the database when a glyph
//! is missing, so a machine with many installed fonts can pull hundreds of
//! megabytes of unrelated font files into the process while scrolling text.
//! Keep the embedded fonts plus normal/bold faces for the runtime default
//! families and cosmic-text's platform/script fallback families instead.

use std::collections::HashSet;

use iced::advanced::graphics::text::cosmic_text::fontdb::{Family, Source, Style};

/// Families used by cosmic-text's Unix fallback list (see
/// `cosmic_text::font::fallback::unix`) plus math/symbol families for rich
/// bookmark titles.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM_FALLBACK_FAMILIES: &[&str] = &[
    "DejaVu Sans",
    "DejaVu Sans Mono",
    "FreeMono",
    "FreeSans",
    "Noto Color Emoji",
    "Noto Sans",
    "Noto Sans Adlam",
    "Noto Sans Adlam Unjoined",
    "Noto Sans Arabic",
    "Noto Sans Armenian",
    "Noto Sans Bengali",
    "Noto Sans Buhid",
    "Noto Sans CJK HK",
    "Noto Sans CJK JP",
    "Noto Sans CJK KR",
    "Noto Sans CJK SC",
    "Noto Sans CJK TC",
    "Noto Sans Chakma",
    "Noto Sans Cherokee",
    "Noto Sans Deseret",
    "Noto Sans Devanagari",
    "Noto Sans Ethiopic",
    "Noto Sans Georgian",
    "Noto Sans Gothic",
    "Noto Sans Grantha",
    "Noto Sans Gujarati",
    "Noto Sans Gurmukhi",
    "Noto Sans Hanunoo",
    "Noto Sans Hebrew",
    "Noto Sans Javanese",
    "Noto Sans Kannada",
    "Noto Sans Khmer",
    "Noto Sans Lao",
    "Noto Sans Malayalam",
    "Noto Sans Math",
    "Noto Sans Mongolian",
    "Noto Sans Mono",
    "Noto Sans Mono CJK JP",
    "Noto Sans Myanmar",
    "Noto Sans Oriya",
    "Noto Sans Runic",
    "Noto Sans Sinhala",
    "Noto Sans Symbols",
    "Noto Sans Symbols2",
    "Noto Sans Syriac",
    "Noto Sans Tagalog",
    "Noto Sans Tagbanwa",
    "Noto Sans Tai Le",
    "Noto Sans Tai Tham",
    "Noto Sans Tai Viet",
    "Noto Sans Tamil",
    "Noto Sans Telugu",
    "Noto Sans Thaana",
    "Noto Sans Thai",
    "Noto Sans Tifinagh",
    "Noto Sans Vai",
    "Noto Sans Yi",
    "Noto Serif Tibetan",
];

/// Families used by cosmic-text's macOS fallback list.
#[cfg(target_os = "macos")]
const PLATFORM_FALLBACK_FAMILIES: &[&str] = &[
    ".SF NS",
    "Arial",
    "Arial Unicode MS",
    "Ayuthaya",
    "Bangla Sangam MN",
    "Apple Color Emoji",
    "Apple SD Gothic Neo",
    "Devanagari Sangam MN",
    "Euphemia UCAS",
    "Geeza Pro",
    "Geneva",
    "Grantha Sangam MN",
    "Gujarati Sangam MN",
    "Gurmukhi Sangam MN",
    "Hiragino Sans",
    "InaiMathi",
    "Kailasa",
    "Kefa",
    "Khmer Sangam MN",
    "Lao Sangam MN",
    "Malayalam Sangam MN",
    "Menlo",
    "Noto Sans Adlam",
    "Noto Sans Armenian",
    "Noto Sans Buhid",
    "Noto Sans Chakma",
    "Noto Sans Gothic",
    "Noto Sans Hanunoo",
    "Noto Sans Javanese",
    "Noto Sans Kannada",
    "Noto Sans Mongolian",
    "Noto Sans Myanmar",
    "Noto Sans Oriya",
    "Noto Sans Syriac",
    "Noto Sans Tagalog",
    "Noto Sans Tagbanwa",
    "Noto Sans Tai Le",
    "Noto Sans Tai Tham",
    "Noto Sans Tai Viet",
    "Noto Sans Thaana",
    "Noto Sans Tifinagh",
    "Noto Sans Vai",
    "Noto Sans Yi",
    "Noto Sans Math",
    "Noto Sans Symbols",
    "Noto Sans Symbols2",
    "Noto Color Emoji",
    "Noto Sans",
    "Noto Sans Mono",
    "Noto Sans CJK JP",
    "Noto Sans CJK KR",
    "Noto Sans CJK SC",
    "Noto Sans CJK TC",
    "Noto Sans CJK HK",
    "Noto Serif Tibetan",
    "PingFang HK",
    "PingFang SC",
    "PingFang TC",
    "Sinhala Sangam MN",
    "Telugu Sangam MN",
];

/// Families used by cosmic-text's Windows fallback list.
#[cfg(target_os = "windows")]
const PLATFORM_FALLBACK_FAMILIES: &[&str] = &[
    "Ebrima",
    "Gadugi",
    "Javanese Text",
    "Leelawadee UI",
    "Malgun Gothic",
    "Microsoft Himalaya",
    "Microsoft JhengHei UI",
    "Microsoft YaHei UI",
    "Microsoft Yi Baiti",
    "MingLiU_HKSCS",
    "Mongolian Baiti",
    "MV Boli",
    "Myanmar Text",
    "Nirmala UI",
    "Noto Sans Math",
    "Noto Sans Symbols",
    "Noto Sans Symbols2",
    "Segoe UI",
    "Segoe UI Emoji",
    "Segoe UI Historic",
    "Segoe UI Symbol",
    "Yu Gothic",
];

const KEPT_WEIGHTS: &[u16] = &[400, 700];

/// Initialize iced's global font system and drop system faces that are not
/// needed for normal/bold UI text or platform fallback.
pub(crate) fn restrict_system_fonts() {
    let lock = iced::advanced::graphics::text::font_system();
    let mut font_system = lock.write().expect("Write font system");
    let db = font_system.raw().db_mut();

    let mut allowed: HashSet<String> = PLATFORM_FALLBACK_FAMILIES
        .iter()
        .map(|family| (*family).to_owned())
        .collect();
    for family in [
        Family::SansSerif,
        Family::Serif,
        Family::Monospace,
        Family::Cursive,
        Family::Fantasy,
    ] {
        allowed.insert(db.family_name(&family).to_owned());
    }

    let remove: Vec<_> = db
        .faces()
        .filter(|face| {
            !should_keep_face(
                matches!(face.source, Source::Binary(_)),
                face.weight.0,
                face.style,
                face.families.iter().map(|(name, _)| name.as_str()),
                &allowed,
            )
        })
        .map(|face| face.id)
        .collect();
    for id in remove {
        db.remove_face(id);
    }
}

fn should_keep_face<'a>(
    embedded: bool,
    weight: u16,
    style: Style,
    families: impl Iterator<Item = &'a str>,
    allowed: &HashSet<String>,
) -> bool {
    embedded
        || (KEPT_WEIGHTS.contains(&weight)
            && style == Style::Normal
            && families.into_iter().any(|family| allowed.contains(family)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_allowlist_covers_default_and_script_fallbacks() {
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let required = [
            "Noto Sans",
            "Noto Sans Mono",
            "Noto Color Emoji",
            "Noto Sans CJK JP",
            "Noto Sans Math",
            "Noto Sans Arabic",
        ];
        #[cfg(target_os = "macos")]
        let required = [
            ".SF NS",
            "Menlo",
            "Apple Color Emoji",
            "Hiragino Sans",
            "PingFang SC",
            "Noto Sans Arabic",
        ];
        #[cfg(target_os = "windows")]
        let required = [
            "Segoe UI",
            "Segoe UI Emoji",
            "Segoe UI Symbol",
            "Yu Gothic",
            "Malgun Gothic",
            "Microsoft YaHei UI",
        ];

        for family in required {
            assert!(
                PLATFORM_FALLBACK_FAMILIES.contains(&family),
                "missing font family {family}"
            );
        }
    }

    #[test]
    fn keeps_only_embedded_or_normal_bold_allowed_faces() {
        let allowed: HashSet<String> = ["Noto Sans", "Noto Sans Mono"]
            .into_iter()
            .map(str::to_owned)
            .collect();

        assert!(should_keep_face(
            false,
            400,
            Style::Normal,
            ["Noto Sans"].into_iter(),
            &allowed,
        ));
        assert!(should_keep_face(
            false,
            700,
            Style::Normal,
            ["Noto Sans Mono"].into_iter(),
            &allowed,
        ));
        assert!(should_keep_face(
            true,
            300,
            Style::Italic,
            ["Iced-Icons"].into_iter(),
            &allowed,
        ));
        assert!(!should_keep_face(
            false,
            400,
            Style::Italic,
            ["Noto Sans"].into_iter(),
            &allowed,
        ));
        assert!(!should_keep_face(
            false,
            300,
            Style::Normal,
            ["Noto Sans"].into_iter(),
            &allowed,
        ));
        assert!(!should_keep_face(
            false,
            400,
            Style::Normal,
            ["Iosevka"].into_iter(),
            &allowed,
        ));
    }
}
